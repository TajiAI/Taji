// The `taji.view` pane (`engine/crates/taji/src/stock_panes.rs` `ViewProps`): a tree of parts over kernel reads. A control
// sets its param by posting the pane's whole props, drawn at once and undone, with the kernel's words, where it refuses. An
// action moves the chart, sets a param, or leaves a draft for you to send: none places an order. While the view is still being
// written (`onParam`) its controls work and what acts past it waits. Eject (`eject.ts`) opens
// the same view as a written pane's TSX.
import type { LayoutNode } from "@taji/kit/shell/layout";
import { Act, act, IconAct, say, sayRefused, setPaneProps, setSymbol, refusalLine, useNode, useRows, verb, type PaneProps } from "@taji/plugin";
import { AskAgent, Candles, Card, Choice, Do, DraftOrder, Each, Figure, Grid, Histogram, Levels, Lines, Listing, Live, NumberInput, Payoff, Profile, Said, Section, Show, Slider, Smile, Stack, Switch, SymbolInput, useSaid, Words, type Binding, type Column, type Source } from "@taji/plugin/kit";
import { CodeXml } from "lucide-react";
import { useMemo, useRef, useState, type ReactNode } from "react";
import { filled, setWords, spoken, stepOf, viewOf, type ParamValue, type ViewAction, type ViewBinding, type ViewColumn, type ViewNode, type ViewParam, type ViewProps, type ViewSource, type ViewSymbol } from "./spec";
import { useTape } from "./Table";
import "./view.css";

/** What a node draws with: the pane it is in, the view's props, how they change, and the row of the repeat it stands in. */
type Scope = { pane: PaneProps; view: ViewProps; commit: (change: (view: ViewProps) => ViewProps) => Promise<void>; row?: Record<string, unknown> };

const paramsOf = ({ view }: Scope) => view.params ?? {};
const word = (said: string, scope: Scope) => filled(said, paramsOf(scope));
const sourceOf = ({ product, words = {} }: ViewSource, scope: Scope): Source => ({ product, words: Object.fromEntries(Object.entries(words).map(([key, said]) => [key, word(said, scope)])) });
const bindingOf = ({ product, words, column }: ViewBinding, scope: Scope): Binding => (product ? { ...sourceOf({ product, words }, scope), column } : { row: scope.row ?? {}, column });
const columnsOf = (columns: ViewColumn[]): Column[] => columns.map(({ column, label, format }) => ({ column, label: label ?? undefined, format: format ?? undefined }));
const symbolOf = (symbol: ViewSymbol, scope: Scope) => (typeof symbol === "string" ? word(symbol, scope) : String(scope.row?.[symbol.column] ?? ""));

/** `root` with `node` replaced by `next`. */
function swapped(root: ViewNode, node: ViewNode, next: ViewNode): ViewNode {
  if (root === node) return next;
  if ("children" in root) return { ...root, children: root.children.map((child) => swapped(child, node, next)) };
  return root.type === "repeat" ? { ...root, template: swapped(root.template, node, next) } : root;
}

const setParam = ({ pane, commit }: Scope, name: string, value: ParamValue) =>
  pane.onParam ? pane.onParam(name, value) : commit((view) => ({ ...view, params: { ...view.params, [name]: { ...view.params![name]!, default: value } as ViewParam } }));

function Control({ node, scope }: { node: Extract<ViewNode, { param: string }>; scope: Scope }) {
  const param = paramsOf(scope)[node.param]!;
  // The value sent, drawn until it is answered: a control puts its thumb back only once it has been drawn elsewhere, and a
  // refusal can undo the params' own drawing before that.
  const [held, hold] = useState<{ value: ParamValue } | null>(null);
  const label = node.label ?? node.param;
  const eid = `view.param.${node.param}`;
  const set = async (value: ParamValue) => {
    if (value === param.default) return;
    const sent = { value };
    hold(sent);
    await setParam(scope, node.param, value);
    hold((now) => (now === sent ? null : now));
  };
  const at = held?.value ?? param.default;
  if (param.type === "select") return <Choice label={label} options={param.options.map((option) => ({ value: option.value, label: option.label ?? option.value }))} value={at as string} onChange={set} />;
  // Never the value sent: the figures beside it are the param's own symbol's.
  if (param.type === "symbol") return <SymbolInput label={label} value={param.default} eid={eid} onValueChange={set} />;
  if (param.type === "toggle") return <Switch eid={eid} label={label} caption on={at as boolean} onValueChange={set} />;
  const bounds = { min: param.min ?? undefined, max: param.max ?? undefined };
  return node.type === "slider" ? (
    <Slider label={label} value={at as number} {...bounds} step={stepOf(param)} eid={eid} onCommit={set} />
  ) : (
    <NumberInput label={label} value={at as number} {...bounds} step={param.step ?? undefined} eid={eid} onCommit={set} />
  );
}

/** What acts past the view, off until the view is whole. */
const Acts = ({ scope, children }: { scope: Scope; children: ReactNode }) => (
  <div className="stv-acts" inert={scope.pane.onParam !== undefined}>
    {children}
  </div>
);

/** Shows `symbol` on the chart this pane follows. */
async function show(chart: string | null, symbol: string) {
  if (!chart) return sayRefused("No chart is open to show it on");
  const post = setSymbol(chart, symbol);
  const answer = await act(post.path, post.body, post.patches ?? []);
  if (answer.status !== 200) sayRefused(answer.body);
}

function Action({ action, scope }: { action: ViewAction; scope: Scope }) {
  if (action.type === "set_param") return <Do eid="view.set_param" onClick={() => void setParam(scope, action.param, action.value)}>{setWords(scope.view, action.param, action.value)}</Do>;
  return (
    <Acts scope={scope}>
      <Outward action={action} scope={scope} />
    </Acts>
  );
}

function Outward({ action, scope }: { action: Exclude<ViewAction, { type: "set_param" }>; scope: Scope }) {
  if (action.type === "ask_draft") return <AskAgent text={action.text} row={scope.row} />;
  const symbol = symbolOf(action.symbol, scope);
  if (!symbol) return null;
  if (action.type === "set_symbol") return <Show symbol={symbol} onShow={(one) => show(scope.pane.chart, one)} />;
  const amount = (said: string | null | undefined) => (said == null ? undefined : word(said, scope));
  return <DraftOrder symbol={symbol} side={action.side} qty={amount(action.qty)} price={amount(action.price)} />;
}

const acting = (figure: ReactNode, action: ViewAction | null | undefined, scope: Scope) =>
  action ? (
    <Stack gap="s">
      {figure}
      <Action action={action} scope={scope} />
    </Stack>
  ) : (
    figure
  );

function Part({ node, scope }: { node: ViewNode; scope: Scope }): ReactNode {
  const children = "children" in node && node.children.map((child, i) => <Part key={i} node={child} scope={scope} />);
  switch (node.type) {
    case "stack":
      return <Stack row={node.dir === "row"}>{children}</Stack>;
    case "grid":
      return <Grid columns={node.columns ?? undefined}>{children}</Grid>;
    case "card":
      return (
        <Card title={node.title}>
          {children}
          {node.action && <Action action={node.action} scope={scope} />}
        </Card>
      );
    case "section":
      return <Section title={node.title}>{children}</Section>;
    case "slider":
    case "number_input":
    case "segmented":
    case "switch":
    case "symbol_input":
      return <Control node={node} scope={scope} />;
    case "text":
      return (
        <Words
          text={spoken(node.text, paramsOf(scope))}
          figures={Object.fromEntries(Object.entries(node.figures ?? {}).map(([name, { value, format }]) => [name, { value: bindingOf(value, scope), format: format ?? undefined }]))}
        />
      );
    case "stat":
      return acting(
        <Figure label={node.label} value={bindingOf(node.value, scope)} format={node.format ?? undefined} delta={node.delta ? bindingOf(node.delta, scope) : undefined} deltaFormat={node.delta_format ?? undefined} />,
        node.action,
        scope,
      );
    case "tick":
      return acting(<Live value={bindingOf(node.value, scope)} format={node.format ?? undefined} />, node.action, scope);
    case "table":
      return <Rows node={node} scope={scope} />;
    case "payoff":
      return <Payoff of={sourceOf(node.source, scope)} />;
    case "smile":
    case "surface":
      return <Smile of={sourceOf(node.source, scope)} tenors={node.type === "surface"} />;
    case "paths":
      return <Paths node={node} scope={scope} />;
    case "histogram":
      return <Histogram of={sourceOf(node.source, scope)} column={node.column} />;
    case "profile": {
      const over = <T extends ViewSource>(one: T | null | undefined) => (one ? { ...one, ...sourceOf(one, scope) } : undefined);
      return <Profile of={sourceOf(node.source, scope)} columns={node.columns} marks={over(node.marks)} line={over(node.line)} />;
    }
    case "levels":
      return <Levels price={bindingOf(node.price, scope)} levels={node.levels.map((level) => ({ ...level, value: bindingOf(level.value, scope) }))} />;
    case "candles":
      return <Candles of={sourceOf(node.source, scope)} levels={node.levels?.map(({ label, tone, value }) => ({ label, ...(tone && { tone }), value: bindingOf(value, scope) }))} />;
    case "repeat":
      return <Each of={sourceOf(node.source, scope)}>{(row) => <Part node={node.template} scope={{ ...scope, row }} />}</Each>;
  }
}

/** Its sort is the view's own, posted with it; a tape kept only while shown streams. */
function Rows({ node, scope }: { node: Extract<ViewNode, { type: "table" }>; scope: Scope }) {
  const of = sourceOf(node.source, scope);
  useTape(of, useRows(of.product as Parameters<typeof useRows>[0], new URLSearchParams(of.words).toString()).reread);
  return (
    <Acts scope={scope}>
      <Listing
        of={of}
        columns={columnsOf(node.columns ?? [])}
        sort={node.sort ? { id: node.sort.column, dir: node.sort.dir === "asc" ? 1 : -1 } : null}
        onSort={(to) => void scope.commit((view) => ({ ...view, root: swapped(view.root, node, { ...node, sort: to && { column: to.id, dir: to.dir === 1 ? "asc" : "desc" } }) }))}
        onShow={(symbol) => show(scope.pane.chart, symbol)}
      />
    </Acts>
  );
}

/** Holds its columns between renders, which `Lines` draws anew when they change. */
function Paths({ node, scope }: { node: Extract<ViewNode, { type: "paths" }>; scope: Scope }) {
  const columns = useMemo(() => columnsOf(node.columns), [node.columns]);
  return <Lines of={sourceOf(node.source, scope)} columns={columns} />;
}

/** Opens the view as a pane of its own TSX, floating over its desk until kept. */
function useEject({ deskId, paneId, props }: PaneProps) {
  const [busy, setBusy] = useState(false);
  const view = viewOf(props);
  const plugins = useNode<{ id: string; written?: { head: number | null } | null }[]>("plugins").data;
  // Off the layout: a pane's head stands outside its `PaneSource`.
  const layout = useNode<LayoutNode>(deskId && `desk/${deskId}/layout`).data;
  const pin = (layout?.panes.find((pane) => pane.paneId === paneId) ?? layout?.answers?.find((answer) => answer.pane_id === paneId))?.provider ?? null;
  const eject = async () => {
    if (!view || busy) return;
    setBusy(true);
    try {
      const { ejectViewToTsx, labelOf, readsOf, tradesOf, viewId } = await import("./eject");
      const own = `${viewId(view)}-${paneId}`;
      // One kept from this view before holds its id; a draft is drawn over in place.
      const kept = (one: string) => plugins?.some((row) => row.id === one && row.written?.head !== null);
      let id = own;
      for (let n = 2; kept(id); n++) id = `${own}-${n}`;
      const answer = await verb(`plugins/${id}/provisional`, { tsx: ejectViewToTsx(view, id, pin), title: labelOf(view), reads: readsOf(view), trades: tradesOf(view), ...(deskId && { desk: deskId }) });
      if (answer.status === 200) say("Ejected to TSX: Keep stores it as a plugin");
      else sayRefused(answer.body);
    } catch (error) {
      sayRefused(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  };
  return { busy, eject: () => void eject(), can: view !== null };
}

export function ViewTools(pane: PaneProps) {
  const { busy, eject, can } = useEject(pane);
  return <IconAct label="Eject to TSX" tip="Eject to TSX: the view as a pane whose code is yours" eid="stock.view.eject" icon={CodeXml} disabled={busy || !can} onClick={eject} />;
}

/** The same act under an answer, whose frame draws no pane tools. */
function Foot(pane: PaneProps) {
  const { busy, eject } = useEject(pane);
  return (
    <footer className="stv-foot" inert={pane.onParam !== undefined}>
      <Act eid="stock.view.eject_answer" disabled={busy} onClick={eject}>
        Eject to TSX
      </Act>
    </footer>
  );
}

export default function View(pane: PaneProps) {
  const { deskId, paneId } = pane;
  const view = viewOf(pane.props);
  const [said, tell] = useSaid();
  // The newest props: those drawn, or those a change posted since. A second change before the first is drawn stands on it.
  const drawn = useRef(view);
  const newest = useRef(view);
  if (drawn.current !== view) drawn.current = newest.current = view;
  const commit = async (change: (view: ViewProps) => ViewProps) => {
    tell(null);
    if (!deskId || !newest.current) return tell("This view is on no desk, so nothing in it can be set");
    const next = change(newest.current);
    newest.current = next;
    const answer = await setPaneProps(deskId, paneId, next);
    if (answer.status === 200) return;
    if (newest.current === next) newest.current = drawn.current;
    tell(refusalLine(answer.status, answer.body));
  };
  return (
    <section className="stv" data-eid="stock.view">
      <Said as="p" role="alert" className="stv-said" said={said} />
      {view ? (
        <>
          <Part node={view.root} scope={{ pane, view, commit }} />
          <Foot {...pane} />
        </>
      ) : (
        <p className="stv-empty" data-eid="stock.view.empty">
          No view yet: ask your agent for one
        </p>
      )}
    </section>
  );
}
