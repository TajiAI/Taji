// The sheet's plugins: `form=plugins`, the installed rows then the registry's offers, and `form=install&target=<id>`, an
// offer's consent page. Every line consent shows is the kernel's (`install::lines`), drawn verbatim; Install posts the
// digest of the lines drawn, so what was read is what the kernel installs. A line holding a text (a skill, a script)
// draws it in a box of its own, and Install arms once every box is scrolled to its end. A plugin's readiness (`readiness`)
// says what it needs on each class it reads: one line on an installed row, a block on its consent page, each with Link
// to the first provider named that has a form, which the sheet then draws.
import { Dialog } from "@base-ui/react/dialog";
import { useLayoutEffect, useRef, useState } from "react";
import { invalidate, Refused, useNode, verb, type LinkNode } from "@taji/plugin";
import { onPhone } from "@taji/plugin/host";
import { Button } from "@taji/kit/liquikit/button";
import { Close } from "@taji/kit/ui/IconAct";
import { classLine, classTitle, merged, pluginLine, turnedOff, type Feature, type Need } from "@taji/kit/connections/readiness";
import { refusal, type FormsNode } from "../link/forms";
import Link, { Pane, done, stood } from "./Link";
import "./install.css";

/** One row of `GET /read/plugins/index`. */
export type Offer = {
  id: string;
  name: string;
  version: string;
  publisher: string;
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
/** One row of `GET /read/plugins`, as far as the sheet reads it: its layers' and panes' readiness too. */
export type PluginRow = {
  id: string;
  version: string;
  source: "installed" | "dev" | "build";
  publisher?: string;
  enabled: boolean;
  reason: string | null;
  layers?: Feature[];
  ui?: { panes: Feature[] } | null;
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

type Asked = { form: string; target: string | null };
type View = { kind: "list" } | { kind: "offer"; id: string; version: string } | { kind: "uninstall"; id: string } | { kind: "link"; form: string };

/** The link form that readies `need`: the first provider it names that is not linked and off and has one; null for none. */
function useLinkFor(): { off: ReadonlySet<string>; formOf: (need: Need) => string | null } {
  const off = turnedOff(useNode<LinkNode>("link").data);
  const forms = useNode<FormsNode>("link/forms").data?.forms;
  const formOf = (need: Need) => {
    const provider = need.providers.find((one) => !off.has(one) && forms?.some((form) => form.plugin === one));
    return forms?.find((form) => form.plugin === provider)?.form ?? null;
  };
  return { off, formOf };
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

export default function Plugins({ asked }: { asked: Asked }) {
  const rows = useNode<PluginRow[]>("plugins");
  const index = useNode<Offer[]>("plugins/index");
  const [view, setView] = useState<View>(asked.form === "install" && asked.target ? { kind: "offer", id: asked.target, version: "" } : { kind: "list" });
  const offers = index.data ?? [];
  const list = () => setView({ kind: "list" });
  const onLink = (form: string) => setView({ kind: "link", form });
  if (view.kind === "link") return <Link asked={{ form: view.form, again: false }} />;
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
  } else if (view.kind === "uninstall") {
    const row = rows.data?.find((one) => one.id === view.id);
    page = <Uninstall id={view.id} name={offerFor(offers, view.id)?.name ?? view.id} version={row?.version ?? ""} onBack={list} />;
  } else {
    page = (
      <List
        rows={(rows.data ?? []).filter((one) => one.source === "installed")}
        offers={offers}
        refused={index.error && !index.data ? answerOf(index.error) : null}
        onOffer={(offer) => setView({ kind: "offer", id: offer.id, version: offer.version })}
        onUninstall={(id) => setView({ kind: "uninstall", id })}
        onLink={onLink}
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

/** The installed plugins, then what the registry offers besides; `refused` is the index's read refused. */
export function List({
  rows,
  offers,
  refused,
  onOffer,
  onUninstall,
  onLink,
}: {
  rows: PluginRow[];
  offers: Offer[];
  refused: Answer | null;
  onOffer: (offer: Offer) => void;
  onUninstall: (id: string) => void;
  onLink: (form: string) => void;
}) {
  // The index lists offers in the order they were published, so an id's last offer is its newest; unless the row holds
  // that version from that publisher, it is the row's update.
  const updateOf = (id: string) => {
    const newest = offerFor(offers, id);
    return newest && (newest.installed?.version !== newest.version || newest.installed.publisher !== newest.publisher) ? newest : undefined;
  };
  const available = offers.filter((offer) => offer.installed === null);
  return (
    <Pane initialFocus data-eid="link.sheet" data-form="plugins" data-state="idle">
      <div className="ls-pad">
        <div className="ls-head">
          <Dialog.Title className="t-title">Plugins</Dialog.Title>
          <Close eid="link.sheet.close" />
        </div>
        <p className="t-body ls-lede">Before you install a plugin, Taji lists everything it may reach. It runs at once, with no relaunch.</p>
        <div className="ls-label in-sec">Installed</div>
        {rows.length === 0 ? (
          <p className="t-body in-none" data-eid="plugins.none">
            None yet.
          </p>
        ) : (
          <ul className="in-rows">
            {rows.map((row) => (
              <Installed
                key={row.id}
                row={row}
                name={offerFor(offers, row.id)?.name ?? row.id}
                update={updateOf(row.id)}
                onOffer={onOffer}
                onUninstall={onUninstall}
                onLink={onLink}
              />
            ))}
          </ul>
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

/** An installed row: its state, its update, and its acts. */
function Installed({
  row,
  name,
  update,
  onOffer,
  onUninstall,
  onLink,
}: {
  row: PluginRow;
  name: string;
  update: Offer | undefined;
  onOffer: (offer: Offer) => void;
  onUninstall: (id: string) => void;
  onLink: (form: string) => void;
}) {
  const { off, formOf } = useLinkFor();
  // A plugin off reads nothing, so it says nothing of what it needs.
  const classes = row.enabled ? merged([...(row.layers ?? []), ...(row.ui?.panes ?? [])]) : null;
  const need = classes?.find((one) => one.short.length > 0)?.short[0]!.need;
  const [answer, setAnswer] = useState<Answer | null>(null);
  const [posting, setPosting] = useState(false);
  const turn = async (to: "enable" | "disable") => {
    setPosting(true);
    const got = await verb(`plugins/${to}`, { id: row.id });
    setPosting(false);
    setAnswer(got.status === 200 ? null : got);
    if (got.status === 200) await invalidate("plugins");
  };
  const state = row.enabled ? "On" : row.reason === "disabled" ? "Off" : `Off: ${row.reason}`;
  return (
    <li className="in-row in-held" data-eid={`plugins.row.${row.id}`} data-enabled={String(row.enabled)}>
      <div className="in-who">
        <div className="in-name">{name}</div>
        <div className="in-cap">
          {row.version} · {row.publisher} · {state}
        </div>
        {classes && (
          <div className="in-ready" data-eid={`plugins.row.${row.id}.ready`} data-ready={need ? "link" : "ready"}>
            {pluginLine(classes, off)}
          </div>
        )}
      </div>
      <div className="in-acts">
        {need && <LinkAct form={formOf(need)} eid={`plugins.row.${row.id}.link`} onLink={onLink} />}
        {update && (
          <Button size="small" type="button" data-eid={`plugins.row.${row.id}.update`} onClick={() => onOffer(update)}>
            Update to {update.version}…
          </Button>
        )}
        <Button size="small" type="button" data-eid={`plugins.row.${row.id}.turn`} disabled={posting} onClick={() => void turn(row.enabled ? "disable" : "enable")}>
          {row.enabled ? "Turn off" : "Turn on"}
        </Button>
        <Button size="small" type="button" className="confirm-go" data-eid={`plugins.row.${row.id}.uninstall`} onClick={() => onUninstall(row.id)}>
          Uninstall…
        </Button>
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
 */
export function Consent({ offered, onBack, onLink, answered = null }: { offered: Offer; onBack: () => void; onLink: (form: string) => void; answered?: Answer | null }) {
  const { off, formOf } = useLinkFor();
  const needs = merged([...(offered.layers ?? []), ...(offered.ui?.panes ?? [])]);
  const [answer, setAnswer] = useState<Answer | null>(answered);
  // The offer installed stays drawn: once installed, the index offers it again as an update of itself.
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
    const got = await verb("plugins/install", { id: offer.id, version: offer.version, consent: digest });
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
    <Pane initialFocus data-eid="link.sheet" data-form="install" data-state={state} data-armed={String(armed)}>
      <div className="ls-pad">
        <div className="ls-head">
          <div>
            <div className="ls-label">{offer.installed ? "Update a plugin" : "Install a plugin"}</div>
            <Dialog.Title className="t-title">{offer.name}</Dialog.Title>
          </div>
          <Close eid="link.sheet.close" />
        </div>
        <p className="t-body ls-lede" data-eid="plugins.who">
          {offer.version} · published by {offer.publisher}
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
                    <span className="in-needs-what">{classLine(one, off, false)}</span>
                  </span>
                  {one.short[0] && <LinkAct form={formOf(one.short[0].need)} eid={`plugins.needs.${one.class}.link`} onLink={onLink} />}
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
              {offer.name} {offer.version} is installed and on.
            </span>
          ) : (
            unread.length > 0 &&
            offer.refused === null && (
              <span className="t-body" data-eid="plugins.unread">
                Scroll each text to its end to install.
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
              {offer.installed ? "Update" : "Install"}
            </Button>
          )}
        </div>
      </div>
    </Pane>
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
