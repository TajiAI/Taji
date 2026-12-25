// Whose a pane's figures are, said once a pane in its head or foot: `Schwab`, `Yahoo Finance D · Delayed 15m`,
// `Yahoo Finance and FRED`, or `Taji` for what the kernel worked out. A single figure that is another's says so in its own tip.
// Pressed, it lists who could answer: Auto, the linked providers that serve the product, then those to link. In a pane about
// the product (`PaneSource`) a pick pins the pane; anywhere else it leads the product's ranking, which the list's head says. `SourceRefused` is the line
// over a pane whose pin cannot serve. A framed plugin may post neither, so its mark is words alone.
import { Menu } from "@base-ui/react/menu";
import { Check, Pin } from "lucide-react";
import { useContext, type ReactNode } from "react";
import type { components } from "@taji/wire";
import { linkForm, productWord, turnedOff } from "@taji/kit/connections/readiness";
import { named, useProviders } from "@taji/kit/link/forms";
import { classOf } from "@taji/kit/state/item";
import type { Delay } from "@taji/kit/state/quote";
import { said } from "@taji/kit/trade/refusal";
import Act from "@taji/kit/ui/Act";
import DelayedChip, { delayedWords } from "@taji/kit/ui/DelayedChip";
import { MenuPop } from "@taji/kit/ui/Pop";
import type { LinkNode } from "../state/account";
import { act } from "../state/act";
import { PaneSource, pinOn, refusalOf, rereadRanked } from "../state/data";
import { useNode } from "../state/store";
import { via } from "../state/transport";
import { Refused, verb } from "../state/wire";
import { fieldPatch } from "./acts";
import { bound, sayRefused } from "./host";
import "./source-mark.css";

type Schemas = components["schemas"];

/** In `by`, what the kernel worked out. */
export const TAJI = "taji";
const AUTO = "auto";
/** The calendar's sources hold roles of their own: no ranking orders them (`link/prefer` refuses the product). */
const UNRANKED = "economic";

const AND = new Intl.ListFormat("en", { type: "conjunction" });

/** `by`'s names, once each in its order; null where it names none. */
export function sourceWords(by: readonly (string | null | undefined)[]): string | null {
  const who = [...new Set(by.filter((one) => !!one))].map((one) => named(one!));
  return who.length ? AND.format(who) : null;
}

/** Why a linked provider's `row` answers nothing now, switched off or unseated; null where it answers. */
function idle(row: Schemas["SourceCoverage"], link: LinkNode | undefined): string | null {
  if (link?.data?.[row.provider]?.enabled === false) return "Off in Connections";
  return row.unseated ? said(row.unseated) : null;
}

/** Why a linked provider's `row` cannot serve `product` now; null where it can. */
function whyNot(row: Schemas["SourceCoverage"], product: string, link: LinkNode | undefined): string | null {
  const why = idle(row, link);
  if (why) return why;
  const held = link?.data?.[row.provider];
  // The coverage row names the option whether or not it is on.
  const option = row.with_option[product];
  if (option && !held?.options?.some((one) => one.on && option === `with ${one.label} on`)) return `Only ${option}`;
  return (row.grant?.products[product] ?? row.grant?.access) === "refused" ? "Not on your plan" : null;
}

/** The class a chain's coverage row is of, by its underlying's. */
const CHAINED: Record<string, string> = { equity: "option", index: "option", future: "future_option" };

type Server = { id: string; linked: boolean; why: string | null; part: string | null };

/** Each provider that serves `product` of a `cls` item (of any, with none), in the coverage's order; `why` a linked one cannot now, and
 *  the `part` one that serves less than the whole has. */
function servers(coverage: Schemas["Coverage"], link: LinkNode | undefined, product: string, cls: string | null): Server[] {
  const off = turnedOff(link);
  if (product === UNRANKED)
    return (coverage.economic?.serves ?? []).map(({ provider, linked, calendar }) => {
      const row = coverage.data.find((one) => one.provider === provider);
      return { id: provider, linked: off.has(provider) || linked, why: row ? idle(row, link) : null, part: calendar ? null : "Headline values, no calendar" };
    });
  const of = cls && product === "chains" ? (CHAINED[cls] ?? cls) : cls;
  const rows = coverage.data.filter((row) => (of === null || row.class === of) && [row.reads.history, row.reads.live, row.reads.realtime].some((words) => words.includes(product)));
  return [...Map.groupBy(rows, (row) => row.provider)].map(([id, on]) => {
    const whys = on.map((row) => whyNot(row, product, link));
    return { id, linked: off.has(id) || on.some((row) => row.linked), why: whys.includes(null) ? null : whys[0]!, part: null };
  });
}

/** Whether the kernel took the act; its refusal goes on the host's note. */
function took(answer: { status: number; body: unknown }): boolean {
  if (answer.status !== 200) sayRefused(answer.body);
  return answer.status === 200;
}

/** Pins the pane to `provider`; null is Auto. */
async function pinTo({ deskId, paneId }: PaneSource, provider: string | null): Promise<void> {
  const row = fieldPatch(`desk/${deskId}/layout`, "panes", (was) => (was as { paneId: number }[]).map((pane) => (pane.paneId === paneId ? { ...pane, provider: provider ?? undefined } : pane)));
  // A chart reads its pin off its view.
  const view = fieldPatch(`desk/${deskId}/chart/${paneId}/view`, "pin", () => provider);
  took(await act(`desk/${deskId}/chart/${paneId}/set_provider`, { pane_id: paneId, provider }, [row, view]));
}

/** Sets the order `product`'s unpinned reads try, in every class; empty is the kernel's own. */
async function rank(product: string, value: string[]): Promise<void> {
  if (took(await verb("link/prefer", { kind: "data", product, value }))) await rereadRanked(product);
}

/** Opens a provider's link sheet, or Connections where it has no form or is linked and off. */
function useDoor(): { off: ReadonlySet<string>; open: (provider: string) => void } {
  const off = turnedOff(useNode("link").data);
  const forms = useNode("link/forms").data?.forms;
  const open = (provider: string) => {
    const form = linkForm(provider, off, forms);
    if (form) bound.openLink?.(form);
    else bound.openView?.("connections");
  };
  return { off, open };
}

function Row({ value, eid, note, disabled, children }: { value: string; eid: string; note: string | null; disabled?: boolean; children: ReactNode }) {
  return (
    <Menu.RadioItem className="tb-item tb-item--check" value={value} disabled={disabled} closeOnClick data-eid={eid} data-tip={disabled ? (note ?? undefined) : undefined}>
      <Menu.RadioItemIndicator className="tb-check" keepMounted>
        <Check size={16} strokeWidth={1.75} aria-hidden />
      </Menu.RadioItemIndicator>
      <span>{children}</span>
      {note && <span className="source-note">{note}</span>}
    </Menu.RadioItem>
  );
}

/** The open list: its reads are asked for by its mount. */
function Sources({ eid, product, item, now, at }: { eid: string; product: string; item: string | null; now: string | null; at: PaneSource | null }) {
  const coverage = useNode("data/coverage");
  const link = useNode("link").data;
  const door = useDoor();
  const all = coverage.data ? servers(coverage.data, link, product, item && classOf(item)) : [];
  const linked = all.filter((one) => one.linked);
  const unlinked = all.filter((one) => !one.linked);
  const ranked = link?.prefer.products?.[product] ?? [];
  // A ranking may name an account's handle for its brokerage.
  const lead = link?.accounts.find((row) => row.id === ranked[0])?.brokerage ?? ranked[0] ?? null;
  const picked = at ? at.provider : lead;
  const first = (provider: string) => rank(product, [provider, ...ranked.filter((one) => one !== provider)]);
  const pick = (next: string) => {
    const provider = next === AUTO ? null : next;
    if (provider === picked) return;
    void (at ? pinTo(at, provider) : provider === null ? rank(product, []) : first(provider));
  };
  return (
    <>
      <Menu.Group>
        {!at && (
          <Menu.GroupLabel className="tb-cap" data-eid={`${eid}.scope`}>
            For {productWord(product)} in every pane on Auto
          </Menu.GroupLabel>
        )}
        <Menu.RadioGroup value={picked ?? AUTO} onValueChange={pick}>
          <Row value={AUTO} eid={`${eid}.auto`} note={picked === null ? now : null}>
            Auto
          </Row>
          {linked.map((one) => (
            <Row key={one.id} value={one.id} eid={`${eid}.pick.${one.id}`} note={one.why ?? one.part} disabled={one.why !== null}>
              {named(one.id)}
            </Row>
          ))}
        </Menu.RadioGroup>
      </Menu.Group>
      {!coverage.data && (
        <p className="tb-cap" role="status" data-eid={`${eid}.pending`}>
          {coverage.error ? `Could not read the providers: ${coverage.error.message}` : "Reading providers"}
        </p>
      )}
      {unlinked.length > 0 && (
        <Menu.Group>
          <Menu.GroupLabel className="tb-cap">Not linked</Menu.GroupLabel>
          {unlinked.map((one) => (
            <Menu.Item key={one.id} className="tb-item" data-eid={`${eid}.link.${one.id}`} aria-label={[`Link ${named(one.id)}`, one.part].filter(Boolean).join(", ")} onClick={() => door.open(one.id)}>
              <span className="tb-check" data-unchecked="" />
              <span>{named(one.id)}</span>
              <span className="source-note">{one.part ? `${one.part} · Link` : "Link"}</span>
            </Menu.Item>
          ))}
        </Menu.Group>
      )}
      {at?.provider && product !== UNRANKED && lead !== at.provider && linked.some((one) => one.id === at.provider) && (
        <>
          <Menu.Separator className="tb-sep" />
          <Menu.Item className="tb-item" data-eid={`${eid}.all`} onClick={() => void first(at.provider!)}>
            Use {named(at.provider)} for {productWord(product)} everywhere
          </Menu.Item>
        </>
      )}
    </>
  );
}

export type SourceMarkProps = {
  eid: string;
  /** The product the pane reads (`chains`, `depth`), whose providers may be picked. */
  product: string;
  /** The instrument it is read of, for its class; absent where the read names none. */
  item?: string | null;
  /** Each provider the kernel says served it, and `TAJI`. */
  by: readonly (string | null | undefined)[];
  delay?: Delay | null;
  /** Words alone, where it sits inside another control's target. */
  plain?: true;
};

export default function SourceMark({ eid, product, item = null, by, delay, plain }: SourceMarkProps) {
  useProviders();
  const placed = useContext(PaneSource);
  const at = placed?.product === product ? placed : null;
  const pin = pinOn(placed, product);
  const served = [...by, delay?.provider];
  const words = sourceWords(served) ?? (pin && named(pin));
  const pinned = pin !== null && !served.some((one) => one && one !== TAJI && one !== pin);
  if (words === null && !delay) return null;
  const drawn = (
    <>
      {pinned && <Pin className="source-pin" size={12} strokeWidth={2} aria-hidden />}
      {words}
      {delay && <DelayedChip eid={`${eid}.delay`} delay={delay} />}
    </>
  );
  if (via || plain || (!at && product === UNRANKED))
    return (
      <span className="source-mark" data-eid={eid}>
        {drawn}
      </span>
    );
  const label = [words, delay && delayedWords(delay), "source", pinned && "pinned"].filter(Boolean).join(", ");
  return (
    <Menu.Root>
      <Menu.Trigger nativeButton={false} render={<span className="source-mark" aria-label={label} data-eid={eid} />}>
        {drawn}
      </Menu.Trigger>
      <MenuPop className="source-list" data-eid={`${eid}.list`}>
        <Sources eid={eid} product={product} item={item} now={sourceWords([...by.filter((one) => one !== TAJI), delay?.provider])} at={at} />
      </MenuPop>
    </Menu.Root>
  );
}

/** A pin whose provider holds no link here, or is off: said, with the way back to it. */
function Unlinked({ provider }: { provider: string }) {
  const { off, open } = useDoor();
  const name = named(provider);
  return (
    <>
      <span>{off.has(provider) ? `${name} is off` : `${name} is not linked`}</span>
      <Act eid="pane.source.link" onClick={() => open(provider)}>
        {off.has(provider) ? `Turn on ${name}` : `Link ${name}`}
      </Act>
    </>
  );
}

/** Over a pane whose pinned read was refused with `error`, beside the refusal the pane draws: the way back to Auto. Nothing where the
 *  pane has no pin or the ask itself was bad, which Auto would refuse too; a pane of `any` product says its pin whatever its reads answer. */
export function SourceRefused({ error }: { error: unknown }) {
  const at = useContext(PaneSource);
  useProviders();
  if (!at?.provider || (at.product !== "any" && (!(error instanceof Refused) || error.status === 400))) return null;
  const unlinked = (refusalOf(error) as { error?: unknown } | null)?.error === "not_linked";
  return (
    <p className="pane-state source-refused" role="status" data-eid="pane.source.refused">
      {unlinked ? <Unlinked provider={at.provider} /> : <span>Pinned to {named(at.provider)}</span>}
      <Act className="source-auto" eid="pane.source.auto" onClick={() => void pinTo(at, null)}>
        Use Auto
      </Act>
    </p>
  );
}
