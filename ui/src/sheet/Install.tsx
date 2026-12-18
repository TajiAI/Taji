// The sheet's plugins: `form=plugins`, the installed rows, those the agent wrote, then the registry's offers, and `form=install&target=<id>`, an
// offer's consent page. Every line consent shows is the kernel's (`install::lines`), drawn verbatim; Install posts the
// digest of the lines drawn, so what was read is what the kernel installs. A line holding a text (a skill, a script)
// draws it in a box of its own, and Install arms once every box is scrolled to its end. A plugin's readiness (`readiness`)
// says what it needs on each class it reads: one line on an installed row, a block on its consent page, each with Link
// to the first provider named that has a form, which the sheet then draws. A plugin shipped with Taji is listed with its
// switch where the Plugins dialog draws it a card (`featured`). One that runs from boot: Turn on answers 409 `consent`,
// whose lines the same consent page draws, posting `plugins/enable {id, digest}`; once consented, on or off, Turn off
// posts `plugins/disable`, which forgets the consent. Any other's switch posts `plugins/disable` or `plugins/enable`; a
// compiled-in one's is read by the next launch, its row saying so ("Off after relaunch") until then.
// `form=plugins&target=<id>`, which Plugins' Set budget opens, is a plugin's own data budget, posted to `plugins/budget`
// by hand: the sheet's token in Taji's window is the one the kernel takes it from.
import { Dialog } from "@base-ui/react/dialog";
import { useLayoutEffect, useRef, useState } from "react";
import { invalidate, Refused, useNode, verb, type LinkNode } from "@taji/plugin";
import { onPhone } from "@taji/plugin/host";
import { Button } from "@taji/kit/liquikit/button";
import { money } from "@taji/kit/book/rows";
import { Close } from "@taji/kit/ui/IconAct";
import LiveMark from "@taji/kit/ui/LiveMark";
import { classTitle, merged, pluginLine, turnedOff, type Feature, type Need } from "@taji/kit/connections/readiness";
import { refusal, type FormsNode } from "../link/forms";
import { featured, helpersOf, relaunchOf, stateOf, switchedOn, type Sidecar } from "../shell/plugins";
import Live from "./Live";
import Link, { BudgetForm, Pane, done, stood } from "./Link";
import "./install.css";

/** One row of `GET /read/plugins/index`. */
export type Offer = {
  id: string;
  name: string;
  version: string;
  publisher: string;
  /** Its manifest's `about`; `null` without one. */
  description?: string | null;
  /** Its manifest's `[[ui.panes]]` labels. */
  panes: string[];
  lines: string[];
  added: string[];
  digest: string;
  refused: { error: string; reason: string } | null;
  installed: { version: string; publisher: string; enabled: boolean } | null;
  /** Its layers and panes, each with what it needs on the classes it reads, as an installed row's. */
  layers?: Feature[];
  ui?: { panes: Feature[] } | null;
};
/** What you consent to before a plugin shipped with Taji runs from boot, as its row and a 409 `consent` carry it. */
type Asked = { lines: string[]; digest: string };
/** One row of `GET /read/plugins`, as far as the sheet reads it: its layers' and panes' readiness too. */
export type PluginRow = {
  id: string;
  name?: string;
  version: string;
  source: "installed" | "dev" | "build" | "written";
  /** Declares `[orders]`: it may propose strategies and opt in to trade live. */
  orders?: boolean;
  /** Opted in to trade live; `null` while the vault is locked. */
  live?: boolean | null;
  publisher?: string;
  enabled: boolean;
  reason: string | null;
  layers?: Feature[];
  ui?: { panes: Feature[] } | null;
  /** A written plugin's versions: it is named by the one seated, else its newest. */
  written?: { head: number | null; seated: number | null } | null;
  /** On a plugin shipped with Taji that runs from boot: what it waits for your consent to, or the consent you gave. */
  consent?: Asked | null;
  /** The panes its window half draws where that half is compiled into the window: Taji's own row's. */
  panes?: unknown[];
  /** The sandbox its process runs in, and its verbs: a process plugin's. */
  sandbox?: string | null;
  verbs?: unknown[];
  /** A compiled-in plugin's switch the next launch reads, where it moved since this one. */
  relaunch?: boolean | null;
  sidecars?: Sidecar[];
  /** Its own data budget and what every pull naming it cost, decimal strings. */
  data_budget?: string;
  spent_usd?: string;
};
/** A verb's answer, as `verb` gives it. */
export type Answer = { status: number; body: unknown };

/** Each refusal the sheet draws, by the kernel's word: what it means here, over the kernel's own sentence. */
export const SAID: Record<string, string> = {
  no_registry: "No registry is set",
  signature: "The registry's signature does not verify",
  registry: "The registry's index is malformed",
  not_found: "The registry no longer offers this version",
  consent: "Its permissions changed",
  claim: "It claims what Taji or another plugin holds",
  manifest: "Taji cannot run its manifest",
  unsupported: "This Taji cannot install it yet",
  artifact: "Its package is not what the registry signed",
  start: "It did not start",
  not_installed: "It is not installed",
  installed: "This version is installed",
};

const wordOf = (body: unknown) => (body as { error?: unknown } | null)?.error;

/** A refusal: its title by word, then the kernel's sentence. */
export function Said({ answer }: { answer: Answer }) {
  const word = wordOf(answer.body);
  const title = typeof word === "string" ? SAID[word] : undefined;
  return (
    <div className="in-said" role="alert" data-eid="plugins.said" data-error={typeof word === "string" ? word : undefined}>
      {title && <div className="in-said-title">{title}</div>}
      <div className="t-body">{refusal(answer.status, answer.body)}</div>
    </div>
  );
}

/** A refused read as a verb's answer, so it draws as one. */
const answerOf = (error: Error): Answer =>
  error instanceof Refused ? { status: error.status, body: error.body } : { status: 0, body: { reason: error.message } };

type View =
  | { kind: "list" }
  | { kind: "offer"; id: string; version: string }
  | { kind: "shipped"; offer: Offer }
  | { kind: "uninstall"; id: string }
  | { kind: "budget"; id: string }
  | { kind: "link"; form: string }
  | { kind: "live"; id: string };

/** The link form that readies `need`: the first provider it names that is not linked and off and has one; null for none. */
function useLinkFor(): { formOf: (need: Need) => string | null } {
  const off = turnedOff(useNode<LinkNode>("link").data);
  const forms = useNode<FormsNode>("link/forms").data?.forms;
  const formOf = (need: Need) => {
    const provider = need.providers.find((one) => !off.has(one) && forms?.some((form) => form.plugin === one));
    return forms?.find((form) => form.plugin === provider)?.form ?? null;
  };
  return { formOf };
}

/** Link, opening `form` in the sheet. */
function LinkAct({ form, eid, onLink }: { form: string | null; eid: string; onLink: (form: string) => void }) {
  if (form === null) return null;
  return (
    <Button size="small" type="button" data-eid={eid} onClick={() => onLink(form)}>
      Link
    </Button>
  );
}

/** The offer `form=install&target=<id>` opens: the registry's last for the id. */
const offerFor = (offers: Offer[], id: string): Offer | undefined => offers.filter((one) => one.id === id).at(-1);

/** A plugin shipped with Taji as an offer the consent page draws: the lines and digest a 409 `consent` answered. */
const shippedOffer = (row: PluginRow, asked: Asked): Offer => ({
  id: row.id,
  name: row.name ?? row.id,
  version: row.version,
  publisher: "Taji",
  panes: [],
  lines: asked.lines,
  added: [],
  digest: asked.digest,
  refused: null,
  installed: null,
});

export default function Plugins({ asked }: { asked: { form: string; target: string | null } }) {
  const rows = useNode<PluginRow[]>("plugins");
  const index = useNode<Offer[]>("plugins/index");
  const [view, setView] = useState<View>(
    asked.target === null ? { kind: "list" } : asked.form === "install" ? { kind: "offer", id: asked.target, version: "" } : { kind: "budget", id: asked.target },
  );
  const offers = index.data ?? [];
  const list = () => setView({ kind: "list" });
  const onLink = (form: string) => setView({ kind: "link", form });
  if (view.kind === "link") return <Link asked={{ form: view.form, again: false }} />;
  if (view.kind === "live") return <Live target={view.id} />;
  let page;
  if (view.kind === "offer") {
    const offer = view.version ? offers.find((one) => one.id === view.id && one.version === view.version) : offerFor(offers, view.id);
    page = offer ? (
      <Consent key={`${offer.id} ${offer.version}`} offered={offer} onBack={list} onLink={onLink} />
    ) : index.error ? (
      <Note title="Plugins" said={answerOf(index.error)} onBack={list} />
    ) : index.data ? (
      <Note title="Plugins" said={{ status: 404, body: { error: "not_found", reason: `the registry offers no ${view.id}` } }} onBack={list} />
    ) : null;
  } else if (view.kind === "shipped") {
    page = <Consent offered={view.offer} shipped onBack={list} onLink={onLink} />;
  } else if (view.kind === "budget") {
    page = <Budget id={view.id} row={rows.data?.find((one) => one.id === view.id)} />;
  } else if (view.kind === "uninstall") {
    const row = rows.data?.find((one) => one.id === view.id);
    page = <Uninstall id={view.id} name={offerFor(offers, view.id)?.name ?? view.id} version={row?.version ?? ""} onBack={list} />;
  } else {
    page = (
      <List
        rows={(rows.data ?? []).filter((one) => one.source === "installed" || one.source === "written" || featured(one))}
        offers={offers}
        refused={index.error && !index.data ? answerOf(index.error) : null}
        onOffer={(offer) => setView({ kind: "offer", id: offer.id, version: offer.version })}
        onShipped={(offer) => setView({ kind: "shipped", offer })}
        onUninstall={(id) => setView({ kind: "uninstall", id })}
        onLink={onLink}
        onLive={(id) => setView({ kind: "live", id })}
      />
    );
  }
  return (
    <Dialog.Root open onOpenChange={(now) => !now && done()} disablePointerDismissal={onPhone()}>
      <Dialog.Portal>{page}</Dialog.Portal>
    </Dialog.Root>
  );
}

/** One sentence and a way back, where the page has nothing else to draw. */
function Note({ title, said, onBack }: { title: string; said: Answer; onBack: () => void }) {
  return (
    <Pane initialFocus data-eid="link.sheet" data-form="plugins" data-state="refused">
      <div className="ls-pad">
        <div className="ls-head">
          <Dialog.Title className="t-title">{title}</Dialog.Title>
          <Close eid="link.sheet.close" />
        </div>
        <Said answer={said} />
        <div className="ls-foot">
          <Button size="small" type="button" data-eid="plugins.back" onClick={onBack}>
            All plugins
          </Button>
        </div>
      </div>
    </Pane>
  );
}

/**
 * The installed plugins, those the agent wrote, those shipped with Taji with a switch, then what the registry offers
 * besides; `refused` is the index's read refused.
 */
export function List({
  rows,
  offers,
  refused,
  onOffer,
  onShipped,
  onUninstall,
  onLink,
  onLive,
}: {
  rows: PluginRow[];
  offers: Offer[];
  refused: Answer | null;
  onOffer: (offer: Offer) => void;
  onShipped: (offer: Offer) => void;
  onUninstall: (id: string) => void;
  onLink: (form: string) => void;
  onLive: (id: string) => void;
}) {
  // The index lists offers in the order they were published, so an id's last offer is its newest; unless the row holds
  // that version from that publisher, it is the row's update.
  const updateOf = (id: string) => {
    const newest = offerFor(offers, id);
    return newest && (newest.installed?.version !== newest.version || newest.installed.publisher !== newest.publisher) ? newest : undefined;
  };
  const available = offers.filter((offer) => offer.installed === null);
  const installed = rows.filter((row) => row.source === "installed");
  const yours = rows.filter((row) => row.source === "written");
  const shipped = rows.filter((row) => row.source === "build");
  const acts = { onOffer, onShipped, onUninstall, onLink, onLive };
  return (
    <Pane initialFocus data-eid="link.sheet" data-form="plugins" data-state="idle">
      <div className="ls-pad">
        <div className="ls-head">
          <Dialog.Title className="t-title">Plugins</Dialog.Title>
          <Close eid="link.sheet.close" />
        </div>
        <p className="t-body ls-lede">Before you install a plugin, Taji lists everything it may reach. It runs at once, with no relaunch.</p>
        <div className="ls-label in-sec">Installed</div>
        {installed.length === 0 ? (
          <p className="t-body in-none" data-eid="plugins.none">
            None yet.
          </p>
        ) : (
          <ul className="in-rows">
            {installed.map((row) => (
              <Installed
                key={row.id}
                row={row}
                name={offerFor(offers, row.id)?.name ?? row.id}
                update={updateOf(row.id)}
                {...acts}
              />
            ))}
          </ul>
        )}
        {yours.length > 0 && (
          <>
            <div className="ls-label in-sec">Yours</div>
            <ul className="in-rows">
              {yours.map((row) => (
                <Installed key={row.id} row={row} name={row.id} update={undefined} {...acts} />
              ))}
            </ul>
          </>
        )}
        {shipped.length > 0 && (
          <>
            <div className="ls-label in-sec">Shipped with Taji</div>
            <ul className="in-rows">
              {shipped.map((row) => (
                <Installed key={row.id} row={row} name={row.name ?? row.id} update={undefined} {...acts} />
              ))}
            </ul>
          </>
        )}
        <div className="ls-label in-sec">From the registry</div>
        {refused ? (
          <Said answer={refused} />
        ) : available.length === 0 ? (
          <p className="t-body in-none">{offers.length === 0 ? "The registry offers none." : "Everything it offers is installed."}</p>
        ) : (
          <ul className="in-rows">
            {available.map((offer) => {
              const unsupported = offer.refused?.error === "unsupported";
              return (
                <li key={`${offer.id} ${offer.version}`} className="in-row" data-eid={`plugins.offer.${offer.id}`}>
                  <div className="in-who">
                    <div className="in-name">{offer.name}</div>
                    <div className="in-cap">
                      {offer.version} · {offer.publisher}
                      {offer.refused && ` · ${SAID[offer.refused.error] ?? offer.refused.error}`}
                    </div>
                  </div>
                  <Button
                    size="small"
                    type="button"
                    disabled={unsupported}
                    data-tip={unsupported ? refusal(409, offer.refused) : undefined}
                    data-eid={`plugins.offer.${offer.id}.open`}
                    onClick={() => onOffer(offer)}
                  >
                    Install…
                  </Button>
                </li>
              );
            })}
          </ul>
        )}
      </div>
    </Pane>
  );
}

/**
 * An installed row: its state, its helpers, its update, and its acts; a written one's, its `<id>@N` and its switch alone,
 * since `plugins/uninstall` refuses it, as a shipped one's, whose Turn on opens the consent a 409 `consent` answers where
 * it runs from boot, and whose row says what the next launch makes of a compiled-in one's switch.
 */
function Installed({
  row,
  name,
  update,
  onOffer,
  onShipped,
  onUninstall,
  onLink,
  onLive,
}: {
  row: PluginRow;
  name: string;
  update: Offer | undefined;
  onOffer: (offer: Offer) => void;
  onShipped: (offer: Offer) => void;
  onUninstall: (id: string) => void;
  onLink: (form: string) => void;
  onLive: (id: string) => void;
}) {
  const { formOf } = useLinkFor();
  // A plugin off reads nothing, so it says nothing of what it needs.
  const classes = row.enabled ? merged([...(row.layers ?? []), ...(row.ui?.panes ?? [])]) : null;
  const need = classes?.find((one) => one.short.length > 0)?.short[0];
  const [answer, setAnswer] = useState<Answer | null>(null);
  const [posting, setPosting] = useState(false);
  const written = row.written ?? null;
  const shipped = row.source === "build";
  const turn = async (to: "enable" | "disable") => {
    setPosting(true);
    const got = await verb(`plugins/${to}`, { id: row.id });
    setPosting(false);
    if (shipped && got.status === 409 && wordOf(got.body) === "consent") return onShipped(shippedOffer(row, got.body as Asked));
    setAnswer(got.status === 200 ? null : got);
    if (got.status === 200) await invalidate("plugins");
  };
  const on = shipped ? switchedOn(row) : row.enabled;
  const relaunch = shipped ? relaunchOf(row) : null;
  const state = stateOf(row);
  const helpers = helpersOf(row.sidecars);
  return (
    <li className="in-row in-held" data-eid={`plugins.row.${row.id}`} data-enabled={String(row.enabled)}>
      <div className="in-who">
        <div className="in-name">
          {name}
          {row.live === true && <LiveMark eid={`plugins.row.${row.id}.live`} />}
        </div>
        <div className="in-cap">
          {written ? `${row.id}@${written.seated ?? written.head ?? ""} · ${state}` : shipped ? `${row.version} · ${state}` : `${row.version} · ${row.publisher} · ${state}`}
        </div>
        {relaunch && (
          <div className="in-cap" data-eid={`plugins.row.${row.id}.relaunch`}>
            {relaunch}
          </div>
        )}
        {helpers && (
          <div className="in-cap" data-eid={`plugins.row.${row.id}.helpers`}>
            {helpers}
          </div>
        )}
        {classes && (
          <div className="in-ready" data-eid={`plugins.row.${row.id}.ready`} data-ready={need ? "link" : "ready"}>
            {pluginLine(classes)}
          </div>
        )}
      </div>
      <div className="in-acts">
        {need && <LinkAct form={formOf(need)} eid={`plugins.row.${row.id}.link`} onLink={onLink} />}
        {row.orders === true && (
          <Button size="small" type="button" data-eid={`plugins.row.${row.id}.live-form`} onClick={() => onLive(row.id)}>
            Live trading
          </Button>
        )}
        {update && (
          <Button size="small" type="button" data-eid={`plugins.row.${row.id}.update`} onClick={() => onOffer(update)}>
            Update to {update.version}…
          </Button>
        )}
        <Button size="small" type="button" data-eid={`plugins.row.${row.id}.turn`} disabled={posting} onClick={() => void turn(on ? "disable" : "enable")}>
          {on ? "Turn off" : "Turn on"}
        </Button>
        {!written && !shipped && (
          <Button size="small" type="button" className="confirm-go" data-eid={`plugins.row.${row.id}.uninstall`} onClick={() => onUninstall(row.id)}>
            Uninstall…
          </Button>
        )}
      </div>
      {answer && <Said answer={answer} />}
    </li>
  );
}

/** The heading sentence of a line, and the text after its first newline: a skill's or a script's, drawn in a box. */
const split = (line: string): [string, string | null] => {
  const at = line.indexOf("\n");
  return at < 0 ? [line, null] : [line.slice(0, at), line.slice(at + 1)];
};

/** A text a line holds, scrolled on its own; `onRead` once it has been seen to its end. */
function Text({ text, onRead }: { text: string; onRead: () => void }) {
  const box = useRef<HTMLPreElement | null>(null);
  const seen = () => {
    const el = box.current;
    if (el && el.scrollTop + el.clientHeight >= el.scrollHeight - 2) onRead();
  };
  // A text that fits is read as drawn.
  useLayoutEffect(seen, []);
  return (
    <pre ref={box} className="in-text" tabIndex={0} onScroll={seen} data-eid="plugins.text">
      {text}
    </pre>
  );
}

/** Lines in order, each text boxed; `at` is a line's place in the offer, by which `onRead` names its box. */
function Lines({ lines, onRead }: { lines: { line: string; at: number }[]; onRead: (at: number) => void }) {
  return (
    <ul className="in-lines">
      {lines.map(({ line, at }) => {
        const [head, text] = split(line);
        return (
          <li key={at} data-eid="plugins.line">
            {head}
            {text !== null && <Text text={text} onRead={() => onRead(at)} />}
          </li>
        );
      })}
    </ul>
  );
}

/**
 * An offer's consent page: name, version and publisher, then the kernel's lines, an update's `added` first. `answered` is
 * the last post's answer (a render test's first draw): a 409 `consent` redraws its lines and the boxes are read again.
 * `shipped`: a plugin shipped with Taji that runs from boot, turned on by `plugins/enable` with the digest of its lines.
 */
export function Consent({
  offered,
  shipped = false,
  onBack,
  onLink,
  answered = null,
}: {
  offered: Offer;
  shipped?: boolean;
  onBack: () => void;
  onLink: (form: string) => void;
  answered?: Answer | null;
}) {
  const { formOf } = useLinkFor();
  const needs = merged([...(offered.layers ?? []), ...(offered.ui?.panes ?? [])]);
  const [answer, setAnswer] = useState<Answer | null>(answered);
  // The offer installed stays drawn: once installed, the index's offer of it is refused `installed`.
  const [kept, setKept] = useState<Offer | null>(null);
  const offer = kept ?? offered;
  const [posting, setPosting] = useState(false);
  const redrawn = wordOf(answer?.body) === "consent" ? (answer!.body as { lines: string[]; digest: string }) : null;
  const lines = redrawn?.lines ?? offer.lines;
  const digest = redrawn?.digest ?? offer.digest;
  const boxed = lines.flatMap((line, at) => (line.includes("\n") ? [at] : []));
  const [read, setRead] = useState<{ digest: string; at: number[] }>({ digest, at: [] });
  const seen = read.digest === digest ? read.at : [];
  const unread = boxed.filter((at) => !seen.includes(at));
  const installedNow = answer?.status === 200;
  const armed = offer.refused === null && unread.length === 0 && !posting && !installedNow;
  const install = async () => {
    if (!armed) return;
    setPosting(true);
    const got = shipped ? await verb("plugins/enable", { id: offer.id, digest }) : await verb("plugins/install", { id: offer.id, version: offer.version, consent: digest });
    setPosting(false);
    if (got.status === 200) setKept(offer);
    setAnswer(got);
    if (got.status === 200) await invalidate("plugins");
  };
  const onRead = (at: number) => setRead((was) => (was.digest === digest && was.at.includes(at) ? was : { digest, at: [...(was.digest === digest ? was.at : []), at] }));
  // An update's (or another publisher's) new lines come first; the lines a redraw answers are drawn as they come.
  const news = redrawn === null && offer.installed !== null ? offer.added : [];
  const placed = lines.map((line, at) => ({ line, at }));
  const added = placed.filter(({ line }) => news.includes(line));
  const held = placed.filter(({ line }) => !news.includes(line));
  const state = installedNow ? "done" : posting ? "posting" : answer ? "refused" : "idle";
  return (
    <Pane initialFocus data-eid="link.sheet" data-form={shipped ? "enable" : "install"} data-state={state} data-armed={String(armed)}>
      <div className="ls-pad">
        <div className="ls-head">
          <div>
            <div className="ls-label">{shipped ? "Turn on a plugin shipped with Taji" : offer.installed ? "Update a plugin" : "Install a plugin"}</div>
            <Dialog.Title className="t-title">{offer.name}</Dialog.Title>
          </div>
          <Close eid="link.sheet.close" />
        </div>
        <p className="t-body ls-lede" data-eid="plugins.who">
          {shipped ? `${offer.version} · shipped with Taji` : `${offer.version} · published by ${offer.publisher}`}
        </p>
        {offer.refused && <Said answer={{ status: 409, body: offer.refused }} />}
        {answer && !installedNow && <Said answer={answer} />}
        {needs && needs.length > 0 && (
          <>
            <div className="ls-label in-sec">What it needs</div>
            <ul className="in-needs" data-eid="plugins.needs">
              {needs.map((one) => (
                <li key={one.class} data-eid={`plugins.needs.${one.class}`} data-ready={one.short.length > 0 ? "link" : "ready"}>
                  <span className="in-needs-text">
                    <span className="in-needs-cls">{classTitle(one.class)}</span>
                    <span className="in-needs-what">{one.sentence}</span>
                  </span>
                  {one.short[0] && <LinkAct form={formOf(one.short[0])} eid={`plugins.needs.${one.class}.link`} onLink={onLink} />}
                </li>
              ))}
            </ul>
          </>
        )}
        {added.length > 0 && (
          <>
            <div className="ls-label in-sec">New in this offer</div>
            <Lines lines={added} onRead={onRead} />
          </>
        )}
        {held.length > 0 && (
          <>
            {added.length > 0 && <div className="ls-label in-sec">Already agreed to</div>}
            <Lines lines={held} onRead={onRead} />
          </>
        )}
        <div className="ls-foot">
          {installedNow ? (
            <span className="t-body" data-eid="plugins.installed">
              {offer.name} {offer.version} is {shipped ? "on" : "installed and on"}.
            </span>
          ) : (
            unread.length > 0 &&
            offer.refused === null && (
              <span className="t-body" data-eid="plugins.unread">
                Scroll each text to its end to {shipped ? "turn it on" : "install"}.
              </span>
            )
          )}
          <Button size="small" type="button" data-eid="plugins.back" onClick={onBack}>
            All plugins
          </Button>
          {installedNow ? (
            <Dialog.Close render={<Button variant="prominent" size="small" className="ls-go" />} data-eid="plugins.done">
              Done
            </Dialog.Close>
          ) : (
            <Button variant="prominent" size="small" type="button" className="ls-go" disabled={!armed} data-eid="plugins.install" onClick={() => void install()}>
              {posting && <i className="spin" aria-hidden="true" />}
              {shipped ? "Turn on" : offer.installed ? "Update" : "Install"}
            </Button>
          )}
        </div>
      </div>
    </Pane>
  );
}

/**
 * A plugin's own data budget: what its buys may spend while its commands run, beside the device's budget, which holds
 * them too. `$0` until set; yours alone to raise. It names the plugin by its id, its chosen name only beside it, as
 * its consent does: a plugin may name itself like Taji.
 */
function Budget({ id, row }: { id: string; row: PluginRow | undefined }) {
  return (
    <BudgetForm
      form="plugin-budget"
      title={row ? `Data budget of ${row.name} (${id})` : `Data budget of ${id}`}
      lede={
        <>
          What {id} may spend on data while its commands run: now {money(row?.data_budget)}, {money(row?.spent_usd)} spent.
        </>
      }
      foot={`Your device's data budget holds it too. Neither ${id} nor your agent can raise it.`}
      initial={row?.data_budget ?? ""}
      post={(usd) => verb("plugins/budget", { id, data_budget: usd })}
      onSet={() => invalidate("plugins")}
      go={["Set", "Setting…"]}
      eids={{ lede: "plugins.budget.now", field: "plugins.budget", go: "plugins.budget.set" }}
      done={
        <Dialog.Close render={<Button variant="prominent" className="ls-go" />} data-eid="plugins.budget.done">
          Done
        </Dialog.Close>
      }
    />
  );
}

/** Uninstall's ask: what goes with it. */
function Uninstall({ id, name, version, onBack }: { id: string; name: string; version: string; onBack: () => void }) {
  const [answer, setAnswer] = useState<Answer | null>(null);
  const [posting, setPosting] = useState(false);
  const keep = useRef<HTMLButtonElement | null>(null);
  const go = async () => {
    if (!stood()) return;
    setPosting(true);
    const got = await verb("plugins/uninstall", { id });
    setPosting(false);
    if (got.status !== 200) return setAnswer(got);
    await invalidate("plugins");
    onBack();
  };
  return (
    <Pane initialFocus={keep} data-eid="link.sheet" data-form="uninstall" data-state={answer ? "refused" : posting ? "posting" : "idle"}>
      <div className="ls-pad">
        <div className="ls-head">
          <Dialog.Title className="t-title">Uninstall {name}?</Dialog.Title>
          <Close eid="link.sheet.close" />
        </div>
        <p className="t-body ls-lede">
          Taji stops {name} {version} and removes it, the files it kept and its part of your agent's skill. Installing it again
          asks you again.
        </p>
        {answer && <Said answer={answer} />}
        <div className="ls-foot">
          <Button size="small" type="button" ref={keep} data-eid="plugins.keep" onClick={onBack}>
            Keep
          </Button>
          <Button size="small" type="button" className="confirm-go" data-eid="plugins.uninstall" disabled={posting} onClick={() => void go()}>
            Uninstall
          </Button>
        </div>
      </div>
    </Pane>
  );
}
