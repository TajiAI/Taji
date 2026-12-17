// The link sheet's forms, in a realm of their own (`main.tsx`): the vault, forgetting it, and every provider's key. Secrets live in
// this component's state until they are posted and are cleared on the post; nothing here logs them or writes them to
// the DOM beyond the input that holds them.
import { Dialog } from "@base-ui/react/dialog";
import { ArrowLeftRight, ArrowUpRight, Check, CircleAlert, EyeOff, ShieldCheck } from "lucide-react";
import { useEffect, useId, useRef, useState, type FormEvent, type ReactNode, type RefObject } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { type LinkNode, invalidate, useNode, verb } from "@taji/plugin";
import { onPhone } from "@taji/plugin/host";
import { Button } from "@taji/kit/liquikit/button";
import { Input } from "@taji/kit/liquikit/field";
import Segmented from "@taji/kit/ui/Segmented";
import { Close } from "@taji/kit/ui/IconAct";
import Said, { useSaid } from "@taji/kit/ui/Said";
import {
  deviceOnly,
  deviceRefused,
  isFree,
  linkFailed,
  linkPost,
  LOCK_OFF,
  refusal,
  settled,
  steps,
  typedOf,
  vaultCopy,
  vaultOf,
  type FormsNode,
  type LinkForm,
  type Step,
} from "../link/forms";
import type { Form } from "@taji/kit/link/forms";
import { FieldRow, Refusal, type Phase } from "../link/FieldRow";
import Ask, { useAgents, type AgentRow } from "../link/Ask";
import { markOf } from "@taji/kit/book/AccountFace";
import { CLASSES, aboutOf, caps, providers, unlocks, type CoverageNode, type PanelsNode, type PluginKind } from "../connections/model";
import type { ChannelRow } from "../connections/Channels";
import type { RemoteNode } from "../connections/Remote";
import { money } from "@taji/kit/book/rows";
import "../link/sheet.css";
import Wipe from "./Wipe";
import { deviceIcon, deviceName, deviceNote } from "../link/device";
import QrStep from "../link/QrStep";
import { standing, walked, when, yoursOf, type Can, type Flow, type FlowAt, type FlowsNode, type Hand as FlowHand } from "../link/flows";
import HandStrip from "../agent/HandStrip";
import { StepHead, Steps } from "../link/Steps";
import { Saved, VaultRows } from "../link/Vault";
import { enroll, forget, forgotten, generatePassword, prove, rekey, seal, unlock, unlockBy } from "./vault";

/** A non-negative decimal the kernel's `data_budget` takes as a string. */
const DOLLARS = /^\d+(\.\d+)?$/;
const UNDOLLARED = "Type the data budget in dollars";

/** The provider row whose brief this view has shown, so a Paper/Live switch does not show it twice. */
let briefed: string | null = null;

type View = { taji?: { close?: () => Promise<void>; placed?: () => number; front?: () => Promise<void> } };
/** The page that draws these forms itself (a phone's, `link/Sheet.tsx`): its own close, opener focus, and chat hand-off. */
let pageHost: { close(): void; focus: RefObject<HTMLElement | null>; chat?(hand: { agent: string; session: string }): void } | null = null;
export const drawnByPage = (to: typeof pageHost): void => void (pageHost = to);
/** Closes the view (`window/src/sheet-preload.ts`); a tab of its own closes itself, where the browser lets it. */
export const done = () => (pageHost !== null ? pageHost.close() : void ((window as unknown as View).taji?.close?.() ?? window.close()));
/** `done` where a form's own `done` (its link finished) shadows it. */
const leave = done;
/** How long the view stands before Forget or the Wipe's confirm takes a click: the page shows and moves the view at
 * will, and a click it lured onto its own drawing would land on what the view just put there. */
const STAND = 500;
/** Whether the view has stood `STAND` ms since it last moved, showed or hid; a tab of its own always has. */
export const stood = () => ((window as unknown as View).taji?.placed?.() ?? STAND) >= STAND;

type Typed = Record<string, string>;

/** What a form shows before anything is typed: each field with a default that is no secret. */
const shown = (form: LinkForm | null): Typed =>
  Object.fromEntries((form?.fields ?? []).filter((one) => one.default !== null && one.kind !== "secret").map((one) => [one.name, one.default!]));

/** What a post leaves typed: the secrets go; a field that is no secret stays. */
export const kept = (form: LinkForm, typed: Typed): Typed =>
  Object.fromEntries(form.fields.filter((one) => one.kind !== "secret" && typed[one.name] !== undefined).map((one) => [one.name, typed[one.name]!]));

/** What `form` posts off `typed`; over a record already sealed, every field left empty posts none, and the kernel pairs again off the sealed record.
 *  A `carried` field is left out: the kernel fills it into this post. */
export function posted(form: LinkForm, typed: Typed, sealed: boolean, carried: readonly string[] = []): ReturnType<typeof linkPost> {
  if (sealed && form.fields.every((one) => carried.includes(one.name) || !typed[one.name]?.trim())) return { route: form.post!.route, body: form.post!.body };
  const { route, body } = linkPost(form, typed);
  return { route, body: Object.fromEntries(Object.entries(body).filter(([name]) => !carried.includes(name))) };
}

/** Whether `data/coverage` names `plugin`: a plugin it does not (a channel) adds nothing the brief could say. */
const named = (node: CoverageNode, plugin: string) =>
  node.economic?.provider === plugin || node.data.some((one) => one.provider === plugin) || node.execution.some((one) => one.venue === plugin);

/** A pairing code lives ten minutes: the sheet asks the next a minute before. */
const RENEW = 9 * 60_000;
/** Remote Control's steps done in the browser, on Tailscale's site: each brings the window back as it ticks. */
const FRONTS = ["account", "public"];

/** `channels/link`'s and `remote/link`'s 200: the pairing code for an arm whose owner pairs by one, and `hint`, the
 *  address a phone opens it at (the QR's). */
type Linked = { pair?: string; hint?: string };

/** What a plan holds per class, said in this order: what it serves, then what it delays, then what it lacks. */
const CAN_LINES: [Can[string], string][] = [
  ["realtime", "Real-time"],
  ["history", "History"],
  ["delayed", "Delayed"],
  ["refused", "Not on your plan"],
];

/** The last screen: the check and `line` ("<title> is linked."), what the user does now and where it opens, then what the plan serves. */
function LinkedLine({ line, flow, onOpen }: { line: string; flow: Flow | undefined; onOpen: () => void }) {
  const after = flow?.after ?? null;
  const open = flow?.after_open ?? null;
  const can = flow?.can ?? null;
  return (
    <div className="ls-enter">
      <p className="ls-linked" data-eid="link.sheet.done">
        <Check size={16} strokeWidth={1.75} aria-hidden="true" />
        {line}
      </p>
      {after !== null && (
        <p className="t-body ls-done" data-eid="link.sheet.hint">
          {after}
        </p>
      )}
      {open !== null && (
        <div className="ls-alt">
          <Button size="small" type="button" data-eid="link.sheet.after.open" onClick={onOpen}>
            {open.label}
            <ArrowUpRight size={16} strokeWidth={1.75} aria-hidden="true" />
          </Button>
        </div>
      )}
      {can !== null &&
        CAN_LINES.map(([grant, label]) => {
          const names = CLASSES.filter((one) => can[one.id] === grant).map((one) => one.name);
          return (
            names.length > 0 && (
              <p key={grant} className="t-body ls-can" data-eid={`link.sheet.can.${grant}`}>
                {label}: {names.join(", ")}
              </p>
            )
          );
        })}
    </div>
  );
}

/** An arm's done step: its code under the step's sentence, below the QR of its `hint` where it has one, until its row
 *  pairs (`paired`); then the link's line. */
function Answered({ answer, paired, line, flow, onOpen }: { answer: Linked; paired: boolean; line: string; flow: Flow | undefined; onOpen: () => void }) {
  if (answer.pair !== undefined && !paired)
    return (
      <>
        {answer.hint !== undefined && <QrStep qr={answer.hint} />}
        <p className="ls-pair" data-eid="link.sheet.pair">
          {answer.pair}
        </p>
      </>
    );
  return <LinkedLine line={line} flow={flow} onOpen={onOpen} />;
}

/** What the view was asked: `form`, and `again`, the vault form opened to unlock an open vault again, which restarts its clocks. */
export type Asked = { form: string; again: boolean };

export default function Link({ asked }: { asked: Asked }) {
  const link = useNode<LinkNode>("link").data;
  const forms = useNode<FormsNode>("link/forms").data?.forms;
  // A Paper/Live switch is the sheet's own: the page asked for one form.
  const [form, setForm] = useState(asked.form);
  const provider = forms?.find((one) => one.form === form) ?? null;
  // While a minted backup password shows, only "I saved it" closes: Esc does nothing.
  const held = useRef(false);
  return (
    <Dialog.Root open onOpenChange={(now) => !now && !held.current && done()} disablePointerDismissal={onPhone()}>
      <Dialog.Portal>
        {form === "budget" ? (
          <Budget link={link} />
        ) : form === "forget" ? (
          <Forget />
        ) : provider !== null && onPhone() && deviceOnly(provider) !== null ? (
          <Finish provider={provider} />
        ) : form === "vault" || provider !== null ? (
          <Body key={form} provider={provider} forms={forms ?? []} link={link} again={asked.again && form === "vault"} held={held} onForm={setForm} />
        ) : forms === undefined ? null : (
          <Pane initialFocus data-eid="link.sheet" data-form="said" data-state="done">
            <div className="ls-pad">
              <div className="ls-head">
                <Dialog.Title className="t-title">No such form</Dialog.Title>
                <Close eid="link.sheet.close" />
              </div>
              <p className="t-body ls-lede" data-eid="link.sheet.said">
                Taji has no link form named {form}.
              </p>
            </div>
          </Pane>
        )}
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** A form only the device Taji runs on can finish: its sign-in returns to that device's browser, or it pairs a phone. */
function Finish({ provider }: { provider: LinkForm }) {
  const go = useRef<HTMLButtonElement | null>(null);
  const said =
    deviceOnly(provider) === "pair"
      ? "A phone is paired at your device, where Taji shows the code. Open Taji there to pair another."
      : `${provider.title} signs you in through your device's browser. Open Taji there to link it.`;
  return (
    <Pane initialFocus={go} data-eid="link.sheet" data-form={provider.form} data-state="device">
      <div className="ls-pad">
        <div className="ls-head">
          <Dialog.Title className="t-title">Finish on your device</Dialog.Title>
          <Close eid="link.sheet.close" />
        </div>
        <p className="t-body ls-lede" data-eid="link.sheet.said">
          {said}
        </p>
        <div className="ls-foot">
          <Button variant="prominent" type="button" className="ls-go" ref={go} onClick={() => done()}>
            Done
          </Button>
        </div>
      </div>
    </Pane>
  );
}

/** `provider` null is the vault's own form. */
function Body({
  provider,
  forms,
  link,
  again,
  held,
  onForm,
}: {
  provider: LinkForm | null;
  forms: LinkForm[];
  link: LinkNode | undefined;
  again: boolean;
  held: RefObject<boolean>;
  onForm: (form: Form) => void;
}) {
  const form = provider?.form ?? "vault";
  // The forms of one plugin, each on its own stage.
  const tabs = forms.filter((one) => provider !== null && one.plugin === provider.plugin && one.env !== null);
  const vault = vaultOf(link);
  const left: Step[] = again ? ["unlock"] : steps(form, vault);
  const [phase, setPhase] = useState<Phase>("idle");
  const [said, say] = useSaid();
  // What the vault form finished, so a mint does not turn into a rekey once the vault opens.
  const [finished, setFinished] = useState<Exclude<Step, "provider"> | null>(null);
  const [password, setPassword] = useState("");
  // A field's default shows until the user types theirs.
  const [typed, setTyped] = useState<Typed>(() => shown(provider));
  // A metered provider's first link also sets the device's data budget.
  const [budget, setBudget] = useState("");
  // The backup password the seal minted, `by` the device it sealed with, shown once until "I saved it".
  const [minted, setMinted] = useState<{ password: string; by: string | null } | null>(null);
  useEffect(() => void (held.current = minted !== null), [minted, held]);
  // The device could not ask: the next seal goes by the password alone.
  const [bare, setBare] = useState(false);
  // `said` is why the device cannot open the vault now: a note under the password field, not its error.
  const [note, setNote] = useState(false);
  // The unlock by the backup password, asked for or forced by the device.
  const [backup, setBackup] = useState(false);
  const since = useRef(0);
  // A live link's tick that its orders use real money, and the user's own Cancel of it, which is no device's refusal.
  const [ack, setAck] = useState(false);
  const stopped = useRef(false);
  // What the step asks for first takes the focus, never the close box.
  const first = useRef<HTMLElement | null>(null);

  const step: Step = finished ?? left[0]!;
  const asksBudget = provider !== null && (link?.metered ?? []).includes(provider.plugin) && link?.data_budget == null;
  const device = step === "mint" && bare ? null : deviceName(link);
  const DeviceIcon = deviceIcon(link);
  const unbound = device === null ? null : deviceNote(link);
  // The device opens the vault where it can and holds a slot; else the password does.
  const asks = step === "unlock" && device !== null && link?.vault?.device?.enrolled === true;
  const typing = step === "unlock" && (backup || !asks);
  // The brief draws once per provider and only before any progress: a flow with a place or hand-off opens on it.
  const [wantBrief, setWantBrief] = useState(provider !== null && briefed !== provider.plugin);
  const flow = useNode<FlowsNode>(provider === null ? null : "flows").data?.[form];
  const hand = flow?.hand ?? null;
  const brief = wantBrief && !(flow !== undefined && (flow.at !== null || flow.done || flow.steps.some((one) => one.done) || hand !== null));
  useEffect(() => {
    if (!wantBrief || provider === null || hand === null) return;
    briefed = provider.plugin;
    setWantBrief(false);
  }, [wantBrief, provider, hand]);
  const focusedOn = useRef<string | null>(null);
  useEffect(() => {
    const view = `${step} ${brief}`;
    if (focusedOn.current === view) return;
    focusedOn.current = view;
    first.current?.focus();
  });
  const coverage = useNode<CoverageNode>(brief ? "data/coverage" : null);
  const plugins = useNode<PluginKind[]>(brief ? "plugins" : null).data;
  // A data provider's lede opens with what it is, the line atop its page in Connections.
  const panels = useNode<PanelsNode>(provider?.group === "Data providers" ? "data/panels" : null);
  const lede = [panels.data && provider ? aboutOf(panels.data, provider.plugin) : "", provider?.lede].filter(Boolean).join(" ");
  // A channel's form, and its row: a pairing or linked row's record is sealed, so its secrets may be left empty.
  const channel = provider?.post?.route === "channels/link" ? String(provider.post.body.channel) : null;
  const row = useNode<ChannelRow[]>(channel === null ? null : "channels").data?.find((one) => one.id === channel);
  const sealed = row?.state === "pairing" || row?.state === "linked";
  // Remote Control's form: a code it answered is spent once the flow's pair step is done.
  const remote = provider?.post?.route === "remote/link";
  const devices = useNode<RemoteNode>(remote ? "remote" : null).data?.devices ?? [];
  const [told, setTold] = useState<Linked | null>(null);
  const paired = remote ? flow?.steps.some((one) => one.kind === "pair" && one.done) === true : row?.state === "linked";
  const newest = devices.toSorted((a, b) => b.paired_utc - a.paired_utc)[0];
  // The last screen's sentence: the phone a code paired, else the form linked.
  const linkedLine = remote && told?.pair !== undefined && newest ? `${newest.name} is paired.` : `${provider?.title} is linked.`;
  // One of a single step draws no rail, just that step's body.
  const rail = flow !== undefined && flow.steps.length > 1 ? flow : null;
  const stand = flow === undefined ? null : standing(flow);
  const doing = stand?.kind === "do" && phase !== "done" ? stand : null;
  // Standing on the sign-in, the body is its wait: nothing left to type.
  const signing = stand?.kind === "sign_in";
  // Standing on the pair, the body is the code this sheet's post answered, else the row's pending one (a reopened sheet), and a post for a new one.
  const pairing = stand?.kind === "pair";
  // A code renews in place while it shows, until the phone pairs or the sheet closes; a refusal keeps it and says why.
  const [lapse, sayLapse] = useSaid();
  useEffect(() => {
    if (!remote || !pairing || told?.pair === undefined || paired) return;
    const timer = setTimeout(async () => {
      const answer = await verb(provider!.post!.route, provider!.post!.body);
      if (answer.status === 0) return;
      if (answer.status !== 200) return sayLapse(refusal(answer.status, answer.body));
      sayLapse(null);
      setTold(answer.body as Linked);
    }, RENEW);
    return () => clearTimeout(timer);
  }, [told, pairing, paired]);
  // The steps ticked before this sheet saw them stay quiet: only a tick while it stands brings the window forward.
  const ticked = useRef<Set<string> | null>(null);
  useEffect(() => {
    if (!remote || flow === undefined) return;
    const now = flow.steps.filter((one) => FRONTS.includes(one.id) && one.done).map((one) => one.id);
    const before = ticked.current;
    ticked.current = new Set([...(before ?? []), ...now]);
    if (before !== null && now.some((id) => !before.has(id)) && !document.hasFocus()) void (window as unknown as View).taji?.front?.();
  }, [flow]);
  const [unopened, setUnopened] = useState<string | null>(null);
  // The steps this sheet's flow/open answered 200 for: the open act gives the prominent one up to the next.
  const [visited, setVisited] = useState<ReadonlySet<string>>(new Set());
  // While the Ask Agent row draws or a hand-off runs, a step of the user's own wears its caption.
  const agents = useAgents(flow);
  const lane = hand !== null || (agents?.length ?? 0) > 0;
  // The kept failure on this flow's key step: its well is the first field's description, and focus goes to it when it lands.
  const wellId = useId();
  const clockId = useId();
  const refusedAt = flow?.at?.word != null && stand?.kind === "type" ? flow.at : null;
  const well = flow?.at && flow.at.step === stand?.id && (flow.at.say !== null || flow.at.detail !== null) ? <Well id={wellId} title={flow.title} at={flow.at} /> : null;
  // The fields an agent filled: each drawn in its input's place, left out of the post.
  const carried = flow?.carried ?? [];
  // The `type` step's fields; one a step asks aside is drawn on that step.
  const own = provider === null ? [] : typedOf(provider);
  const typedFirst = own.find((one) => !carried.includes(one.name))?.name;
  // The rail's one polite line: a field's arrival, its discard, or a hand-off ending.
  const [heard, hear] = useSaid();
  const had = useRef<string[] | null>(null);
  useEffect(() => {
    if (flow === undefined) return;
    const before = had.current;
    had.current = carried;
    // What the sheet opened over arrived before it: said only once it arrives while open.
    const came = before === null ? [] : own.filter((one) => carried.includes(one.name) && !before.includes(one.name));
    if (came.length > 0) hear(`Your agent filled ${came.map((one) => one.label).join(" and ")}`);
  });
  const openedDone = useRef<boolean | null>(null);
  useEffect(() => {
    if (flow === undefined) return;
    if (openedDone.current === null) openedDone.current = flow.done;
    if (!openedDone.current && flow.done && phase !== "posting" && phase !== "done") setPhase("done");
  }, [flow?.done, phase]);
  const lastHand = useRef<string | null>(null);
  useEffect(() => {
    if (flow === undefined) return;
    const wasHand = lastHand.current;
    lastHand.current = hand?.name ?? null;
    if (wasHand !== null && hand === null && !flow.done) hear(`${wasHand} stopped. Finish the steps here, or ask again.`);
  });
  // `at` moves the rail under the pointer (an agent's field arriving stands it on `type`): the act takes no press
  // until the new step has stood `STAND` ms.
  const standId = stand?.id ?? null;
  const was = useRef(standId);
  const movedAt = useRef(0);
  useEffect(() => {
    if (was.current === standId) return;
    was.current = standId;
    movedAt.current = Date.now();
  }, [standId]);
  useEffect(() => {
    if (refusedAt !== null) first.current?.focus();
  }, [refusedAt?.word, refusedAt?.say]);
  const client = useQueryClient();
  // The field Discard gave back its input: focused once it mounts.
  const back = useRef<string | null>(null);
  const discard = async (name: string, label: string) => {
    const answer = await verb("flow/secret", { flow: form, field: name, value: null });
    if (answer.status !== 200) return hear(refusal(answer.status, answer.body));
    back.current = name;
    setTyped(Object.fromEntries(Object.entries(typed).filter(([one]) => one !== name)));
    // The kernel's answer is the carried names now: drawn before the reread its frame starts.
    const now = (answer.body as { carried: string[] }).carried;
    client.setQueryData<FlowsNode>(["read", "flows"], (node) => node && { ...node, [form]: { ...node[form]!, carried: now } });
    hear(`${label} cleared`);
  };

  // The post's answer is the verdict, but a post can drop: then `link.last`
  // says how it ended. No poll: `/ws/live` frames its own loss as `lagged`, and a reopen hears the paths since or `resync`, each rereading what it lost.
  useEffect(() => {
    if (phase !== "posting" || provider === null || step !== "provider") return;
    const verdict = settled(provider.record, link, since.current);
    if (verdict === null) return;
    if (verdict.ok) return setPhase("done");
    // The flow's `at` says why, on its step.
    refuse(null);
  }, [link, phase, provider, step]);

  const refuse = (words: string | null, noted = false) => {
    say(words);
    setNote(noted);
    setPhase("refused");
  };

  // The device asks first; the kernel mints the backup password and seals under both before it answers.
  const sealIt = async () => {
    setPhase("posting");
    say(null);
    const got = await seal(device);
    if (got === "sealed") {
      void invalidate("link");
      return form === "vault" ? leave() : setPhase("idle");
    }
    if ("said" in got) {
      if (got.bare) setBare(true);
      return refuse(got.said);
    }
    setMinted({ password: got.password, by: device });
    setPhase("idle");
    void invalidate("link");
  };
  // A provider's form goes on to its key; the vault's own closes.
  const savedIt = () => (form === "vault" ? leave() : setMinted(null));
  const unlockDevice = async () => {
    setPhase("posting");
    say(null);
    const got = await unlock(device!);
    if (got === "cancelled") return setPhase("idle");
    if (typeof got === "object" && "backup" in got) {
      setBackup(true);
      return refuse(got.backup, true);
    }
    if (got !== "ok") return refuse(got.said);
    await invalidate("link");
    opened("unlock");
  };
  const unlockPassword = async () => {
    const typed = password;
    setPassword("");
    setPhase("posting");
    say(null);
    const refused = await unlockBy(typed);
    if (refused !== null) return refuse(refused);
    await invalidate("link");
    opened("unlock");
  };
  const opened = (which: Exclude<Step, "provider">) => {
    if (form === "vault") {
      setFinished(which);
      setPhase("done");
    } else {
      setPhase("idle");
    }
  };

  const linkIt = async (provider: LinkForm, again = false) => {
    if (asksBudget) {
      if (!DOLLARS.test(budget.trim())) return refuse(UNDOLLARED);
      const set = await verb("link/data/budget", { data_budget: budget.trim() });
      if (set.status !== 200) return refuse(refusal(set.status, set.body));
    }
    const { route, body } = again ? linkPost(provider, typed, true) : posted(provider, typed, sealed || pairing, carried);
    setTyped(kept(provider, typed));
    hear(null);
    stopped.current = false;
    since.current = Date.now();
    setPhase("posting");
    const answer = await verb(route, body);
    // The kernel frames `link` before it replies: the 200 is the verdict, the reread not waited on.
    void invalidate("link");
    // A dropped fetch (status 0) leaves the phase `posting`; the effect above settles it.
    if (answer.status === 0) return;
    // A handoff's 200 is `link.ts` starting, not the link: the effect above settles it.
    if (answer.status === 200 && provider.handoff) return;
    if (answer.status === 200 && (channel !== null || remote)) {
      setTold(answer.body as Linked);
      // Read after the link, so a row linked before it never reads as this code paired.
      await invalidate(remote ? "remote" : "channels");
    }
    if (answer.status === 200) return setPhase("done");
    const proof = proves && !stopped.current && answer.status === 409 ? deviceRefused(answer.body, device!) : null;
    refuse(proof ?? linkFailed(answer.status, answer.body));
  };

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (phase === "posting" || phase === "done" || minted !== null) return;
    if (step === "provider" && provider!.post !== null) {
      if (Date.now() - movedAt.current < STAND || (live && !ready)) return;
      void linkIt(provider!);
    } else if (step === "mint") void sealIt();
    else if (step === "unlock" && !typing) void unlockDevice();
    else if (step === "unlock" && password !== "") void unlockPassword();
    else if (step === "unlock") refuse("Type your backup password");
  };

  // A flow standing on a kept failure says it as `at.say` on its step, never also the post's reason.
  const error = step === "provider" && flow?.at?.word ? null : <Refusal phase={phase} said={said} />;
  const vaultStep = step === "provider" ? null : vaultCopy(link)[step];
  const done = phase === "done";
  // While the standing step is the agent's, the body is its title and the strip; the user's acts come back with Take over.
  const driving = hand !== null && stand !== null && !yoursOf(stand) && !done;
  // A live form ends on what turning live means, ticked before its press. The kernel asks the device itself before a
  // live `venue/link` or `venue/start` dials anything, so the press names it there.
  const live = provider?.env === "live" && step === "provider" && !brief && !done && !driving;
  const proves = live && device !== null && link?.vault?.device?.enrolled === true && ["link/venue/link", "link/venue/start"].includes(provider!.post?.route ?? "");
  const ready = ack && own.every((one) => carried.includes(one.name) || one.default !== null || (typed[one.name] ?? "").trim() !== "");
  const liveAct = proves ? `Turn on live with ${device}` : "Turn on live trading";
  const maker = hand?.name ?? null;
  // What the link's press says while its post waits.
  const waits = provider?.waiting ?? (flow?.steps.some((one) => one.kind === "sign_in") ? `Waiting for ${provider?.title}` : "Linking…");

  let fields: ReactNode = null;
  if (!done && step === "rekey") {
    fields = <VaultRows link={link} acts={{ enroll, prove, rekey, generate: generatePassword }} />;
  } else if (!done && step === "mint") {
    const [stays, unseen] = vaultCopy(link).mint.facts;
    fields = (
      <>
        <ul className="ls-facts" data-eid="link.sheet.facts">
          <li>
            <ShieldCheck size={16} strokeWidth={1.75} aria-hidden="true" />
            {stays}
          </li>
          <li>
            <EyeOff size={16} strokeWidth={1.75} aria-hidden="true" />
            {unseen}
          </li>
        </ul>
        {unbound && <p className="ls-note">{unbound}</p>}
      </>
    );
  } else if (!done && typing) {
    fields = (
      <>
        <Named form="vault" />
        <FieldRow
          label="Backup password"
          error={note ? null : error}
          note={note && said !== null ? said.text : undefined}
          invalid={phase === "refused" && !note}
        >
          <Input
            className="key"
            type="password"
            name="password"
            required
            autoComplete="current-password"
            spellCheck={false}
            value={password}
            onChange={(event) => setPassword(event.target.value)}
            data-eid="link.sheet.password"
            ref={(el) => void (first.current = el)}
          />
        </FieldRow>
        <Wipe
          button="ls-quiet"
          eid="link.sheet.wipe"
          disabled={phase === "posting"}
          onRefused={refuse}
          onWiped={() => {
            say(null);
            setPhase("idle");
          }}
        />
      </>
    );
  }
  // The key's fields; a callback is no secret: it shows.
  if (!done && !vaultStep && provider && !signing && !pairing)
    fields = (
      <>
        {own.some((one) => one.kind === "secret") && <Named form={form} />}
        {own.map(({ name, label, kind, help }, n) =>
          carried.includes(name) ? (
            <Carried key={name} label={label} act={provider!.act} from={live ? (maker ?? "your agent") : null} eid={`link.sheet.${name}`} onDiscard={() => void discard(name, label)} />
          ) : (
            <FieldRow
              key={name}
              label={label}
              error={n === 0 && !live ? error : null}
              note={help ?? undefined}
              invalid={(phase === "refused" && !live) || (refusedAt !== null && name === typedFirst)}
            >
              <Input
                className={kind === "secret" ? "key" : undefined}
                aria-describedby={refusedAt !== null && name === typedFirst && well !== null ? wellId : undefined}
                type={kind === "secret" ? "password" : kind === "url" ? "url" : "text"}
                name={name}
                required
                autoComplete="off"
                autoCapitalize="none"
                autoCorrect="off"
                spellCheck={false}
                placeholder={kind === "secret" && sealed ? (own.length === 1 ? "Leave empty to keep the sealed token" : "Leave every field empty to keep the sealed ones") : undefined}
                value={typed[name] ?? ""}
                onChange={(event) => setTyped({ ...typed, [name]: event.target.value })}
                data-eid={`link.sheet.${name}`}
                ref={(el) => {
                  if (name === typedFirst) first.current = el;
                  if (el !== null && back.current === name) {
                    back.current = null;
                    el.focus();
                  }
                }}
              />
            </FieldRow>
          ),
        )}
        {asksBudget && (
          <FieldRow label="Data budget, dollars" error={null} note="Every fetch is held to it.">
            <Input
              inputMode="decimal"
              autoComplete="off"
              value={budget}
              onChange={(event) => setBudget(event.target.value)}
              data-eid="link.sheet.budget"
            />
          </FieldRow>
        )}
      </>
    );

  const opening = provider !== null && vaultStep !== null;
  const footText = done || pairing
    ? null
    : vaultStep
      ? vaultStep.foot
      : (own.length === 0 && phase === "refused") || live
        ? null
        : provider!.risk;
  // Nothing to type: the act alone links. Standing on the pair, it asks a new code.
  const connecting = provider !== null && own.length === 0 && step === "provider" && !pairing;
  // A served form no seat links in this build: its act stays, disabled.
  const unseated = step === "provider" && provider!.post === null;
  let adds = "";
  if (brief && coverage.data && plugins && named(coverage.data, provider!.plugin)) {
    const found = unlocks(coverage.data, caps(coverage.data), providers(coverage.data, link, forms, plugins), provider!.plugin, plugins);
    const covers = found.filter((one) => one.orders > 0 || one.data);
    const readied = found.filter((one) => one.features.length > 0);
    adds =
      coverage.data.economic?.provider === provider!.plugin
        ? "The economic calendar."
        : found.length > 0
          ? [
              covers.length > 0 &&
                `Adds what you don't have yet: ${covers.map(({ name, orders, data }) => [name, orders > 0 ? `${orders} orders` : "", data ? "data" : ""].filter(Boolean).join(" ")).join(" · ")}`,
              readied.length > 0 &&
                `Plugin features it adds: ${[...Map.groupBy(readied, (one) => one.features.join(", "))].map(([features, classes]) => `${features} · ${classes.map((one) => one.name.toLowerCase()).join(", ")}`).join("; ")}`,
            ]
              .filter(Boolean)
              .join(". ")
          : "Everything it offers is already covered by what you linked.";
  }

  const openStep = async (id: string) => {
    setUnopened(null);
    // The kernel opens a place on the device, where a phone's user is not looking; the press itself must open it (Safari's gesture rule).
    const to = id === "after" ? flow?.after_open?.to : flow?.steps.find((one) => one.id === id)?.open?.to;
    if (onPhone() && to?.startsWith("https://")) {
      window.open(to, "_blank", "noopener");
      return setVisited((now) => new Set([...now, id]));
    }
    const answer = await verb("flow/open", { flow: form, step: id });
    if (answer.status !== 200) return setUnopened(refusal(answer.status, answer.body));
    setVisited((now) => new Set([...now, id]));
  };
  // Next and a rail click move the kernel's mark; the sheet follows the `at` it then serves.
  const mark = async (step: string | null) => {
    const answer = await verb("flow/mark", { flow: form, step });
    if (answer.status !== 200) hear(refusal(answer.status, answer.body));
  };
  // A standing step of the manifest's, its acts in one fixed order: Open where it has one, the advancing act, then
  // Come back later on a wait. Which is prominent follows the step's state; no act moves.
  const doBody = doing && (() => {
    const kernelled = flow!.steps.some((one) => one.kind === "type" || one.kind === "sign_in");
    const here = flow!.at?.step === doing.id ? flow!.at : null;
    const word = here?.word != null;
    // Where the flow has a key or a sign-in the form's act is that step's: Next here, except to look again at a done flow.
    const checks = word && (!kernelled || flow!.done);
    // While the act's post waits, the kernel moves the flow on as each step comes true: no Next.
    const next = phase !== "posting" && (kernelled ? !checks : doing.fails.length === 0);
    const submit = !kernelled || checks;
    // A line `at` says with no word is what the kernel itself waits on, not the user.
    // Nor is a step that is not the user's: the kernel is the one at work.
    const busy = !yoursOf(doing) || (here?.say != null && !word) ? "Linking…" : (provider!.waiting ?? "Linking…");
    const until = here?.until_utc ?? null;
    const ahead = until !== null && until * 1000 > Date.now();
    const waiting = !word && ahead;
    // The one still line, read at draw: no timer, no announcement, no act disabled by it.
    const clock = until === null ? null : word ? (ahead ? `Try again after ${when(until)}.` : null) : ahead ? `Usually ready by ${when(until)}. You can close this. Taji keeps your place.` : "Should be ready now.";
    const lead = waiting ? "later" : doing.open && !visited.has(doing.id) ? "open" : submit ? "submit" : "next";
    const act = (which: string) =>
      lead === which
        ? { variant: "prominent" as const, className: "ls-go", "aria-describedby": clock === null ? undefined : clockId, ref: (el: HTMLElement | null) => void (first.current = el) }
        : { size: "small" as const, className: "ls-act" };
    return (
      <>
        {(doing.fields ?? []).map(({ name, label, help }) => (
          <FieldRow key={name} label={label} error={null} note={help ?? undefined}>
            <Input
              type="tel"
              name={name}
              autoComplete="off"
              spellCheck={false}
              value={typed[name] ?? ""}
              onChange={(event) => setTyped({ ...typed, [name]: event.target.value })}
              data-eid={`link.sheet.${name}`}
            />
          </FieldRow>
        ))}
        {unopened !== null && <p className="t-body ls-note">{unopened}</p>}
        {clock !== null && (
          <p className="t-body ls-clock" id={clockId}>
            {clock}
          </p>
        )}
        {live && submit && <LivePane title={provider!.title} paper={link?.venues?.[provider!.plugin]?.sealed?.paper === true} ack={ack} onAck={setAck} />}
        <div className="ls-foot">
          {live && submit && <Refusal phase={phase} said={said} />}
          {/* Open stays live while the post waits: what it opens is often what the post waits on. */}
          {doing.open && (
            <Button type="button" {...act("open")} data-eid="link.sheet.open" onClick={() => void openStep(doing.id)}>
              {doing.open.label}
              <ArrowUpRight size={16} strokeWidth={1.75} aria-hidden="true" />
            </Button>
          )}
          {next && (
            <Button type="button" {...act("next")} data-eid="link.sheet.next" onClick={() => void mark(doing.id)}>
              Next
            </Button>
          )}
          {submit && (
            <Button
              type="submit"
              {...act("submit")}
              tint={live ? "var(--money)" : undefined}
              disabled={phase === "posting" || unseated || (live && !ready)}
              data-eid="link.sheet.submit"
            >
              {phase === "posting" ? <i className="spin" aria-hidden="true" /> : live && proves && !word && <DeviceIcon size={16} strokeWidth={1.75} aria-hidden="true" />}
              {unseated ? `This build cannot link ${provider!.title} yet` : phase === "posting" ? busy : word ? "Check again" : live ? liveAct : provider!.act}
            </Button>
          )}
          {waiting && (
            <Button type="button" {...act("later")} onClick={() => leave()}>
              Come back later
            </Button>
          )}
        </div>
      </>
    );
  })();
  // A rail click goes back to a step: the kernel's mark becomes the `do` step before it, none before the first.
  const goBack = (id: string) => {
    const before = rail!.steps.slice(0, rail!.steps.findIndex((one) => one.id === id));
    void mark(before.findLast((one) => one.kind === "do")?.id ?? null);
  };
  // The last screen, "<title> is linked.", says all there is to say: no step's head over it. An arm's code, not yet scanned or sent, is still its step's.
  const linkedScreen = done && !vaultStep && !(told?.pair !== undefined && !paired);
  const host = (body: ReactNode) =>
    rail ? (
      <Steps steps={walked(rail, stand).map((one) => ({ ...one, say: driving && one.id === stand?.id ? undefined : one.say, yours: yoursOf(one) }))} lane={lane} agent={hand?.name} stand={stand?.id ?? null} status={well} said={heard} last={linkedScreen} onStand={goBack}>
        {body}
      </Steps>
    ) : (
      <>
        {/* A flow of one step has no fold to hold its head: it stands above the body, its well a live region from the first draw. */}
        {flow !== undefined && step === "provider" && !done && (
          <div className="ls-one">
            <StepHead title={stand?.kind === "do" ? stand.title : undefined} say={stand?.kind === "do" && !driving ? stand.say : undefined} status={well} />
          </div>
        )}
        {body}
      </>
    );

  const stage =
    tabs.length > 1 ? (
      <Segmented
        className="ls-tabs"
        options={tabs.map((one) => ({
          value: one.form,
          label: `${one.env === "paper" ? "Paper" : "Live"}${link?.venues?.[provider!.plugin]?.sealed?.[one.env!] === true ? " · linked" : ""}`,
        }))}
        value={form}
        onValueChange={(tab) => onForm(tab as Form)}
        aria-label="Paper or live"
        eid="link.sheet.tabs"
      />
    ) : null;

  if (minted !== null) {
    const words = vaultCopy(link).saved(minted.by);
    return (
      <Pane initialFocus data-eid="link.sheet" data-form={form} data-state="saved" data-step="saved">
        <div className="ls-pad">
          <div className="ls-head">
            <Dialog.Title className="t-title ls-title">{words.title}</Dialog.Title>
          </div>
          <p className="t-body ls-lede">{words.lede}</p>
          <Saved password={minted.password} eid="link.sheet.saved" line={false} onSaved={savedIt} />
          <ul className="ls-facts">
            <li>
              <CircleAlert size={16} strokeWidth={1.75} aria-hidden="true" />
              {words.fact}
            </li>
          </ul>
        </div>
      </Pane>
    );
  }

  return (
    <Pane
      // The open vault's settings take no focus: its first act is a switch, not a question.
      initialFocus={() => first.current ?? step !== "rekey"}
      data-eid="link.sheet"
      data-form={form}
      data-state={phase}
      data-step={brief ? "brief" : step}
    >
      <form className="ls-pad" onSubmit={submit} noValidate>
        <div className="ls-head">
          <div>
            {provider && <div className="ls-label">{provider.group}</div>}
            <Dialog.Title className="t-title ls-title">
              {provider && markOf(provider.plugin) && (
                <img
                  className="ls-logo"
                  src={markOf(provider.plugin)!.src}
                  style={{ height: markOf(provider.plugin)!.height }}
                  alt=""
                  data-eid="link.sheet.logo"
                />
              )}
              {provider ? provider.title : vaultStep!.title}
              {provider && isFree(provider.plugin) && (
                <span className="ls-label" data-eid="link.sheet.free">
                  (Free)
                </span>
              )}
            </Dialog.Title>
          </div>
          <Close eid="link.sheet.close" />
        </div>
        {/* Taji's own line, above anything the plugin's author wrote, for every form whose key goes out (K4). */}
        {provider && provider.hosts.length > 0 && (
          <p className="t-body ls-lede" data-eid="link.sheet.hosts">
            {`Your key is sent only to ${provider.hosts.join(", ")}.`}
          </p>
        )}
        {flow &&
          (hand !== null ? (
            <HandStrip hand={hand} size="strip" onChat={() => void showChat(hand)} />
          ) : (
            <Hand
              flow={flow}
              rows={agents}
              onHand={(next) =>
                client.setQueryData<FlowsNode>(["read", "flows"], (node) =>
                  node && node[form] ? { ...node, [form]: { ...node[form]!, hand: next } } : node,
                )
              }
            />
          ))}
        {provider && !brief && !done && (rail === null || stand === null) && <p className="t-body ls-lede">{lede}</p>}
        {provider?.relink && !brief && flow?.at?.word !== "due" && link?.venues?.[provider.plugin]?.relink && (
          <p className="t-body ls-lede" data-eid="link.sheet.relink">
            {provider.relink}
            {typeof link.venues[provider.plugin]?.refresh_by_utc === "number" && ` by ${when(link.venues[provider.plugin]!.refresh_by_utc!)}`}: sign in again.
          </p>
        )}
        {!brief && stage}
        {brief ? (
          <>
            <dl className="ls-brief" data-eid="link.sheet.brief">
              {provider!.env !== null && (
                <>
                  <dt className="ls-label">Paper or live</dt>
                  <dd data-eid="link.sheet.brief.stage">
                    {stage}
                    <span className="ls-brief-risk" data-eid="link.sheet.brief.risk">{provider!.risk}</span>
                  </dd>
                </>
              )}
              <dt className="ls-label">Why link it</dt>
              <dd data-eid="link.sheet.brief.why">{provider!.brief.why}</dd>
              {adds && (
                <>
                  <dt className="ls-label">What it adds</dt>
                  <dd data-eid="link.sheet.brief.adds">{adds}</dd>
                </>
              )}
              <dt className="ls-label">What Taji reads</dt>
              <dd data-eid="link.sheet.brief.reads">{`${provider!.brief.reads} ${provider!.brief.never}`}</dd>
              <dt className="ls-label">What you'll need</dt>
              <dd data-eid="link.sheet.brief.need">{provider!.brief.need}</dd>
              {rail && (
                <>
                  <dt className="ls-label">The steps</dt>
                  {rail.steps.map((one, n) => (
                    <dd key={one.id} data-eid={`link.sheet.brief.steps.${one.id}`}>
                      <span className="num">{n + 1}.</span> {one.title}
                      {lane && yoursOf(one) && <span className="ls-yours"> Yours</span>}
                    </dd>
                  ))}
                </>
              )}
            </dl>
            <div className="ls-foot">
              {/* A carried key passed through the agent: its transcript holds a copy. */}
              {/* A channel seals its fields but an `on` one (handed to the link, never sealed), a venue its vault record. */}
              {(provider!.fields.some((one) => !one.on) || provider!.record !== null) && (
                <span className="t-body">Keys stay sealed in the vault on {onPhone() ? "your" : "this"} device.{!flow?.steps.some((one) => !one.done && !yoursOf(one)) && carried.length === 0 && " Your agent never sees them."}</span>
              )}
              <Button
                variant="prominent"
                type="button"
                className="ls-go"
                data-eid="link.sheet.brief.go"
                ref={(el) => void (first.current = el)}
                onClick={() => {
                  briefed = provider!.plugin;
                  setWantBrief(false);
                }}
              >
                Continue
              </Button>
            </div>
          </>
        ) : (
          host(driving ? null : doing ? doBody : <>
            {/* Under a rail the vault's step says its own sentence. */}
            {vaultStep && !done && rail === null && (
              <p className="t-body ls-lede">{step === "rekey" && link?.vault?.ttl_hours === null ? LOCK_OFF : vaultStep.lede}</p>
            )}
            {live ? (
              <LivePane title={provider!.title} paper={link?.venues?.[provider!.plugin]?.sealed?.paper === true} ack={ack} onAck={setAck}>
                {fields}
                {carried.length > 0 && (
                  <p className="t-body ls-note" data-eid="link.sheet.live.made">
                    {maker ?? "Your agent"} made this key, so it has seen it. Taji never shows it again.
                  </p>
                )}
              </LivePane>
            ) : (
              fields
            )}
            {pairing && !done && row?.pair && (
              <p className="ls-pair" data-eid="link.sheet.pair">
                {row.pair}
              </p>
            )}
            {done && told !== null ? (
              <Answered answer={told} paired={paired} line={linkedLine} flow={flow} onOpen={() => void openStep("after")} />
            ) : (
              done &&
              (vaultStep ? (
                <p className="t-body ls-done" data-eid="link.sheet.done">
                  {vaultStep.done}
                </p>
              ) : (
                <LinkedLine line={linkedLine} flow={flow} onOpen={() => void openStep("after")} />
              ))
            )}
            {provider && !opening && !done && !pairing && provider.sources.length > 0 && (
              <div className="ls-src" data-eid="link.sheet.sources">
                Sources:{" "}
                {provider.sources.map(([label, url], n) => (
                  <span key={url}>
                    {n > 0 && " · "}
                    <a href={url} target="_blank" rel="noreferrer">
                      {label}
                    </a>
                  </span>
                ))}
              </div>
            )}
            {phase === "posting" && provider?.paste && <Pasted />}
            {!done && phase !== "posting" && provider?.again && link?.venues?.[provider.plugin] && (
              <div className="ls-alt">
                <Button
                  size="small"
                  type="button"
                 
                  data-eid="link.sheet.again"
                  onClick={() => void linkIt(provider, true)}
                >
                  Sign in again with the sealed key
                </Button>
              </div>
            )}
            <div className="ls-foot">
              {footText !== null && <span className="t-body">{footText}</span>}
              {(connecting || pairing) && !live && phase === "refused" && error}
              {/* A live refusal is the device's or the link's, never a field's: it stands beside the press, past any kept failure's well. */}
              {live && <Refusal phase={phase} said={said} />}
              {remote && done && <Said className="ls-err" data-eid="link.sheet.error" said={lapse} />}
              {vaultStep && !typing && phase === "refused" && error}
              {/* A handoff's sign-in is `link.ts`'s, closed there: no kernel link to cancel. */}
              {phase === "posting" && step === "provider" && provider!.record !== null && !provider!.handoff && (
                <Button
                  size="small"
                  type="button"
                 
                  data-eid="link.sheet.cancel"
                  onClick={() => {
                    stopped.current = true;
                    void verb("link/venue/cancel", {});
                  }}
                >
                  Cancel
                </Button>
              )}
              {asks && !typing && !done && (
                <button type="button" className="ls-quiet" data-eid="link.sheet.backup" disabled={phase === "posting"} onClick={() => setBackup(true)}>
                  Use backup password
                </button>
              )}
              {live && phase !== "posting" && (
                <Button
                  size="small"
                  type="button"
                  data-eid="link.sheet.paper"
                  ref={typedFirst === undefined ? (el) => void (first.current = el) : undefined}
                  onClick={() => leave()}
                >
                  Stay on paper
                </Button>
              )}
              {done ? (
                <Button variant="prominent" type="button" className="ls-go" onClick={() => leave()}>
                  Done
                </Button>
              ) : live ? (
                <Button
                  variant="prominent"
                  tint="var(--money)"
                  className="ls-go"
                  type="submit"
                  disabled={phase === "posting" || unseated || !ready}
                  data-eid="link.sheet.live"
                >
                  {phase === "posting" ? <i className="spin" aria-hidden="true" /> : proves && <DeviceIcon size={16} strokeWidth={1.75} aria-hidden="true" />}
                  {unseated ? `This build cannot link ${provider!.title} yet` : phase === "posting" ? waits : liveAct}
                </Button>
              ) : step === "rekey" ? (
                <Dialog.Close render={<Button size="small" />}>Done</Dialog.Close>
              ) : connecting ? (
                <Button
                  variant="prominent"
                  className="ls-go"
                  type="submit"
                  disabled={phase === "posting" || unseated}
                  data-eid="link.sheet.connect"
                  ref={(el) => void (first.current = el)}
                >
                  {phase === "posting" && <i className="spin" aria-hidden="true" />}
                  {unseated
                    ? `This build cannot link ${provider!.title} yet`
                    : phase === "posting"
                      ? (provider!.waiting ?? "Connecting")
                      : phase === "refused"
                        ? "Try again"
                        : provider!.act}
                </Button>
              ) : (
                <Button
                  variant="prominent"
                  className="ls-go"
                  type="submit"
                  disabled={phase === "posting" || unseated}
                  data-eid="link.sheet.submit"
                  ref={(vaultStep && !typing) || (step === "provider" && (pairing || typedFirst === undefined)) ? (el) => void (first.current = el) : undefined}
                >
                  {phase === "posting" && <i className="spin" aria-hidden="true" />}
                  {vaultStep && !typing && device !== null && phase !== "posting" && <DeviceIcon size={16} strokeWidth={1.75} aria-hidden="true" />}
                  {unseated
                    ? `This build cannot link ${provider!.title} yet`
                    : phase === "posting"
                    ? vaultStep
                      ? vaultStep.busy
                      : waits
                    : vaultStep
                      ? typing || device === null
                        ? vaultStep.act
                        : `${vaultStep.by} with ${device}`
                      : pairing
                        ? "Show a new code"
                        : provider!.act}
                </Button>
              )}
            </div>
          </>)
        )}
      </form>
    </Pane>
  );
}

/**
 * While a `paste` form's sign-in waits: the address bar's URL, for when the page after
 * the sign-in never loaded. The kernel checks it as its loopback would; the
 * sign-in's own call answers the verdict.
 */
function Pasted() {
  const id = useId();
  const [url, setUrl] = useState("");
  const [said, setSaid] = useState<string | null>(null);
  const hand = async () => {
    const answer = await verb("link/venue/redirect", { url });
    setUrl("");
    const word = (answer.body as { error?: unknown } | null)?.error;
    setSaid(
      answer.status === 200
        ? "Handed to the sign-in."
        : word === "denied"
          ? "That address is not this sign-in's: sign in from the page Taji opened."
          : "That address carries no code: copy the whole address bar after signing in.",
    );
  };
  return (
    <div className="ls-field" data-eid="link.sheet.redirect">
      <label className="t-label" htmlFor={id}>
        Browser warned or page never loaded? Paste its address
      </label>
      <span className="ls-row">
        {/* An address, not a password (a password field would ask a password manager about it): masked, as the
            one-time code it carries is a secret. */}
        <Input
          id={id}
          className="key ls-masked"
          type="text"
          autoComplete="off"
          spellCheck={false}
          value={url}
          onChange={(event) => setUrl(event.target.value)}
          onCopy={(event) => event.preventDefault()}
          onCut={(event) => event.preventDefault()}
        />
        <Button size="small" type="button" disabled={url.trim() === ""} onClick={() => void hand()}>
          Hand over
        </Button>
      </span>
      {said && <span className="t-body">{said}</span>}
    </div>
  );
}

/** A kept failure on a step: the alert mark, the step's sentence, then the vendor's own words. Its id is what the first field points at. */
function Well({ id, title, at }: { id: string; title: string; at: FlowAt }) {
  return (
    <span id={id} className="ls-well">
      {at.word !== null && <CircleAlert size={16} strokeWidth={1.75} aria-hidden="true" />}
      <span>
        {at.say}
        {at.detail !== null && <span className="ls-detail">{`${title} said: "${at.detail}"`}</span>}
      </span>
    </span>
  );
}

const showChat = (hand: { agent: string; session: string }) =>
  pageHost?.chat ? pageHost.chat(hand) : (window as unknown as { taji?: { agent?: () => Promise<void> } }).taji?.agent?.();

/**
 * The flow handed to the Agent panel: a new chat with the agent picked here, asked the flow's prompt, its window popped
 * out past the sheet. One row: its sentence left, the pick and Ask right; a refusal's reason takes the sentence's
 * place, and a 200 yields to the strip. Drawn where the kernel serves a prompt and an agent is installed.
 */
function Hand({ flow, rows, onHand }: { flow: Flow; rows: AgentRow[] | undefined; onHand: (hand: FlowHand) => void }) {
  const [said, say] = useSaid();
  if (flow.prompt === null || !rows || rows.length === 0) return null;
  return (
    <div role="group" className="ls-hand" aria-label="Your agent" data-eid="link.sheet.agent">
      <Said as="p" className="t-body" said={said}>
        Your agent can see where this stands, do the steps it can and walk you through yours.
      </Said>
      <Ask
        flow={flow}
        rows={rows}
        eid="link.sheet.agent"
        onRefused={say}
        onAsked={(hand) => {
          void showChat(hand);
          onHand(hand);
        }}
      />
    </div>
  );
}

/** What turning a live link on means, with the key it seals (`children`) and the tick its press waits for. */
function LivePane({ title, paper, ack, onAck, children }: { title: string; paper: boolean; ack: boolean; onAck: (ack: boolean) => void; children?: ReactNode }) {
  const id = useId();
  return (
    <section className="ls-live" aria-labelledby={id} data-eid="link.sheet.live.pane">
      <h3 id={id} className="ls-live-title">
        Trade real money with {title}?
      </h3>
      {paper && <p className="t-body ls-lede">Paper stays linked. You can switch back any time.</p>}
      <ul className="ls-live-facts" data-eid="link.sheet.live.facts">
        <li>
          <CircleAlert className="ls-live-money" size={16} strokeWidth={1.75} aria-hidden="true" />
          <span>
            <b>Orders are real.</b> Each one spends real money.
          </span>
        </li>
        <li>
          <ShieldCheck className="ls-live-yes" size={16} strokeWidth={1.75} aria-hidden="true" />
          <span>
            <b>Your agent asks first.</b> Every live order waits for you.
          </span>
        </li>
        <li>
          <ArrowLeftRight size={16} strokeWidth={1.75} aria-hidden="true" />
          <span>
            <b>Taji never moves money.</b> No deposits, no withdrawals.
          </span>
        </li>
      </ul>
      {children}
      <label className="ls-ack">
        <input type="checkbox" checked={ack} onChange={(event) => onAck(event.target.checked)} data-eid="link.sheet.live.ack" />
        <span>I understand orders on this account use real money.</span>
      </label>
    </section>
  );
}

/** A field an agent filled through `flow/secret`, in its input's place: its label and who filled it, never its value;
 *  on a live form masked, `from` the agent that made it. */
function Carried({ label, act, from, eid, onDiscard }: { label: string; act: string; from: string | null; eid: string; onDiscard: () => void }) {
  const id = useId();
  return (
    <div role="group" className="ls-field" aria-labelledby={`${id}-label`} aria-describedby={`${id}-line`} data-eid={`${eid}.carried`}>
      <span id={`${id}-label`} className="glass-ui-field__label">
        {label}
      </span>
      <span className="ls-row ls-carried">
        {from !== null ? (
          <span id={`${id}-line`} className="t-body">
            <span className="key ls-mask" aria-hidden="true">
              ••••••••
            </span>
            <span className="ls-from">from {from}</span>
          </span>
        ) : (
          <span id={`${id}-line`} className="t-body">
            Filled by your agent. Taji does not show it. {act} seals it in your vault.
          </span>
        )}
        <Button size="small" type="button" id={`${id}-discard`} aria-labelledby={`${id}-discard ${id}-label`} data-eid={`${eid}.discard`} onClick={onDiscard}>
          Discard
        </Button>
      </span>
    </div>
  );
}

/**
 * Names a secret for a password manager; nobody types it. Mounted beside each password field, never ahead of it:
 * Chrome's form check reads only controls it has not seen, so one mounted under the brief, or before Use backup
 * password brings its field, reads as missing.
 */
const Named = ({ form }: { form: string }) => <input type="text" autoComplete="username" value={`taji ${form}`} readOnly hidden />;

/** Every form's container: in Taji's window the view's whole box over the glass the page draws; alone, a glass of its own (`sheet.css`). */
/** The sheet's pane: every form's, the plugins' too (`Install.tsx`). */
export function Pane({ children, ...props }: Omit<Dialog.Popup.Props, "className" | "render">) {
  return (
    <Dialog.Popup finalFocus={pageHost?.focus} {...props} className="lsheet">
      {children}
    </Dialog.Popup>
  );
}


/** The device's data budget, `&form=budget`: the one ceiling every fetch is held to; the user's to set, never the agent's. */
function Budget({ link }: { link: LinkNode | undefined }) {
  const now = link?.data_budget == null ? "not set" : money(link.data_budget);
  return (
    <BudgetForm
      form="budget"
      title="Data budget"
      lede={<>What your agent may spend on data in all, now {now}. A fetch above it comes back to you.</>}
      foot="Your agent cannot raise it itself."
      initial={link?.data_budget ?? ""}
      post={(usd) => verb("link/data/budget", { data_budget: usd })}
      onSet={done}
      go={["Confirm", "Confirming…"]}
      eids={{ lede: "link.sheet.spent", field: "link.sheet.budget", go: "link.sheet.submit" }}
    />
  );
}

/**
 * A data budget's form, the device's and a plugin's (`Install.tsx`): dollars typed, refused in words unless they are
 * dollars, then `post`ed, the kernel's refusal drawn and `onSet` run after its 200. `done`, where given, stands in
 * for the button once set, until the field is typed in again.
 */
export function BudgetForm({
  form,
  title,
  lede,
  foot,
  initial,
  post,
  onSet,
  go: [go, going],
  eids,
  done: finished,
}: {
  form: string;
  title: ReactNode;
  lede: ReactNode;
  foot: ReactNode;
  initial: string;
  post: (usd: string) => Promise<{ status: number; body: unknown }>;
  onSet: () => unknown;
  /** The button's words, and while it posts. */
  go: [string, string];
  eids: { lede: string; field: string; go: string };
  done?: ReactNode;
}) {
  const [edited, setTyped] = useState<string | null>(null);
  const typed = edited ?? initial;
  const [phase, setPhase] = useState<Phase>("idle");
  const [said, say] = useSaid();
  const first = useRef<HTMLInputElement | null>(null);
  useEffect(() => first.current?.focus(), []);

  const usd = typed.trim();
  const confirm = async (event: FormEvent) => {
    event.preventDefault();
    if (phase === "posting") return;
    if (!DOLLARS.test(usd)) {
      say(UNDOLLARED);
      return setPhase("refused");
    }
    setPhase("posting");
    const answer = await post(usd);
    if (answer.status !== 200) {
      say(refusal(answer.status, answer.body));
      return setPhase("refused");
    }
    await onSet();
    setPhase("done");
  };

  return (
    <Pane initialFocus={first} data-eid="link.sheet" data-form={form} data-state={phase}>
      <form className="ls-pad" onSubmit={confirm} noValidate>
        <div className="ls-head">
          <Dialog.Title className="t-title">{title}</Dialog.Title>
          <Close eid="link.sheet.close" />
        </div>
        <p className="t-body ls-lede" data-eid={eids.lede}>
          {lede}
        </p>
        <FieldRow label="Data budget, dollars" error={<Refusal phase={phase} said={said} />} invalid={phase === "refused"}>
          <Input
            inputMode="decimal"
            autoComplete="off"
            value={typed}
            onChange={(event) => {
              setTyped(event.target.value);
              if (phase === "done") setPhase("idle");
            }}
            data-eid={eids.field}
            ref={first}
          />
        </FieldRow>
        <div className="ls-foot">
          <span className="t-body">{foot}</span>
          {phase === "done" && finished ? (
            finished
          ) : (
            <Button variant="prominent" type="submit" className="ls-go" disabled={phase === "posting"} data-eid={eids.go}>
              {phase === "posting" && <i className="spin" aria-hidden="true" />}
              {phase === "posting" ? going : go}
            </Button>
          )}
        </div>
      </form>
    </Pane>
  );
}

/** Connections' Forget everything, `&form=forget`: Wipe's ask, in the sheet's own pane. */
function Forget() {
  const [phase, setPhase] = useState<Phase>("idle");
  const [said, say] = useSaid();
  const keep = useRef<HTMLButtonElement | null>(null);
  const go = async () => {
    if (!stood()) return;
    setPhase("posting");
    const refused = await forget();
    if (refused !== null) {
      say(refused);
      return setPhase("refused");
    }
    await invalidate("link");
    done();
  };
  return (
    <Pane initialFocus={keep} data-eid="link.sheet" data-form="forget" data-state={phase}>
      <div className="ls-pad">
        <div className="ls-head">
          <Dialog.Title className="t-title">Forget everything?</Dialog.Title>
          <Close eid="link.sheet.close" />
        </div>
        <p className="t-body ls-lede">{forgotten()}</p>
        <div className="ls-foot">
          <Refusal phase={phase} said={said} />
          <Dialog.Close render={<Button size="small" />} ref={keep} data-eid="link.sheet.cancel">
            Cancel
          </Dialog.Close>
          <Button size="small" type="button" className="confirm-go" data-eid="link.sheet.forget" disabled={phase === "posting"} onClick={() => void go()}>
            Forget everything
          </Button>
        </div>
      </div>
    </Pane>
  );
}
