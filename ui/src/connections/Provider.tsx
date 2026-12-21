// A provider's page, top-down: what it is and how it stands (the summary line), then, linked, its Accounts, its Settings
// (the data and option switches, routing, data) and its Connection (stages, sign-in, plan, Unlink); then, behind one closed
// disclosure, what it covers, its Coverage and a data provider's plan per class. Unlinked: a Link per served stage, what linking adds, what it covers and its Coverage. Every value is `link` or
// `data/coverage`; every act a verb the wire lists, or the link sheet for anything that takes a secret.
import { createColumnHelper } from "@tanstack/react-table";
import { Fragment, useRef, useState, type ReactNode } from "react";
import { ChevronRight } from "lucide-react";
import { isFree, refusal, type FormsNode } from "../link/forms";
import { CAN_LINES, type FlowsNode } from "../link/flows";
import { named } from "@taji/kit/link/forms";
import Mark from "@taji/kit/shell/Mark";
import { openLink, unlockAgain } from "../link/Sheet";
import { type AccountRow, type LinkNode, act, invalidate, useDisplayTz, useNode, verb } from "@taji/plugin";
import { hold, rowsState } from "@taji/plugin/window";
import Table, { features } from "@taji/kit/table/Table";
import { Popover } from "@base-ui/react/popover";
import { Tabs } from "@base-ui/react/tabs";
import { Button } from "@taji/kit/liquikit/button";
import Flip from "@taji/kit/ui/Flip";
import TabBar from "@taji/kit/ui/TabBar";
import type { FreshRow } from "@taji/kit/connections/fresh";
import type { Coverage as ClassCoverage } from "../data/model";
import { ClassPanel, VIEWS, type View } from "./Matrix";
import Switch from "@taji/kit/ui/Switch";
import { useWakeOptIn } from "../agent/wakeOptIn";
import LiveMark from "@taji/kit/ui/LiveMark";
import SaidLine, { type SaidValue, useSaid } from "@taji/kit/ui/Said";
import { StageTag, useMarks } from "@taji/kit/book/AccountFace";
import Pick, { type Option } from "./Pick";
import { Back } from "./Back";
import RowConfirm from "./Confirm";
import RowState, { HandRow } from "./RowState";
import type { components } from "@taji/wire";
import {
  accountsOf,
  aboutOf,
  addsLine,
  strategyActs,
  strategyPath,
  CLASSES,
  classesOf,
  dataOn,
  formFor,
  heldBy,
  keyless,
  optionsOf,
  panelRows,
  spaced,
  stagesOf,
  type Strategy,
  type Cap,
  type CoverageNode,
  type LinkedOption,
  type PanelsNode,
  type PluginKind,
  type ProviderRow,
} from "./model";
import { enter } from "@taji/kit/shell/keys";
import Act, { actClass } from "@taji/kit/ui/Act";

const TIER: Record<string, string> = { basic: "Basic", atp: "Algo Trader Plus", plan: "Monthly plan", usage: "Pay as you go" };
/** The kernel's fixed tail on a failed or unbound row's reason: `<why>; retries after <UTC second>`, or `rebinds after` once rate limited. */
const AFTER = /; (retries|rebinds) after (\S+)$/;
/** Routing shows this many accounts as faces; the rest are a count. */
const FACES = 3;

/** Each provider's heading takes focus as it mounts. */
const focusIn = (el: HTMLElement | null) => void el?.focus();
const usd = (n: string) => `$${Number(n).toLocaleString("en-US")}`;

/**
 * The page's switch: whether Taji reads `key`'s data, kept as `data.<key>` and shown at once as the kernel's
 * `link.data.<key>.enabled`, which its push of `link` then replaces. `linked`: whether the kernel holds `key` linked.
 */
export function switchData(key: string, on: boolean, linked: boolean) {
  hold(`data.${key}`, on);
  return act("ui/settings/set", { key: `data.${key}`, value: on }, [
    { key: "link", field: ["data", key, "enabled"], apply: (prior) => switched(prior as LinkNode | undefined, key, on, linked) },
  ]);
}

/** `link` with `key`'s data switched; unchanged for a provider the kernel holds unlinked, which it gives no row. */
function switched(link: LinkNode | undefined, key: string, on: boolean, linked: boolean): LinkNode | undefined {
  const entry = link?.data?.[key];
  if (!link || !(linked || (entry !== null && typeof entry === "object"))) return link;
  return { ...link, data: { ...link.data, [key]: { tier: null, expired: false, ...entry, enabled: on } } };
}

/** A provider's option switch, shown at once as the kernel's `link.data.<key>.options` entry, which its push of `link` then replaces. */
function switchOption(key: string, option: string, on: boolean) {
  return act("ui/settings/set", { key: `data.${key}.${option}`, value: on }, [
    {
      key: "link",
      field: ["data", key, "options", option],
      apply: (prior) => {
        const link = prior as LinkNode | undefined;
        const entry = link?.data?.[key];
        if (!link || !entry?.options) return link;
        return { ...link, data: { ...link.data, [key]: { ...entry, options: entry.options.map((one) => (one.key === option ? { ...one, on } : one)) } } };
      },
    },
  ]);
}

/** One option's switch with its caption and, while on, how it fares: a down reason with Reopen, else the note. */
function OptionRow({ provider, option, off }: { provider: string; option: LinkedOption; off: boolean }) {
  const [said, say] = useSaid();
  const [signing, setSigning] = useState(false);
  const { state } = option;
  const down = state !== null && typeof state === "object" ? state : null;
  return (
    <div className="vr" data-eid={`prov.page.opt.${option.key}`}>
      <span className="two ppage-opt">
        <span className="ls-label">{option.label}</span>
        <span className="ppage-opt-cap">{option.caption}</span>
        {option.on && state !== null && (
          <SaidLine className="ppage-opt-cap" data-eid={`prov.page.opt.${option.key}.state`}>
            {typeof state === "string" ? state : state.reason}
          </SaidLine>
        )}
      </span>
      <Said words={said} eid={`prov.page.opt.${option.key}.reopen.said`} />
      {option.on && down?.reopen && (
        <Button
          variant="glass"
          size="small"
          data-eid={`prov.page.opt.${option.key}.reopen`}
          aria-label={`Reopen ${option.label}`}
          onClick={async () => {
            say(null);
            const answer = await verb("link/data/reopen", { provider });
            if (answer.status !== 200) say(refusal(answer.status, answer.body));
          }}
        >
          Reopen
        </Button>
      )}
      {option.signed_in && (
        <Button
          variant="glass"
          size="small"
          data-eid={`prov.page.opt.${option.key}.sign_out`}
          aria-label={`Sign out of ${option.label}`}
          disabled={signing}
          aria-busy={signing}
          onClick={async () => {
            say(null);
            setSigning(true);
            try {
              const answer = await verb("link/data/sign_out", { provider, option: option.key });
              if (answer.status !== 200) say(refusal(answer.status, answer.body));
            } finally {
              setSigning(false);
            }
          }}
        >
          {signing ? "Signing out…" : `Sign out of ${option.label}`}
        </Button>
      )}
      <Switch
        on={option.on}
        label={option.label}
        eid={`prov.page.opt.${option.key}.switch`}
        disabled={off ? "Data off" : undefined}
        onValueChange={(next) => void switchOption(provider, option.key, next)}
      />
    </div>
  );
}

/** A refusal said under the act it answers. */
function Said({ words, eid }: { words: SaidValue | null; eid: string }) {
  return <SaidLine className="vr-said" data-eid={eid} said={words} />;
}

/** With no `label`, its heading is the disclosure's it sits in. */
function Section({ label, eid, children }: { label?: string; eid: string; children: ReactNode }) {
  return (
    <section className="psec" data-eid={eid}>
      {label && <h3 className="psec-label">{label}</h3>}
      {children}
    </section>
  );
}

/**
 * One setting per class as one read-only line, "All classes: <value>" while every class agrees, opening to today's
 * pick per class when asked or when they differ; once open it stays open until hidden, so a pick never folds the rows
 * under the pointer.
 */
function PerClass(props: {
  eid: "routing" | "data";
  label: string;
  caption: string;
  classes: { cls: string; name: string }[];
  options: Option<string>[];
  valueOf: (cls: string) => string;
  pickLabel: (name: string) => string;
  rowEid: (cls: string) => string;
  saidOf: (cls: string) => SaidValue | null;
  onPick: (cls: string, to: string) => void;
}) {
  const { eid, label, caption, classes, options, valueOf, pickLabel, rowEid, saidOf, onPick } = props;
  const first = valueOf(classes[0]!.cls);
  const uniform = classes.every((one) => valueOf(one.cls) === first);
  const [open, setOpen] = useState(!uniform);
  if (!uniform && !open) setOpen(true);
  return (
    <>
      <div className="vr" data-eid={`prov.page.${eid}`}>
        <span className="ls-label">{label}</span>
        <span className="vr-val" data-eid={`prov.page.${eid}.all`}>
          {uniform ? `All classes: ${options.find((one) => one.id === first)?.label ?? first}` : "By class"}
        </span>
        {uniform && (
          <>
            <span className="vr-said" />
            <button type="button" className="cx-show" data-eid={`prov.page.${eid}.show`} aria-expanded={open} onClick={() => setOpen((was) => !was)}>
              {open ? "Hide" : "By class"}
            </button>
          </>
        )}
      </div>
      {open && (
        <div className="ppage-classes">
          {classes.map((one) => (
            <div className="vr" key={one.cls} data-eid={rowEid(one.cls)}>
              <span className="ls-label">{one.name}</span>
              <Said words={saidOf(one.cls)} eid={`${rowEid(one.cls)}.said`} />
              <Pick options={options} value={valueOf(one.cls)} label={pickLabel(one.name)} eid={`${rowEid(one.cls)}.pick`} onPick={(to) => onPick(one.cls, to)} />
            </div>
          ))}
          <p className="psec-cap">{caption}</p>
        </div>
      )}
    </>
  );
}

/** `row`: the provider's row; `cls`, the class its Coverage opens on where it has that class (the address's `class=`). */
export default function ProviderPage({
  row,
  link,
  node,
  panels,
  rows,
  all,
  fresh,
  plugins,
  cls,
  onBack,
}: {
  row: ProviderRow;
  link: LinkNode | undefined;
  node: CoverageNode;
  panels: PanelsNode;
  rows: ProviderRow[];
  all: Cap[];
  fresh: FreshRow[];
  plugins: PluginKind[];
  cls: string;
  onBack: () => void;
}) {
  const { key, kind, linked } = row;
  const zone = useDisplayTz();
  const name = named(key);
  const logo = useMarks()(key);
  const data = kind === "data";
  const flows = useNode<FlowsNode>("flows").data;
  const venue = link?.venues?.[key];
  const env = venue?.source === "env";
  const oauth = venue?.method === "oauth";
  const held = link?.linking;
  const linking = held && held.verb !== null ? held : null;
  const accounts = accountsOf(link, key);
  const forms = useNode<FormsNode>("link/forms").data?.forms ?? [];
  const stages = stagesOf(link, key, forms);
  const classes = classesOf(node, key);
  const covers = panelRows(panels, node, key);
  const about = aboutOf(panels, key);
  const adds = linked ? null : addsLine(node, link, forms, plugins, key);
  const on = dataOn(link, key);
  const options = optionsOf(link, key);
  // A provider with no form has no key to speak of: while down, its status is why.
  const down = keyless(key, forms) ? row.down : null;
  const rawTier = venue?.tier ?? link?.data?.[key]?.tier;
  const tier = typeof rawTier === "string" ? (TIER[rawTier] ?? rawTier) : undefined;
  const accountsState = rowsState(accounts);
  const [saidRow, setSaidRow] = useState<string | null>(null);
  const [said, say] = useSaid();
  const [busy, setBusy] = useState<string | null>(null);
  const [unlinking, setUnlinking] = useState(false);
  const [more, setMore] = useState(false);
  const saidOf = (row: string) => (saidRow === row ? said : null);

  const post = async (row: string, path: string, body: unknown): Promise<boolean> => {
    setBusy(row);
    say(null);
    const answer = await verb(path, body);
    setBusy(null);
    if (answer.status !== 200) {
      setSaidRow(row);
      say(refusal(answer.status, answer.body));
    }
    await invalidate("link");
    return answer.status === 200;
  };
  const redoOf = (form: string) => forms.find((one) => one.form === form)?.redo ?? "Link again";
  const relink = forms.find((one) => one.plugin === key)?.relink ?? "Sign-in";
  const when = (utc: number) =>
    new Date(utc * 1000).toLocaleString("en-US", { timeZone: zone, month: "short", day: "numeric", hour: "2-digit", minute: "2-digit", hour12: false });

  const status = keyless(key, forms) ? `${on ? "On" : "Off"} · no key needed` : data ? "Linked · key in your vault" : oauth ? "Linked · signed in" : env ? "Linked · key from the environment" : "Linked · key in your vault";
  const unlink = async () => {
    const ok = await post("unlink", data ? "link/data/unlink" : "link/venue/unlink", data ? { provider: key } : { venue: key });
    // A refusal is said under the act, so the confirm closes over it.
    if (ok) onBack();
    else setUnlinking(false);
  };

  // A data provider's plan per class, the classes known; none known draws nothing.
  const plans = rawTier !== null && typeof rawTier === "object" ? planRows(rawTier) : [];
  // Linked, what it gives, its Coverage and its plans sit behind one closed disclosure, so the page ends at the Connection group.
  const facts = (
    <>
      {covers.length > 0 && (
      <Section label={linked ? undefined : `What ${name} gives you`} eid="prov.page.coverage">
        <div className="vrows">
          {covers.map((one) => (
            <div className="vr" key={one.panel} data-eid={`prov.page.covers.${one.panel}`}>
              <span className="ls-label">{one.title}</span>
              <span className="vr-val">
                {one.products.map((product, k) => (
                  <Fragment key={product.word}>
                    {k > 0 && " · "}
                    {product.word}
                    {product.after && <span className="vr-after">{product.after}</span>}
                  </Fragment>
                ))}
                {one.scope && ` · ${one.scope}`}
                {one.after && <span className="vr-after">{one.after}</span>}
              </span>
            </div>
          ))}
        </div>
      </Section>
      )}
      {classes.length > 0 && (
        <Section label="Coverage" eid="prov.page.classes">
          <ProviderCoverage row={row} node={node} classes={classes} first={cls} all={all} rows={rows} fresh={fresh} panels={panels} />
        </Section>
      )}
      {plans.length > 0 && (
        <Section label="Plan" eid="prov.page.plan">
          <PlanTable rows={plans} />
        </Section>
      )}
    </>
  );

  const routed = classes.filter((one) => one.trades && link?.prefer?.orders[one.cls] !== undefined);
  const served = classes.filter((one) => one.serves && link?.prefer?.data[one.cls] !== undefined);
  const sources = [{ id: "intelligent", label: "Intelligent" }, { id: key, label: name }];
  const pinned = (cls: string) => {
    const now = link?.prefer?.data[cls]?.[0];
    return now === key || accounts.some((row) => row.id === now) ? key : "intelligent";
  };
  const twoStages = !data && stages.length === 2;
  const venuePlan = !data && (tier !== undefined || venue?.plans === true);
  const unlinkable = !env && !keyless(key, forms);
  const faces = [{ id: "intelligent", label: "Intelligent" }, ...accounts.slice(0, FACES).map((row) => ({ id: row.id, label: row.alias }))];
  const routeOf = (cls: string) => {
    const now = link?.prefer?.orders[cls];
    return faces.some((face) => face.id === now) ? now! : "intelligent";
  };

  return (
    <div className="ppage" data-eid={`prov.page.${key}`}>
      <div className="ppage-head">
        <Back onBack={onBack} eid="prov.page.back" />
        <div className="ppage-title">
          <h2 key={key} ref={focusIn} tabIndex={-1}>
            {logo ? <img className="prov-logo" src={logo.src} style={{ height: logo.height }} alt="" /> : <Mark size={20} />}
            {name}
            {isFree(key) && <span className="tier">(Free)</span>}
          </h2>
        </div>
        {about && (
          <p className="ppage-about" data-eid="prov.page.about">
            {about}
          </p>
        )}
        <div className="ppage-sum" data-eid="prov.page.summary">
          <SaidLine className="ppage-cap" data-eid="prov.page.status">
            {linking ? `Linking ${linking.record}…` : (down?.reason ?? (linked ? status : "Not linked"))}
          </SaidLine>
          {!data &&
            linked &&
            stages
              .filter((one) => one.sealed)
              .map(({ env: stage }) => (
                <span key={stage} className={stage === "live" ? "acc-chip live" : "acc-chip"} data-eid={`prov.page.summary.stage.${stage}`}>
                  {stage === "live" ? "Live" : "Paper"}
                </span>
              ))}
          {!data && linked && accountsState !== null && (
            <span className="ppage-sum-accounts" data-eid="prov.page.summary.accounts">
              {accounts.length === 1 ? "1 account" : `${accounts.length} accounts`}
              {accountsState !== "bound" && <RowState state={accountsState} />}
            </span>
          )}
          {tier && <span data-eid="prov.page.summary.plan">{tier}</span>}
          {venue?.relink && typeof venue.refresh_by_utc === "number" && (
            <span className="stale" data-eid="prov.page.summary.signin">{`${relink} due ${when(venue.refresh_by_utc)}: sign in again`}</span>
          )}
        </div>
        {env && <span className="ppage-cap">Set in the environment; Taji cannot change it here</span>}
        {!linked && <LinkActs row={row} forms={forms} flows={flows} />}
      </div>
      {/* Outside the fieldset: a scroll region inside a disabled one is no tab stop, so the table holds its own acts. */}
      {!data && linked && (
        <Section label="Accounts" eid="prov.page.accounts">
          <Accounts rows={accounts} held={linking ? `Linking ${linking.record}…` : undefined} />
        </Section>
      )}
      <fieldset className="ppage-acts" disabled={linking !== null}>
        {!linked && adds && (
          <Section label="What linking adds" eid="prov.page.adds">
            <p className="psec-cap">{adds}</p>
          </Section>
        )}
        {linked && (
          <Section label="Settings" eid="prov.page.settings">
            <div className="vrows">
              <div className="vr">
                <span className="ls-label">{`Use ${name}'s data`}</span>
                <SaidLine className="vr-said" data-eid="prov.page.use.said">
                  {on ? null : `Off. Taji reads nothing from ${name}${data ? "." : "; your account stays linked."}`}
                </SaidLine>
                <Switch
                  on={on}
                  label={`Use ${name}'s data`}
                  eid="prov.page.use"
                  disabled={linking ? `Linking ${linking.record}…` : undefined}
                  onValueChange={(next) => {
                    void switchData(key, next, true);
                  }}
                />
              </div>
              {options.map((option) => (
                <OptionRow key={option.key} provider={key} option={option} off={!on} />
              ))}
              {!data && accounts.length > 0 && routed.length > 0 && (
                <PerClass
                  eid="routing"
                  label="Order routing"
                  caption={`Which account an order with no account named goes to.${accounts.length > FACES ? ` And ${accounts.length - FACES} more accounts.` : ""}`}
                  classes={routed}
                  options={faces}
                  valueOf={routeOf}
                  pickLabel={(name) => `${name} orders go to`}
                  rowEid={(cls) => `prov.page.route.${cls}`}
                  saidOf={(cls) => saidOf(`route.${cls}`)}
                  onPick={(cls, to) => void post(`route.${cls}`, "link/prefer", { kind: "orders", class: cls, value: to })}
                />
              )}
              {served.length > 0 && (
                <PerClass
                  eid="data"
                  label="Chart data"
                  caption="Which provider a chart reads this class from."
                  classes={served}
                  options={sources}
                  valueOf={pinned}
                  pickLabel={(name) => `${name} data from`}
                  rowEid={(cls) => `prov.page.data.${cls}`}
                  saidOf={(cls) => saidOf(`data.${cls}`)}
                  onPick={(cls, to) => void post(`data.${cls}`, "link/prefer", { kind: "data", class: cls, value: to === "intelligent" ? [] : [to] })}
                />
              )}
            </div>
          </Section>
        )}
        {linked && (twoStages || oauth || venuePlan || unlinkable) && (
          <Section label="Connection" eid="prov.page.connection">
            <div className="vrows">
              {twoStages &&
                stages.map(({ env: stage, sealed }) => {
                  const form = formFor(key, stage, forms);
                  const flow = flows?.[form];
                  return (
                    <div className="vr" key={stage} data-eid={`prov.page.stage.${stage}`}>
                      <span className="ls-label">{stage === "paper" ? "Paper" : "Live"}</span>
                      <span className="vr-val">{sealed ? "Linked" : "Not linked"}</span>
                      <span className="vr-said" />
                      {flow?.hand ? (
                        <HandRow flow={flow} />
                      ) : (
                        !(sealed && env) && (
                          <Act className="vr-act" onClick={() => openLink(form)}>
                            {sealed ? redoOf(form) : "Link"}
                          </Act>
                        )
                      )}
                    </div>
                  );
                })}
              {oauth && (
                <div className="vr" data-eid="prov.page.signin">
                  <span className="ls-label">Sign-in</span>
                  {typeof venue?.refresh_by_utc === "number" && (
                    <span className={venue.relink ? "vr-val stale" : "vr-val"}>{`Due ${when(venue.refresh_by_utc)}`}</span>
                  )}
                  <span className="vr-said" />
                  <Act className="vr-act" onClick={() => openLink(formFor(key, stages[0]?.env ?? "live", forms))}>
                    Sign in again
                  </Act>
                </div>
              )}
              {venuePlan && (
                <div className="vr" data-eid="prov.page.plan">
                  <span className="ls-label">Plan</span>
                  {tier === undefined ? <span className="vr-val stale">Not detected</span> : <span className="vr-val">{tier}</span>}
                  <Said words={saidOf("plan")} eid="prov.page.plan.said" />
                  <Act className="vr-act" disabled={busy === "plan"} onClick={() => void post("plan", "link/venue/redetect", {})}>
                    {busy === "plan" ? "Checking…" : "Check again"}
                  </Act>
                </div>
              )}
              {unlinkable && (
                <div className="vr">
                  <Popover.Root open={unlinking} onOpenChange={setUnlinking}>
                    <Popover.Trigger className={actClass("danger", "vr-act")} data-eid="prov.page.unlink">
                      {`Unlink ${name}`}
                    </Popover.Trigger>
                    <RowConfirm
                      title={`Unlink ${name}?`}
                      words={data ? "The key leaves your vault." : "The key leaves your vault. Orders already working stay at the venue."}
                      act="Unlink"
                      eid="prov.page.unlink"
                      busy={busy === "unlink"}
                      onAct={() => void unlink()}
                    />
                  </Popover.Root>
                  <Said words={saidOf("unlink")} eid="prov.page.unlink.said" />
                </div>
              )}
            </div>
          </Section>
        )}
        {linked && (covers.length > 0 || classes.length > 0 || plans.length > 0) ? (
          <div className="ppage-more" data-eid="prov.page.more">
            <h3 className="psec-label">
              <button type="button" className="ppage-fold" data-eid="prov.page.more.show" aria-expanded={more} onClick={() => setMore((was) => !was)}>
                <ChevronRight className="ppage-fold-chev" size={16} strokeWidth={1.75} aria-hidden />
                {`What ${name} gives you`}
              </button>
            </h3>
            {more && facts}
          </div>
        ) : (
          facts
        )}
      </fieldset>
      <p className="ppage-cap" data-eid="prov.page.licence">
        Taji is open source under Apache-2.0, with no warranty. Source:{" "}
        <a href="https://github.com/TajiAI/Taji" target="_blank" rel="noreferrer">
          github.com/TajiAI/Taji
        </a>
      </p>
    </div>
  );
}

/** An unlinked provider's door: a Link per served stage in its form's words, or the agent's pill while a flow is handed. */
function LinkActs({ row, forms, flows }: { row: ProviderRow; forms: FormsNode["forms"]; flows: FlowsNode | undefined }) {
  const staged = stagesOf(undefined, row.key, forms);
  const doors = staged.length ? staged.map(({ env }) => formFor(row.key, env, forms)) : row.form ? [row.form] : [];
  if (doors.length === 0) return null;
  return (
    <div className="ppage-link" data-eid="prov.page.link">
      {doors.map((form) => {
        const flow = flows?.[form];
        return flow?.hand ? (
          <HandRow key={form} flow={flow} />
        ) : (
          <Button key={form} variant="prominent" size="small" data-eid={`prov.page.link.${form}`} data-form={form} disabled={row.unseated !== null} onClick={() => openLink(form)}>
            {forms.find((one) => one.form === form)?.act ?? "Link"}
          </Button>
        );
      })}
    </div>
  );
}

/** One class's Orders or Data sheet, this provider's column alone, under a bar of the classes it trades or serves. */
function ProviderCoverage(props: {
  row: ProviderRow;
  node: CoverageNode;
  classes: { cls: string; name: string; trades: boolean; serves: boolean }[];
  first: string;
  all: Cap[];
  rows: ProviderRow[];
  fresh: FreshRow[];
  panels: PanelsNode;
}) {
  const { row, node, classes, first, all, rows, fresh, panels } = props;
  const [cls, setCls] = useState(classes.some((one) => one.cls === first) ? first : classes[0]!.cls);
  const trades = classes.find((one) => one.cls === cls)?.trades ?? false;
  const [view, setView] = useState<View>(row.kind === "venue" && trades ? "orders" : "data");
  const cov = useNode<ClassCoverage>(`data/coverage/${cls}`);
  return (
    <Tabs.Root className="pcov" value={cls} onValueChange={(next) => setCls(next as string)}>
      <div className="pcov-head">
        <TabBar value={cls} label={`${named(row.key)}'s classes`} eid="prov.page.tabs" tabs={classes.map((one) => ({ value: one.cls, name: one.name, eid: `prov.page.tab.${one.cls}` }))} />
        <Flip faces={VIEWS} value={view} onValueChange={setView} eid="prov.page.view" />
      </div>
      <Tabs.Panel value={cls} data-eid={`prov.page.cov.${cls}`}>
        <ClassPanel
          node={node}
          cls={cls}
          all={all}
          rows={rows}
          provider={row.key}
          cov={cov.data}
          refused={cov.data === undefined ? cov.error : null}
          fresh={fresh}
          view={view}
          panels={panels}
        />
      </Tabs.Panel>
    </Tabs.Root>
  );
}

/** A per-class plan in Connections' words, a class whose plan is not known left out. */
function planRows(tiers: Record<string, string | null>) {
  return CLASSES.flatMap((one) => {
    const word = CAN_LINES.find(([grant]) => grant === tiers[one.id])?.[1];
    return word ? [{ name: one.name, word, held: tiers[one.id] !== "refused" }] : [];
  });
}

/** A data provider's plan per class, drawn as its Coverage sheet is. */
function PlanTable({ rows }: { rows: { name: string; word: string; held: boolean }[] }) {
  return (
    <div className="tbl fit sheet one">
      <table aria-label="Plan">
        <thead>
          <tr>
            <th scope="col">Class</th>
            <th scope="col" className="c">
              Plan
            </th>
          </tr>
        </thead>
        <tbody>
          {rows.map(({ name, word, held }) => (
            <tr key={name} className="row">
              <td className="type">{name}</td>
              <td className="c" data-state={held ? "covered" : undefined}>
                <span className="v">{word}</span>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

type Editing = { id: string; text: string } | null;

/** The venue's accounts: the alias edits in place; a live row's Auto-route and every row's Agent approvals flip. */
function Accounts({ rows, held }: { rows: AccountRow[]; held?: string }) {
  const zone = useDisplayTz();
  const [editing, setEditing] = useState<Editing>(null);
  const [said, setSaid] = useState<{ id: string; words: string } | null>(null);
  const [asking, setAsking] = useState<string | null>(null);
  const anchors = useRef(new Map<string, HTMLElement>());

  const answer = async (id: string, path: string, body: unknown): Promise<boolean> => {
    setSaid(null);
    const got = await verb(path, body);
    if (got.status !== 200) setSaid({ id, words: refusal(got.status, got.body) });
    else await invalidate("link");
    return got.status === 200;
  };
  const commit = async () => {
    if (!editing) return;
    const { id, text } = editing;
    if (await answer(id, "link/account/alias", { id, alias: text })) setEditing(null);
  };
  const field = (row: AccountRow, shown: ReactNode, eid: string) =>
    editing?.id === row.id ? (
      <input
        className="cell-field"
        autoFocus
        data-eid={`${eid}.field`}
        value={editing.text}
        aria-label="Account name"
        onChange={(event) => setEditing({ ...editing, text: event.target.value })}
        onKeyDown={(event) => {
          if (enter(event)) void commit();
          if (event.key === "Escape") {
            event.stopPropagation();
            setEditing(null);
            setSaid(null);
          }
        }}
      />
    ) : (
      <button
        type="button"
        className="cell-edit"
        data-eid={eid}
        disabled={held !== undefined}
        onClick={() => setEditing({ id: row.id, text: row.alias })}
      >
        {shown}
      </button>
    );

  const col = createColumnHelper<typeof features, AccountRow>();
  const columns = col.columns([
    col.display({
      id: "account",
      header: "Account",
      cell: (c) => {
        const { id, kind, live, state, reason } = c.row.original;
        const tail = reason ? AFTER.exec(reason) : null;
        return (
          <span className="two">
            <span className="acct-line">
              {field(c.row.original, c.row.original.alias, "prov.page.alias")}
              <StageTag live={live} />
            </span>
            <span className="t3">
              {kind && `${kind} · `}
              <span className="handle">{id}</span>
            </span>
            {reason && (state === "failed" || state === "unbound") && (
              <span className="acct-reason" data-eid="prov.page.reason">
                {tail ? reason.slice(0, tail.index) : reason}
                {tail && (
                  <span className="vr-after">
                    {tail[1] === "retries" ? "Retries" : "Rebinds"} at {new Date(tail[2]!).toLocaleTimeString(undefined, { timeZone: zone })}
                  </span>
                )}
              </span>
            )}
          </span>
        );
      },
    }),
    col.display({
      id: "status",
      header: "Status",
      meta: { width: "120px" },
      cell: (c) => {
        const { state } = c.row.original;
        if (state === "locked")
          return (
            <span className="two">
              <RowState state={state} />
              <Act className="vr-act" eid="prov.page.unlock" disabled={held !== undefined} onClick={() => unlockAgain()}>
                Unlock
              </Act>
            </span>
          );
        return <RowState state={state} />;
      },
    }),
    col.display({
      id: "route",
      header: "Auto-route",
      meta: { width: "104px" },
      cell: (c) =>
        c.row.original.live ? (
          <Switch
            on={c.row.original.approved}
            label="Auto-route"
            eid="prov.page.approve"
            disabled={held}
            onValueChange={(to) => void answer(c.row.original.id, `link/accounts/${c.row.original.id}/approve`, { approved: to })}
          />
        ) : (
          <span className="t3">Always</span>
        ),
    }),
    col.display({
      id: "approvals",
      header: () => (
        <>
          Agent
          <br />
          approvals
        </>
      ),
      meta: { width: "100px" },
      cell: (c) => {
        const { id, approvals } = c.row.original;
        const route = `link/accounts/${id}/approvals`;
        return (
          // The cell remounts with every render of Accounts, so the confirm's open state is Accounts'.
          <Popover.Root open={asking === id} onOpenChange={(next) => setAsking(next ? id : null)}>
            <span data-tip="On: an agent's order on this account waits for your approval here. Off: it is sent at once." ref={(el) => void (el ? anchors.current.set(id, el) : anchors.current.delete(id))}>
              <Switch on={approvals} label="Agent approvals" eid="prov.page.approvals" disabled={held} onValueChange={(to) => (to ? void answer(id, route, { on: true }) : setAsking(id))} />
            </span>
            <RowConfirm
              anchor={{ get current() { return anchors.current.get(id) ?? null; } }}
              title="Turn off agent approvals?"
              words="An agent's orders on this account will be sent at once, without waiting for approval here."
              act="Turn off"
              eid="prov.page.approvals.off"
              onAct={() => {
                setAsking(null);
                void answer(id, route, { on: false });
              }}
            />
          </Popover.Root>
        );
      },
    }),
    ...(rows.some((row) => Number(row.allocated_usd) > 0)
      ? [
          col.display({
            id: "allocated",
            header: "Allocated",
            meta: { width: "136px" },
            cell: (c) => (Number(c.row.original.allocated_usd) > 0 ? usd(c.row.original.allocated_usd) : "None"),
          }),
        ]
      : []),
  ]);
  return (
    <Table
      columns={columns}
      rows={rows}
      rowKey={(row) => row.id}
      empty="No account yet: a link mints one."
      rowProps={(row) => ({ "data-eid": `prov.page.account.${row.id}` })}
      after={(row) => (
        <>
          {row.strategies.length > 0 && (
            <tr className="detail" data-eid={`prov.page.autos.${row.id}`}>
              <td colSpan={columns.length}>
                <Strategies rows={row.strategies} />
              </td>
            </tr>
          )}
          {said?.id === row.id && (
            <tr className="said">
              <td colSpan={columns.length} className="problem" aria-live="polite">
                {said.words}
              </td>
            </tr>
          )}
        </>
      )}
    />
  );
}

type Stopped = components["schemas"]["StrategyStopped"];
const STATE: Record<Strategy["state"], string> = { proposed: "Awaiting your arm", armed: "Armed", held: "Held", expired: "Expired" };
const ACT_WORD = { arm: "Arm", halt: "Halt", disarm: "Disarm", resume: "Resume" } as const;

/** What a halt or disarm cancelled and what it left working, in a line. */
function stoppedLine(stopped: Stopped): string {
  const cancelled = stopped.cancelled.map((one) => `${one.intent} ${spaced(one.outcome)}`);
  const left = stopped.left.map((one) => `${one.intent} (${one.why})`);
  return [
    `${stopped.state === "held" ? "Halted" : "Disarmed"}.`,
    cancelled.length ? `Cancelled ${cancelled.join(", ")}.` : "Nothing to cancel.",
    left.length > 0 && `Left working ${left.join(", ")}.`,
  ]
    .filter(Boolean)
    .join(" ");
}

function StrategyWake({ keyed }: { keyed: string }) {
  const [on, set] = useWakeOptIn("strategies", keyed);
  return <Switch eid="strategy.wake" label="Start my agent when Taji holds it" caption on={on} onValueChange={set} />;
}

/**
 * An account's strategies: each row's state, caps and capital, why it is held, whether Taji's hold starts the agent, and
 * its acts. Halt and Disarm post from the page; Arm and Resume open the sheet, on the phone too.
 */
function Strategies({ rows }: { rows: Strategy[] }) {
  const [busy, setBusy] = useState<string | null>(null);
  const [said, setSaid] = useState<{ key: string; words: string; problem: boolean } | null>(null);

  const stop = async (row: Strategy, id: string, act: "halt" | "disarm") => {
    setBusy(id);
    setSaid(null);
    const got = await verb(`strategies/${strategyPath(row)}/${act}`, {});
    setBusy(null);
    setSaid({ key: id, words: got.status === 200 ? stoppedLine(got.body as Stopped) : refusal(got.status, got.body), problem: got.status !== 200 });
    await Promise.all([invalidate("link"), invalidate("strategies")]);
  };

  return (
    <ul className="autos">
      {rows.map((row) => {
        // A key can list twice: its row, and a newer proposal for it.
        const id = `${row.key}:${row.state}`;
        const held = heldBy(row);
        return (
          <li key={id} className="auto" data-eid={`prov.page.auto.${strategyPath(row)}`} data-state={row.state}>
            <span className="two">
              <span className="auto-name">
                {row.plugin} · {row.name}
                {row.side === "live" && <LiveMark eid="prov.page.auto.live" />}
              </span>
              <span className="t3">
                {STATE[row.state]} · {usd(row.capital_usd)} capital · at most {usd(row.caps.notional_cap)} an order,{" "}
                {row.caps.max_intents_per_minute} orders a minute
              </span>
              {held.length > 0 && (
                <span className="t3" data-eid="prov.page.auto.held">
                  {held.join(" · ")}
                </span>
              )}
              {row.conditions.length > 0 && (
                <span className="t3" data-eid="prov.page.auto.conditions">
                  Conditions: {row.conditions.map(spaced).join(", ")}
                </span>
              )}
              {row.by_hand && row.state === "proposed" && <span className="t3">Arms by hand, in the sheet</span>}
              {said?.key === id && (
                <span className={said.problem ? "problem" : "t3"} aria-live="polite" data-eid="prov.page.auto.said">
                  {said.words}
                </span>
              )}
              {(row.state === "armed" || row.state === "held") && <StrategyWake keyed={strategyPath(row)} />}
              <span className="auto-acts">
                {strategyActs(row).map((one) => (
                  <Act
                    key={one}
                    className="vr-act"
                    variant={one === "disarm" ? "danger" : undefined}
                    eid={`prov.page.auto.${one}`}
                    disabled={busy === id}
                    onClick={() => (one === "halt" || one === "disarm" ? void stop(row, id, one) : openLink(one, strategyPath(row)))}
                  >
                    {ACT_WORD[one]}
                  </Act>
                ))}
              </span>
            </span>
          </li>
        );
      })}
    </ul>
  );
}
