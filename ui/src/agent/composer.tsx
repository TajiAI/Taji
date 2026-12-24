// The composer's layer under `<Chat>` (`Chat.tsx`): `@` mentions of the desk's things, `/` commands, images (pasted,
// dropped, picked, or the focused chart), the queue of questions waiting for the running turn's end, and the `+` menu
// and the pickers of the row under its box. The kit's slots mount once, so each part reads what it draws from a context `ComposerLayer` provides,
// which any composer under `<Chat>` draws from.
import { Menu } from "@base-ui/react/menu";
import { Popover } from "@base-ui/react/popover";
import { ComposerPrimitive, SimpleImageAttachmentAdapter, useAui, useAuiState, type Attachment, type CompleteAttachment, type DirectiveFormatter, type TriggerAdapter, type TriggerItem } from "@assistant-ui/react";
import { Camera, ChevronRight, LayoutGrid, Link2, Paperclip, Plus, Reply, X, Zap } from "lucide-react";
import { createContext, Fragment, memo, useCallback, useContext, useEffect, useMemo, useRef, useState, type KeyboardEvent, type PropsWithChildren } from "react";
import { ComposerAttachments } from "@/components/assistant-ui/elements/attachment.aui";
import { MessageQueue } from "@/components/assistant-ui/elements/message-queue";
import Float from "@taji/kit/ui/Float";
import { MenuPop, PopoverTrigger } from "@taji/kit/ui/Pop";
import { useLayer } from "@taji/kit/ui/Sheet";
import { symbolsWord, textOf } from "@taji/kit/state/item";
import type { LayoutNode } from "@taji/kit/shell/layout";
import { intervalWord } from "@taji/kit/chart/interval";
import { getProduct, items as slotItems, read, sayRefused, searchQuery, setSymbol, useNode, type Item, type LinkNode, type Pane } from "@taji/plugin";
import { openView, send } from "@taji/plugin/window";
import { bindShell, panes, useRegistry } from "@taji/plugin/host";
import { said as sentence } from "@taji/kit/trade/refusal";
import { letterOf, mac } from "@taji/kit/shell/keymap";
import type { LayoutRow } from "@taji/kit/shell/layout";
import { sectionsOf } from "../shell/Gallery";
import { addKind, focusedChartOf, headTool, showKind } from "../shell/layout";
import { shooting } from "../shell/capture";
import type { PluginRow } from "../shell/installed";
import { pickLayout } from "../shell/LayoutTabs";
import { VoiceLayer, VoiceNotice, VoiceToggle } from "./VoiceLayer";
import VoiceCard from "./VoiceCard";
import { VoiceBar, VoiceDock } from "./VoiceBar";
import { tokens, type Command, type Option, type Picture, type Queued, type Usage } from "./transcript";
import { MODEL_OPTIONS, ModelPicker, ModePicker, modeRows, nextMode, type Config, type Sets } from "./Options";
import type { ChatState, Chip, Offer } from "./Chat";
import { chatsOf, type Chat } from "./chats";
import FlowCard from "./FlowCard";
import { useConnectedApp } from "../connections/apps";
import { askAgentApps } from "../shell/asked";
import BrokeragePick from "../connections/BrokeragePick";

/** The kernel's cap on a question's mentions; `Chat.tsx` holds their sizes'. */
export const MENTIONS_MAX = 5;
/** The kernel's cap on their texts together. */
const MENTIONS_TOTAL = 64 * 1024;
/** The kernel's caps on a question's images (`agent.rs`): six, each 5 MiB, 10 MiB together, of these types. */
export const IMAGE_TYPES = ["image/png", "image/jpeg", "image/gif", "image/webp"];
const IMAGES_MAX = 6;
const IMAGE_MAX = 5 * 1024 * 1024;
const IMAGES_TOTAL = 10 * 1024 * 1024;

/** assistant-ui's image adapter, held to the types the kernel takes: a picked or pasted file becomes a data URL at Send. */
export class Pictures extends SimpleImageAttachmentAdapter {
  override accept = IMAGE_TYPES.join(",");
}

/** Why the composer cannot send the images it holds, in the user's words; null when it can (an image may go alone).
 *  `none` is why the agent takes no image at all, when it takes none. */
export function refusal(attachments: readonly Pick<Attachment, "file">[], none: string | null = null): string | null {
  if (attachments.length && none) return none;
  if (attachments.length > IMAGES_MAX) return `A question carries at most ${IMAGES_MAX} images`;
  const sizes = attachments.map((one) => one.file?.size ?? 0);
  if (sizes.some((size) => size > IMAGE_MAX)) return "An image is over 5 MB, the agent's limit";
  if (sizes.reduce((sum, size) => sum + size, 0) > IMAGES_TOTAL) return "The images are over 10 MB together";
  return null;
}

/** A data URL as the wire carries an image; none for any other URL. */
export function fromDataUrl(src: string): Picture[] {
  const parsed = /^data:([^;,]+);base64,(.*)$/.exec(src);
  return parsed ? [{ mimeType: parsed[1]!, data: parsed[2]! }] : [];
}

/** An image as the wire carries it, as the file the composer attaches. */
export const toFile = (picture: Picture, n: number): File =>
  new File([Uint8Array.from(atob(picture.data), (c) => c.charCodeAt(0))], `Image ${n + 1}`, { type: picture.mimeType });

/** A sent message's images as the wire carries them, off the data URLs the adapter made. */
export const picturesOf = (attachments: readonly CompleteAttachment[] | undefined): Picture[] =>
  (attachments ?? []).flatMap((one) => one.content.flatMap((part) => (part.type === "image" ? fromDataUrl(part.image) : [])));

/** Taji's own commands, done in the window without a turn, each where the agent's list lacks its name. */
export type Own = "clear" | "model" | "fast" | "plan";
const OWN: { name: Own; description: string }[] = [
  { name: "clear", description: "Start a new chat" },
  { name: "model", description: "Pick the model and its effort" },
  { name: "fast", description: "Turn fast mode on or off" },
  { name: "plan", description: "Switch to Plan mode" },
];

/** The config option `/fast` toggles: the model's fast switch, where the agent offers one. */
const fastOf = (config: Config) => config.find((one) => MODEL_OPTIONS.includes(one.category ?? "") && one.id.startsWith("fast"));
/** The sets `/fast` and `/plan` take; null where the agent offers no such option. */
export function ownSets(name: "fast" | "plan", config: Config): Sets | null {
  if (name === "plan") return modeRows(config).rows.find((row) => row.value === "plan")?.sets ?? null;
  const fast = fastOf(config);
  if (!fast) return null;
  if (fast.type === "boolean") return [[fast.id, fast.currentValue !== true]];
  const other = fast.options?.find((one) => one.value !== fast.currentValue);
  return other ? [[fast.id, other.value]] : null;
}

/** Taji's window commands, run in the window as its own controls would: no agent starts and no transcript line is written. */
const WINDOW = [
  { word: "open", hint: "pane", description: "Open a pane as a popup" },
  { word: "split", hint: "pane", description: "Add a pane to the canvas" },
  { word: "layout", hint: "name", description: "Switch to a layout" },
  { word: "symbol", hint: "ticker", description: "Set the focused chart's symbol" },
  { word: "alert", hint: null, description: "Create an alert on the focused chart" },
];

/** A plugin's `/` word: its `composer.command@1` item, with its plugin's name. */
export type PluginWord = { id: string; word: string; plugin: string; label: string; hint?: string };

/** Each `composer.command@1` item as its word (`id` is `<plugin>.<word>`) and its plugin's name. */
export function pluginWords(rows: PluginRow[] | undefined, commands: Extract<Item, { slot: "composer.command@1" }>[]): PluginWord[] {
  return commands.map((one) => {
    const [owner = "", ...word] = one.id.split(".");
    return { id: one.id, word: word.join("."), plugin: rows?.find((row) => row.id === owner)?.ui?.name ?? owner, label: one.label, hint: one.hint };
  });
}

/** `/`'s rows in three groups, Window, Plugins, then the agent's own by name: the agent's commands, and Taji's where the agent lacks the name and the chat offers what it sets. */
export function slashItems(commands: Command[], config: Config, plugins: PluginWord[] = []): TriggerItem[] {
  const names = new Set(commands.map((one) => one.name));
  const offered = (name: Own) => name === "clear" || (name === "model" ? config.some((one) => one.category === "model") : ownSets(name, config) !== null);
  return [
    ...WINDOW.map((one) => ({ id: `window:${one.word}`, type: "window", label: one.word, description: one.description, metadata: { group: "Window", hint: one.hint, arg: one.hint !== null } })),
    ...plugins.map((one) => ({ id: `plugin:${one.id}`, type: "plugin", label: one.word, description: `${one.hint ?? one.label} · ${one.plugin}`, metadata: { group: "Plugins", hint: null, arg: one.hint !== undefined, item: one.id } })),
    ...[
      ...commands.map((one) => ({ id: `agent:${one.name}`, type: "agent", label: one.name, description: one.description, metadata: { group: "Agent", hint: one.input?.hint ?? null } })),
      ...OWN.filter((one) => !names.has(one.name) && offered(one.name)).map((one) => ({ id: `taji:${one.name}`, type: "taji", label: one.name, description: one.description, metadata: { group: "Agent", hint: null } })),
    ].sort((a, b) => a.label.localeCompare(b.label)),
  ];
}

/** The panes `/open` and `/split` complete over: those the gallery lists whose label or kind holds `query`, each with its icon and, for an installed plugin's, the plugin's name. */
export function paneRows(command: "open" | "split", query: string, all: Pane[], rows: PluginRow[] | undefined): TriggerItem[] {
  const words = query.trim().toLowerCase();
  return sectionsOf(all, rows).flatMap((section) =>
    section.panes
      .filter((pane) => `${pane.label} ${pane.kind}`.toLowerCase().includes(words))
      .map((pane) => ({ id: `pane:${command}:${pane.kind}`, type: "pane", label: pane.label, description: section.id === "taji" ? "" : section.name, metadata: { group: "Window", hint: null, command, kind: pane.kind } })),
  );
}

/** A Window or Plugins command read off a sent line: a window word, or a plugin's item by its id, with what follows the word. */
export type Run = { word: string; arg: string } | { plugin: string; arg: string };

/** The Window or Plugins command `words` runs (`/<word> <arg>`), or null for any other text, which goes to the agent. A word two plugins share
 *  runs the row the user `prefer`red, else the first. */
export function commandOf(words: string, rows: TriggerItem[], prefer: string | null = null): Run | null {
  const match = /^\/(\S+)(?:\s+([\s\S]*))?$/.exec(words.trim());
  if (!match) return null;
  const word = match[1]!.toLowerCase();
  const same = rows.filter((one) => (one.type === "window" || one.type === "plugin") && one.label.toLowerCase() === word);
  const one = same.find((row) => row.id === prefer) ?? same[0];
  const arg = (match[2] ?? "").trim();
  if (!one) return null;
  return one.type === "plugin" ? { plugin: (one.metadata as { item: string }).item, arg } : { word, arg };
}

/** What a command runs on: the open desk, its focused chart's node, the desk's layout, and the show of the conversation. */
export type At = { deskId: string | null; chart: string | null; layout: LayoutNode | undefined; show: () => void };

/** Runs a Window or Plugins command as the window's own control would. Null when it ran; else its refusal, in the kernel's words where the kernel refused. */
export async function perform(command: Run, at: At): Promise<string | null> {
  const { deskId, chart, layout } = at;
  if ("plugin" in command) {
    const one = slotItems("composer.command@1").find((item) => item.id === command.plugin);
    if (!one) return `${command.plugin} is no longer installed`;
    await one.run(command.arg, { deskId, chart });
    return null;
  }
  const { word, arg } = command;
  if (word === "alert") {
    // ⌥A's own act: the focused chart's head, where its Alert opens the Create alert dialog.
    const tool = headTool(chart, "alert");
    if (!tool) return "No chart to set an alert on";
    tool.click();
    return null;
  }
  if (!deskId) return "No desk is open";
  if (word === "open" || word === "split") {
    if (!arg) return `/${word} takes a pane`;
    const want = arg.toLowerCase();
    const all = panes();
    const kind = (all.find((one) => one.kind === want) ?? all.find((one) => one.label.toLowerCase() === want) ?? all.find((one) => one.label.toLowerCase().startsWith(want)))?.kind ?? want;
    if (word === "open" && kind === "agent") return void at.show(), null;
    return word === "open" ? showKind(deskId, kind, layout) : addKind(deskId, kind);
  }
  if (word === "layout") {
    const rows = (await read(`desk/${deskId}/layouts`)) as LayoutRow[];
    const want = arg.toLowerCase();
    const one = want ? (rows.find((row) => row.name.toLowerCase() === want) ?? rows.find((row) => row.name.toLowerCase().startsWith(want))) : undefined;
    return one ? pickLayout(deskId, one.id) : `${arg ? `No layout is named "${arg}". This desk has` : "/layout takes a name:"} ${rows.map((row) => row.name).join(", ")}.`;
  }
  if (!chart) return "No chart on this desk";
  if (!arg) return "/symbol takes a ticker";
  const found = await getProduct<{ rows?: { item?: string | null }[] }>("search", searchQuery(arg));
  const item = found.rows?.find((row) => row.item)?.item;
  if (!item) return `No symbol matches "${arg}".`;
  const answer = await send(setSymbol(chart, item), { worded: true });
  return answer.status === 200 ? null : sentence(answer.body);
}

/** The text a command runs by: `/name`; Codex's skills (`$name`) go as their own name; a pane's row completes `/open <kind>`. */
export const commandText = (name: string) => (name.startsWith("$") ? name : `/${name}`);
const formatter: DirectiveFormatter = {
  serialize: (item) => (item.type === "pane" ? `/${(item.metadata as { command: string }).command} ${(item.metadata as { kind: string }).kind}` : commandText(item.label)),
  parse: (text) => [{ kind: "text", text }],
};
/** `/` opens only at the composer's start, as Claude Code's and Codex's do; `/open ` and `/split ` stay open to complete a pane. */
const atStart = (text: string, char: string, cursor: number) => {
  const typed = text.slice(0, cursor);
  return text.startsWith(char) && (!/\s/.test(typed) || /^\/(open|split)\s/.test(typed)) ? { query: text.slice(char.length, cursor), offset: 0, endOffset: cursor } : null;
};

/** `refusal`: why the last Window or Plugins command did not run, in the kernel's words, until the next edit. */
export const Slash = createContext<{ adapter: TriggerAdapter; run: (item: TriggerItem) => void; refusal: string | null; clear: () => void }>({ adapter: { categories: () => [], categoryItems: () => [] }, run: () => {}, refusal: null, clear: () => {} });

/** A popup over the composer, in the top layer and anchored to the composer (`agent.css`): the plate's and the panel's clip
 *  of their content cannot cut it. Closed, the kit mounts the Float bare to hold its behavior: it stays hidden, as a popover is. */
const over = { popover: "manual" as const, ref: (el: HTMLElement | null) => void (el?.dataset.state === "open" && el.togglePopover(true)) };

/** The refusal of a Window or Plugins command, one line above the composer's box; typing in the composer clears it. */
function Refusal() {
  const { refusal, clear } = useContext(Slash);
  const line = useCallback(
    (shown: HTMLParagraphElement | null) => {
      const form = shown?.closest("form");
      form?.addEventListener("input", clear);
      return () => form?.removeEventListener("input", clear);
    },
    [clear],
  );
  return refusal ? (
    <p ref={line} className="cp-refusal" data-eid="agent.refusal">
      {refusal}
    </p>
  ) : null;
}

/** The kit moves a popup's highlight without scrolling: keep the highlighted row in view as the arrows move it, with
 *  its group's name when it is the group's first. */
export const follow = (list: HTMLElement | null) => {
  if (!list) return;
  const seen = new MutationObserver(() => {
    const row = list.querySelector("[data-highlighted]");
    const head = row?.previousElementSibling;
    (head?.tagName === "P" ? head : row)?.scrollIntoView({ block: "nearest" });
  });
  seen.observe(list, { subtree: true, attributeFilter: ["data-highlighted"] });
  return () => seen.disconnect();
};

type Meta = { group: string; hint: string | null; kind?: string };
const eidOf = (item: TriggerItem) => (item.type === "pane" || item.type === "plugin" ? item.id.replace(/:/g, ".") : item.label);

/** `/`'s popup over the composer, in `@`'s look: each group under its name, a grid of each command with its input hint, then its description. */
export function SlashPopup() {
  const { adapter, run } = useContext(Slash);
  return (
    <ComposerPrimitive.TriggerPopover asChild char="/" matcher={atStart} adapter={adapter} className="cp-mentions" data-eid="agent.slash" aria-label="Commands">
      <Float {...over}>
        <ComposerPrimitive.TriggerPopover.Action formatter={formatter} onExecute={run} />
        <ComposerPrimitive.TriggerPopoverItems>
          {(items) =>
            items.length === 0 ? (
              <p className="cp-why">No command matches.</p>
            ) : (
              <div className="cp-commands" ref={follow}>
                {items.map((item, index) => {
                  const { group, hint, kind } = item.metadata as unknown as Meta;
                  const Icon = item.type === "pane" ? panes().find((one) => one.kind === kind)?.Icon : undefined;
                  return (
                    <Fragment key={item.id}>
                      {group !== (items[index - 1]?.metadata as unknown as Meta | undefined)?.group && (
                        <p className="cp-why tw:col-span-full" data-eid={`agent.slash.group.${group}`}>
                          {group}
                        </p>
                      )}
                      <ComposerPrimitive.TriggerPopoverItem item={item} index={index} className="cp-mention cp-command" data-eid={`agent.slash.${eidOf(item)}`}>
                        <span className="cp-command-name">
                          {Icon && (
                            <span className="tw:inline-grid tw:size-4 tw:shrink-0 tw:place-items-center tw:self-center tw:text-muted-foreground tw:[&>svg]:size-4" aria-hidden="true">
                              <Icon />
                            </span>
                          )}
                          <b>{Icon ? item.label : commandText(item.label)}</b>
                          {hint && <i>{hint}</i>}
                        </span>
                        <span>{item.description}</span>
                      </ComposerPrimitive.TriggerPopoverItem>
                    </Fragment>
                  );
                })}
              </div>
            )
          }
        </ComposerPrimitive.TriggerPopoverItems>
      </Float>
    </ComposerPrimitive.TriggerPopover>
  );
}

/** The chart's capture, or why it cannot take one; `refused` why the agent takes no images, which turns Attach images off. */
export const Attach = createContext<{ camera: (() => void) | null; why: string; refused: string | null }>({ camera: null, why: "", refused: null });

/** The left end of the row under the composer's box: `+`, whose menu attaches images from a file picker or the focused
 *  chart, then hands focus to the field. The picker's input outlives the menu, which closes on the press that opens it. */
export function AttachActs() {
  const { camera, why, refused } = useContext(Attach);
  const aui = useAui();
  const files = useRef<HTMLInputElement>(null);
  return (
    <Menu.Root>
      <Menu.Trigger className="select icon" aria-label="Attach" data-tip="Attach" data-eid="agent.add">
        <Plus size={16} strokeWidth={1.75} aria-hidden="true" />
      </Menu.Trigger>
      <input
        ref={files}
        type="file"
        hidden
        multiple
        accept={IMAGE_TYPES.join(",")}
        onChange={(event) => {
          for (const file of event.target.files ?? []) void aui.composer.addAttachment(file);
          event.target.value = "";
        }}
      />
      <MenuPop side="top" className="cp-add" data-eid="agent.add.menu" finalFocus={() => drawnComposer("field")}>
        <Menu.Item className="tb-item" disabled={refused !== null} data-tip={refused ?? undefined} data-eid="agent.attach" onClick={() => files.current?.click()}>
          <Paperclip size={16} strokeWidth={1.75} aria-hidden="true" />
          Attach images
        </Menu.Item>
        <Menu.Item className="tb-item" disabled={!camera} data-tip={camera ? undefined : why} data-eid="agent.camera" onClick={() => camera?.()}>
          <Camera size={16} strokeWidth={1.75} aria-hidden="true" />
          Attach the chart
        </Menu.Item>
      </MenuPop>
    </Menu.Root>
  );
}

/** The kernel's queue, and its remove. */
export const Waiting = createContext<{ queue: Queued[]; remove: (id: string) => void }>({ queue: [], remove: () => {} });

/** The questions waiting for the turn's end, in the composer's box over its chips: one row each, the kit's message queue. */
export function QueueRows() {
  const { queue, remove } = useContext(Waiting);
  if (!queue.length) return null;
  return <MessageQueue className="cp-queue" data-eid="agent.queue" queued={queue.map((one) => ({ id: one.id, text: one.text || (one.images?.length === 1 ? "An image" : `${one.images?.length ?? 0} images`), pending: one.pending }))} onCancel={remove} />;
}

/** Stop pressed, and the turn not ended yet: the composer's Stop says so until it has. */
const Stopping = createContext(false);
export const useStopping = () => useContext(Stopping);

/** Prefix a reply's quote as a markdown blockquote above the user's message. */
export function quoted(body: string, quote?: { text: string } | null): string {
  const snippet = quote?.text;
  if (!snippet) return body;
  const block = snippet
    .replace(/\r\n/g, "\n")
    .split("\n")
    .map((line) => `> ${line}`)
    .join("\n");
  return body ? `${block}\n\n${body}` : block;
}

/** A sent reply split back into its quote and body, `quoted`'s inverse; `quote` is null for text that opens with none. */
export function unquoted(text: string): { quote: string | null; body: string } {
  const match = /^((?:> .*\n)+)\n([\s\S]+)$/.exec(text);
  if (!match) return { quote: null, body: text };
  const quote = match[1]!.trimEnd().split("\n").map((line) => line.slice(2)).join("\n");
  return { quote, body: match[2]! };
}

/** The composer on screen, the conversation's or the window's: one is drawn at a time, any other inert. Its `field` is
 *  the input, its `model` the model picker. */
export function drawnComposer(part: "field" | "model"): HTMLElement | null {
  const inside = part === "field" ? "textarea" : '[data-eid="agent.model"]';
  return [...document.querySelectorAll<HTMLElement>(`[data-slot="aui_composer-shell"] ${inside}`)].find((one) => !one.closest("[inert]")) ?? null;
}

/** Past this share of the context the ring turns: the agent will soon compact or refuse. */
const NEAR_FULL = 0.85;

/** The share of the context window used, as Zed's ring; hovering or pressing it opens the numbers. */
function Ring({ usage }: { usage: Usage }) {
  const share = Math.min(1, usage.used / usage.size);
  const pct = `${Math.round(share * 100)}%`;
  const r = 7;
  const around = 2 * Math.PI * r;
  return (
    <Popover.Root>
      <PopoverTrigger className="cp-ring" data-eid="agent.usage" data-near={share >= NEAR_FULL} aria-label={`Context ${pct} used`} openOnHover delay={150}>
        <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
          <circle className="cp-ring-track" cx="8" cy="8" r={r} />
          <circle className="cp-ring-fill" cx="8" cy="8" r={r} strokeDasharray={`${share * around} ${around}`} transform="rotate(-90 8 8)" />
        </svg>
      </PopoverTrigger>
      <Popover.Portal container={useLayer()}>
        <Popover.Positioner className="presets-layer" side="top" align="end" sideOffset={6}>
          <Popover.Popup className="cp-usage" render={(props) => <Float {...props} />} data-eid="agent.usage.card">
            <p className="cp-usage-k">Context</p>
            <p className="num">
              {pct} <span className="cp-usage-sep">·</span> {tokens(usage.used)} <span className="cp-usage-sep">/</span> <span className="cp-usage-k">{tokens(usage.size)}</span>
            </p>
            {usage.cost && (
              <p className="num">
                {usage.cost.amount.toFixed(usage.cost.amount < 0.01 ? 4 : 2)} {usage.cost.currency} <span className="cp-usage-k">this chat, as the agent prices it</span>
              </p>
            )}
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}

const KINDS: Record<string, string> = { chart: "Chart", symbol: "Symbol" };

/** The desk's charts (each pane's symbol and interval), watchlist symbols, as `@`'s rows. */
export function mentionables(
  desk: string,
  layout: LayoutNode | undefined,
  watchlist: { rows: { symbol: string; class: string; section?: string }[] } | undefined,
): TriggerItem[] {
  const row = (type: string, id: string, label: string, description: string, path: string): TriggerItem => ({ id: `${type}:${id}`, type, label, description, metadata: { path } });
  return [
    ...(layout?.panes ?? []).filter((pane) => pane.kind === "chart" && pane.symbol).map((pane) => row("chart", String(pane.paneId), textOf(pane.symbol!), pane.timeframe ? `${intervalWord(pane.timeframe)} chart` : "Chart", `desk/${desk}/chart/${pane.paneId}/view`)),
    ...(watchlist?.rows ?? []).filter((one) => !("section" in one)).map((one) => row("symbol", one.symbol, textOf(one.symbol), "Watchlist", `get/details?${symbolsWord(one.symbol)}`)),
  ];
}

/** What the right end of the row under the composer's box draws. */
const Beside = createContext<{ config: Config; onSet: (sets: Sets) => void; usage: Usage | null }>({ config: [], onSet: () => {}, usage: null });

/** The model picker, the mode picker, then the context ring once the agent reports usage. */
export function ComposerBeside() {
  const { config, onSet, usage } = useContext(Beside);
  return (
    <>
      <ModelPicker config={config} onSet={onSet} />
      <ModePicker config={config} onSet={onSet} />
      {usage && <Ring usage={usage} />}
    </>
  );
}

/** In an empty chat, the playbooks the chart's symbol or a pointed signal fills, and their run. */
const Offered = createContext<{ offers: Offer[]; run: (offer: Offer) => Promise<boolean>; reading: string | null }>({ offers: [], run: async () => false, reading: null });

/** The empty box's playbook questions on what it points at (Guide6): a pick runs it, its card opening as the desk's answer. */
function PlaybookOffers() {
  const { offers, run, reading } = useContext(Offered);
  const empty = useAuiState((s) => s.composer.isEmpty);
  // A pick's answer opens under the box: the offers stay away until the box is typed in or what they are asked on moves;
  // a refused pick opens nothing, so they come back.
  const [picked, setPicked] = useState<string | null>(null);
  const asked = JSON.stringify(offers);
  useEffect(() => void (!empty && setPicked(null)), [empty]);
  if (!empty || picked === asked || reading || !offers.length) return null;
  return (
    <ul className="cp-offers" data-eid="agent.offers" aria-label="Playbook questions">
      {offers.map((offer) => (
        <li key={offer.id}>
          <button type="button" className="cp-offer" data-eid={`agent.offer.${offer.id}`} onClick={() => (setPicked(asked), void run(offer).then((ran) => ran || setPicked(null)))}>
            {offer.question} <span className="cp-offer-on">{offer.on}</span>
          </button>
        </li>
      ))}
    </ul>
  );
}

/** A picked playbook's progress while it reads; the polite line says it too. */
function Reading() {
  const { reading } = useContext(Offered);
  return reading ? (
    <p className="cp-refusal" data-eid="agent.reading" aria-hidden="true">
      {reading}
    </p>
  ) : null;
}

/** The first prompts an empty desk offers: `agent` an agent app is connected, `broker` a non-sim account is linked. */
const Starting = createContext<{ shown: boolean; agent: boolean; broker: boolean; ask: (words: string) => void }>({ shown: false, agent: false, broker: false, ask: () => {} });

type Start = { eid: string; Icon: typeof Plus; title: string; sub: string; press?: () => void; pick?: true };

/** The box of the composer `inside` lies in. */
const boxOf = (inside: Element | null) => inside?.closest('[data-slot="aui_composer-shell"]')?.querySelector("textarea") ?? null;

/** A desk with no chats yet: three first prompts, each sent as if typed; with no agent app connected, where to connect one and where to link a brokerage. */
function Starters() {
  const { agent, broker, ask } = useContext(Starting);
  const rows: Start[] = agent
    ? [
        ...(broker ? [] : [{ eid: "broker", Icon: Link2, title: "Link my broker", sub: "Trade your real account from this chart" }]),
        { eid: "buy", Icon: Zap, title: "Paper-buy 1 SPY", sub: "Try an order. No money moves" },
        { eid: "pane", Icon: LayoutGrid, title: "Build me a pane", sub: "Anything you can describe" },
      ]
    : [
        {
          eid: "connect",
          Icon: Plus,
          title: "Connect an agent",
          sub: "It charts, builds and trades here with you",
          press: () => {
            askAgentApps();
            openView("connections");
          },
        },
        { eid: "brokerage", Icon: Link2, title: "Link a brokerage", sub: "Trade your real account from this chart", pick: true },
      ];
  // Shift+Tab in the box picks the mode, so ↑ in the empty box reaches the prompts; ↑/↓ step through them, ↓ past the last
  // and Escape return to the box, and a sent prompt leaves the keys there.
  const list = useRef<HTMLUListElement>(null);
  useEffect(() => {
    const box = boxOf(list.current);
    if (!box) return;
    const up = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "ArrowUp" || box.value !== "" || event.defaultPrevented) return;
      event.preventDefault();
      list.current?.querySelector<HTMLButtonElement>("li:last-child .cp-starter")?.focus();
    };
    box.addEventListener("keydown", up);
    return () => box.removeEventListener("keydown", up);
  }, []);
  const onKeyDown = (event: KeyboardEvent<HTMLUListElement>) => {
    const buttons = [...event.currentTarget.querySelectorAll<HTMLButtonElement>(".cp-starter")];
    const at = buttons.indexOf(event.target as HTMLButtonElement);
    if (at < 0 || !["ArrowDown", "ArrowUp", "Escape"].includes(event.key)) return;
    event.preventDefault();
    const next = event.key === "ArrowDown" ? buttons[at + 1] : event.key === "ArrowUp" ? buttons[Math.max(at - 1, 0)] : undefined;
    (next ?? boxOf(list.current))?.focus();
  };
  return (
    <ul ref={list} className="cp-starters" data-eid="agent.starters" aria-label="First prompts" onKeyDown={onKeyDown}>
      {rows.map(({ eid, Icon, title, sub, press, pick }) => {
        const button = (
          <button type="button" className="cp-starter" data-eid={`agent.starter.${eid}`} onClick={pick ? undefined : (press ?? (() => (ask(title), boxOf(list.current)?.focus())))}>
            <span className="cp-starter-icon" aria-hidden="true">
              <Icon size={16} strokeWidth={1.75} />
            </span>
            <span className="cp-starter-words">
              <b>{title}</b>
              <span>{sub}</span>
            </span>
            <ChevronRight className="cp-starter-go" size={16} strokeWidth={1.75} aria-hidden="true" />
          </button>
        );
        return <li key={eid}>{pick ? <BrokeragePick trigger={button} /> : button}</li>;
      })}
    </ul>
  );
}

/** The open chat's session, whose hand-off the link card shows. */
const Open = createContext<string | null>(null);

/** Over the composer's queue and chips: the link card of the open chat's hand-off, a run's progress, the first prompts on an empty desk or else the playbook questions, how a voice session ended, what its call said, then the waiting questions. */
export function ComposerOver() {
  const { shown } = useContext(Starting);
  const session = useContext(Open);
  return (
    <>
      <FlowCard session={session} />
      <Reading />
      {shown ? <Starters /> : <PlaybookOffers />}
      <VoiceNotice />
      <VoiceCard />
      <QueueRows />
    </>
  );
}

/** The right end of the row: the pickers and the ring, then the voice toggle last. */
export function ComposerEnd() {
  return (
    <>
      <ComposerBeside />
      <VoiceToggle />
    </>
  );
}

/** What the composer's `@` offers and has picked. */
const Mentions = createContext<{ adapter: TriggerAdapter; chips: Chip[]; add: (item: TriggerItem) => void; mention: (chip: Chip) => void; remove: (uri: string) => void }>({
  adapter: { categories: () => [], categoryItems: () => [] },
  chips: [],
  add: () => {},
  mention: () => {},
  remove: () => {},
});

const askers = new Set<() => void>();
export const onAskPrompt = (hear: () => void) => (askers.add(hear), () => void askers.delete(hear));
/** ⌘K and a pane head's Ask: the composer drawn now, shown and focused (`Prompt` hears it). */
export const askPrompt = () => {
  for (const hear of askers) hear();
};

/** Puts a chip on the desk's draft from outside the composer: once, the kernel's cap said in the composer's line. */
export const useMention = () => useContext(Mentions).mention;

/** A chip that carries its own `text`: a stock pane's, a table row's and a chart selection's paths are no routes (M3 decision 11), so Send inlines this and reads nothing. */
export const chipOf = (path: string, name: string, text: string): Chip => ({ uri: `taji://${path}`, path, name, text });

/** A plugin as the host names it on what it drafts (A3): a written one's seated `<id>@N`, an installed one's `<id>@<version>`, its bare id without a row. */
export const stampOf = (id: string, row: Pick<PluginRow, "source" | "version" | "written"> | undefined): string => {
  const version = row?.source === "written" ? row.written?.seated : row?.version;
  return version === undefined || version === null ? id : `${id}@${version}`;
};
/** Words a plugin wrote, as A5 stamps them: never Taji's. */
export const untrusted = (id: string) => `plugin; source=${id}`;

/** What an ask chip carries, typed for its face: a plugin's is stamped by the host (`{provenance, from, rows}`), Taji's own panes' is the rows alone. */
export function askKind(chip: Pick<Chip, "path" | "text">): string | undefined {
  const plugin = /^plugin\/([^/]+)\/ask\/\d+$/.exec(chip.path)?.[1];
  if (!plugin) return undefined;
  let rows: unknown;
  try {
    const held = JSON.parse(chip.text ?? "null") as unknown;
    rows = plugin === "taji" ? held : (held as { rows?: unknown } | null)?.rows;
  } catch {
    return undefined;
  }
  return Array.isArray(rows) ? `${rows.length} ${rows.length === 1 ? "row" : "rows"}` : rows !== null && typeof rows === "object" ? "row" : "value";
}

/** Fix on a framed pane's fault: the pane and the plugin as the host stamps them (A3), and the frame's words stamped as its plugin's (A5), its health
 *  holding where in its source the kernel placed them. A chip on the draft alone: the trader sends it. */
export function faultMention(desk: string, pane: { paneId: number; kind: string }, word: string, plugin: string, stamp: string, said: { message: string; stack: string }): Chip {
  const stack = said.stack.split("\n").slice(0, 4).join("\n").slice(0, 1024);
  return chipOf(
    `desk/${desk}/layout/panes/${pane.paneId}`,
    `${word} · ${stamp}`,
    JSON.stringify({ kind: pane.kind, plugin: stamp, health: `plugins/${plugin}/health`, fault: { provenance: untrusted(plugin), message: said.message, stack } }),
  );
}

/** What a pane head's Ask mentions of `pane`: a chart its view, a stock pane (`taji.*`) its kind, title and props, any other the layout;
 *  each with the written plugin version it shows (`<id>@N`), and a faulted one's sentence, so Fix needs no more words. */
export function paneMention(desk: string, pane: Pick<LayoutNode["panes"][number], "paneId" | "kind" | "symbol" | "timeframe" | "props" | "title" | "origin" | "state" | "sentence">, word: string): Chip {
  const origin = pane.origin?.name ?? null;
  const fault = pane.state === "fault" ? (pane.sentence ?? null) : null;
  const named = (name: string) => (origin ? `${name} · ${origin}` : name);
  if (pane.kind.startsWith("taji.")) return chipOf(`desk/${desk}/layout/panes/${pane.paneId}`, named(word), JSON.stringify({ kind: pane.kind, title: pane.title ?? null, props: pane.props ?? null, ...(origin && { origin }), ...(fault && { fault }) }));
  const symbol = pane.symbol ? textOf(pane.symbol) : null;
  return chipOf(pane.kind === "chart" ? `desk/${desk}/chart/${pane.paneId}/view` : `desk/${desk}/layout`, named(symbol ? `${word} · ${symbol}` : word), [word, symbol, pane.timeframe, origin, fault].filter(Boolean).join(" "));
}

/** The chart's selected objects as the kernel serves them: `ui/cursor` names the ids, each body is `chart/<pane>/objects/<id>`; none while the cursor is on another pane. */
export async function selectedObjects(desk: string, pane: number): Promise<{ id: string; kind: string; body: unknown }[]> {
  const cursor = await read("ui/cursor");
  if (!cursor.selection?.length || cursor.desk !== desk || cursor.pane !== pane) return [];
  const rows = (await read(`desk/${desk}/chart/${pane}/objects`)) as { id: string; kind: string; node: string }[];
  const chosen = rows.filter((row) => cursor.selection!.includes(row.id) && row.node.startsWith("desk/"));
  return Promise.all(chosen.map(async (row) => ({ id: row.id, kind: row.kind, body: await read(row.node) })));
}

/** A chart's selected objects as one mention: their ids, kinds and bodies. */
export const selectionMention = (desk: string, pane: number, objects: { id: string; kind: string; body: unknown }[]): Chip =>
  chipOf(`desk/${desk}/chart/${pane}/selection`, objects.length === 1 ? `Selected ${nameOf(objects[0]!)}` : `${objects.length} selected objects`, JSON.stringify(objects));

/** A drawing's name is its tool (`horizontal_ray`, a `drawing`'s `payload.tool`); any other object's, its kind. */
const nameOf = ({ kind, body }: { kind: string; body: unknown }): string => {
  const tool = (body as { primitive?: { payload?: { tool?: unknown } } } | null)?.primitive?.payload?.tool;
  return kind === "drawing" && typeof tool === "string" ? tool.replace(/_/g, " ") : kind;
};

export function MentionChip({ name, kind, onRemove }: { name: string; kind?: string; onRemove?: () => void }) {
  return (
    <span className="cp-mention-chip" data-eid="agent.mention.chip">
      {kind && <i>{kind}</i>}
      {name}
      {onRemove && (
        <button type="button" aria-label={`Remove ${name}`} onClick={onRemove}>
          <X size={12} strokeWidth={1.75} />
        </button>
      )}
    </span>
  );
}

/** The picked quote, images and mentions above the composer's input. */
export function ComposerChips() {
  const { chips, remove } = useContext(Mentions);
  const images = useAuiState((s) => s.composer.attachments.length);
  const quote = useAuiState((s) => s.composer.quote);
  if (chips.length === 0 && images === 0 && !quote) return null;
  return (
    <>
      <ComposerPrimitive.Quote className="cp-quote" data-eid="agent.quote">
        <Reply size={16} strokeWidth={1.75} aria-hidden="true" />
        <span className="cp-quote-body">
          “<ComposerPrimitive.QuoteText className="cp-quote-text" />”
        </span>
        <ComposerPrimitive.QuoteDismiss className="cp-quote-dismiss" data-eid="agent.quote.dismiss" aria-label="Remove quote" data-tip="Remove quote">
          <X size={12} strokeWidth={1.75} aria-hidden="true" />
        </ComposerPrimitive.QuoteDismiss>
      </ComposerPrimitive.Quote>
      {(chips.length > 0 || images > 0) && (
        <div className="cp-mention-chips">
          <ComposerAttachments />
          {chips.map((chip) => (
            <MentionChip key={chip.uri} name={chip.name} kind={askKind(chip)} onRemove={() => remove(chip.uri)} />
          ))}
        </div>
      )}
    </>
  );
}

/** `@`'s popup over the composer: the desk's things, filtered as typed; a pick is a chip. */
function MentionPopup() {
  const { adapter, add } = useContext(Mentions);
  return (
    <ComposerPrimitive.TriggerPopover asChild char="@" adapter={adapter} className="cp-mentions" data-eid="agent.mentions" aria-label="Mention one of the desk's things">
      <Float {...over}>
        <ComposerPrimitive.TriggerPopover.Action onExecute={add} removeOnExecute />
        <ComposerPrimitive.TriggerPopoverItems>
          {(items) =>
            items.length === 0 ? (
              <p className="cp-why">Nothing on this desk matches.</p>
            ) : (
              <div ref={follow}>
                {items.map((item, index) => (
                  <ComposerPrimitive.TriggerPopoverItem key={item.id} item={item} index={index} className="cp-mention" data-eid={`agent.mention.${item.type}`}>
                    <i>{KINDS[item.type]}</i>
                    <b>{item.label}</b>
                    <span>{item.description}</span>
                  </ComposerPrimitive.TriggerPopoverItem>
                ))}
              </div>
            )
          }
        </ComposerPrimitive.TriggerPopoverItems>
      </Float>
    </ComposerPrimitive.TriggerPopover>
  );
}

/** Over the composer: the call bar, the refusal line, and `@`'s and `/`'s popups. */
export function ComposerTriggers() {
  return (
    <>
      <VoiceBar />
      <Refusal />
      <MentionPopup />
      <SlashPopup />
    </>
  );
}

/** The composer's contexts off the desk's chat, around `<Chat>`'s children, the voice's (`VoiceLayer`) innermost. `agentPage`: this page is the Agent's
 *  own OS window, which has no chart pixels to attach. `chat` is `<Chat>`'s state, handed down because this module is `Chat.tsx`'s. */
export const ComposerLayer = memo(function ComposerLayer({ chat: state, agentPage, children }: PropsWithChildren<{ chat: ChatState; agentPage: boolean }>) {
  const { deskId, phase, chat, config, chips, setChips, mention, noImages, items, layout, choose, refusal, clearRefusal, setOptions, unqueue, runtime, offers, runOffer, reading } = state;
  const deskPath = deskId && phase.at === "live" ? `desk/${deskId}` : null;
  const watchlist = useNode<{ rows: { symbol: string; class: string; section?: string }[] }>(deskPath && `${deskPath}/watchlist`).data;

  const mentions = useMemo(() => {
    const list = deskId ? mentionables(deskId, layout, watchlist) : [];
    const adapter: TriggerAdapter = {
      categories: () => [],
      categoryItems: () => [],
      search: (query) => {
        const words = query.toLowerCase();
        return list.filter((item) => `${item.label} ${item.description ?? ""}`.toLowerCase().includes(words));
      },
    };
    return {
      adapter,
      chips,
      add: (item: TriggerItem) => {
        const path = (item.metadata as { path: string }).path;
        mention({ uri: `taji://${path}`, name: item.label, path });
      },
      mention,
      remove: (uri: string) => setChips((was) => was.filter((one) => one.uri !== uri)),
    };
  }, [deskId, layout, watchlist, chips]);

  // `@taji/plugin`'s `mention` and `ask`: a pane that brings its own words puts them on this draft, the composer shown as Ask shows it.
  // An ask's text is the draft only when the draft is empty: never over what the trader typed; its chip is numbered after the draft's own,
  // so a second ask's rows are a second chip. Over the mention cap or total it adds nothing and answers full. A plugin's chip is named and
  // stamped here off its row, whatever the frame sent: `<id>@N` (A3) and `plugin; source=<id>` (A5) around its rows.
  const plugins = useNode<PluginRow[]>("plugins").data;
  const mentioned = useRef({ mention, runtime, chips, plugins });
  mentioned.current = { mention, runtime, chips, plugins };
  useEffect(
    () =>
      bindShell({
        mention: (path, name, text) => (mentioned.current.mention(chipOf(path, name, text)), askPrompt()),
        ask(id, text, rows) {
          const { mention, runtime, chips, plugins } = mentioned.current;
          const base = `plugin/${id}/ask/`;
          const held = chips.reduce((most, chip) => (chip.path.startsWith(base) ? Math.max(most, Number(chip.path.slice(base.length)) || 0) : most), 0);
          if (rows !== null) {
            const stamp = id === "taji" ? id : stampOf(id, plugins?.find((row) => row.id === id));
            const chip = chipOf(`${base}${held + 1}`, `${stamp} · ask`, id === "taji" ? rows : `{"provenance":${JSON.stringify(untrusted(id))},"from":${JSON.stringify(stamp)},"rows":${rows}}`);
            const bytes = (words: string) => new TextEncoder().encode(words).length;
            if (chips.length >= MENTIONS_MAX) return mention(chip), "full";
            if (chips.reduce((sum, one) => sum + bytes(one.text ?? ""), bytes(chip.text!)) > MENTIONS_TOTAL) return sayRefused("The mentions are over 64 KiB together"), "full";
            mention(chip);
          }
          const composer = runtime.thread.composer;
          const drafted = !text || !composer.getState().text.trim();
          if (text && drafted) composer.setText(text);
          askPrompt();
          return drafted ? "drafted" : "kept";
        },
      }),
    [],
  );

  // A pane the `/open` and `/split` rows complete over is the gallery's: the registry, and each plugin row's name.
  useRegistry();
  const latest = useRef({ choose, unqueue, setOptions });
  latest.current = { choose, unqueue, setOptions };
  const slash = useMemo(() => {
    const adapter: TriggerAdapter = {
      categories: () => [],
      categoryItems: () => [],
      search: (query) => {
        const asked = /^(open|split)\s+(.*)$/i.exec(query);
        if (asked) return paneRows(asked[1]!.toLowerCase() as "open" | "split", asked[2]!, panes(), plugins);
        return items.filter((item) => item.label.toLowerCase().includes(query.toLowerCase()));
      },
    };
    return { adapter, run: (item: TriggerItem) => latest.current.choose(item), refusal, clear: clearRefusal };
  }, [items, plugins, refusal, clearRefusal]);

  // The focused chart pane's pixels, by the window's capture; a browser tab has none.
  const shot = (window as unknown as { taji?: { snapshot?: { png?: (rect: { x: number; y: number; width: number; height: number }) => Promise<string | null> } } }).taji?.snapshot?.png;
  const paneId = layout ? focusedChartOf(layout) : null;
  const pane = layout?.panes.find((one) => one.paneId === paneId && one.symbol);
  // The Agent's own window has no chart pixels: the pane is drawn in the main window.
  const attach = {
    why: noImages ?? (agentPage ? "Attach the chart from the main window" : shot ? "No chart on this desk to attach" : "The chart attaches in the Taji app, not in a browser"),
    refused: noImages,
    camera:
      !noImages && !agentPage && shot && pane
        ? async () => {
            const box = document.querySelector(`[data-pane-id="${pane.paneId}"]`)?.getBoundingClientRect();
            const png = box && (await shooting(() => shot({ x: Math.round(box.x), y: Math.round(box.y), width: Math.round(box.width), height: Math.round(box.height) })));
            if (!png) return;
            const name = `${textOf(pane.symbol!)}${pane.timeframe ? ` ${intervalWord(pane.timeframe)}` : ""}.png`;
            await runtime.thread.composer.addAttachment(new File([Uint8Array.from(atob(png), (c) => c.charCodeAt(0))], name, { type: "image/png" }));
          }
        : null,
  };
  const waiting = useMemo(() => ({ queue: chat.queue ?? [], remove: (id: string) => void latest.current.unqueue(id) }), [chat.queue]);
  const usage = chat.usage;
  const beside = useMemo(() => ({ config, onSet: (sets: Sets) => void latest.current.setOptions(sets), usage: usage ?? null }), [config, usage]);
  const offered = { offers, run: runOffer, reading };
  const deskChats = useNode<Chat[]>(deskId && chatsOf(deskId)).data;
  const broker = useNode<LinkNode>("link").data?.accounts.some((row) => row.brokerage !== "sim") ?? false;
  const connected = useConnectedApp();
  const starting = {
    shown: deskChats?.length === 0 && chat.empty && state.agents !== null,
    agent: connected != null,
    broker,
    // As typed and sent with Enter: a question with no chat open starts one (`Chat.tsx` `ask`).
    ask: (words: string) => {
      runtime.thread.composer.setText(words);
      runtime.thread.composer.send();
    },
  };

  return (
    <Mentions.Provider value={mentions}>
      <Slash.Provider value={slash}>
        <Attach.Provider value={attach}>
          <Waiting.Provider value={waiting}>
            <Offered.Provider value={offered}>
              <Starting.Provider value={starting}>
                <Open.Provider value={state.session}>
                  <Beside.Provider value={beside}>
                    <Stopping.Provider value={state.stopping}>
                      <VoiceLayer desk={deskId}>
                        {children}
                        <VoiceDock />
                      </VoiceLayer>
                    </Stopping.Provider>
                  </Beside.Provider>
                </Open.Provider>
              </Starting.Provider>
            </Offered.Provider>
          </Waiting.Provider>
        </Attach.Provider>
      </Slash.Provider>
    </Mentions.Provider>
  );
});

/** Zed's card keys: ⌘Y allow, ⌘⌥Y always, ⌘⌥Z reject (Ctrl off a Mac), by the letter the layout puts on the key
 *  (`letterOf`), never its QWERTY place: on QWERTZ that place is Z, the undo key. A letter only guessed is declined, and
 *  off a Mac Ctrl+Y in a text field is its redo. */
export function keyed(
  event: { metaKey: boolean; altKey: boolean; shiftKey: boolean; ctrlKey: boolean; code: string; key: string; repeat: boolean; target: EventTarget | null },
  onMac = mac(),
): Option["kind"] | null {
  const [command, other] = onMac ? [event.metaKey, event.ctrlKey] : [event.ctrlKey, event.metaKey];
  if (!command || other || event.shiftKey || event.repeat) return null;
  const { letter, known } = letterOf(event);
  if (!known) return null;
  if (letter === "Y" && event.altKey) return "allow_always";
  if (letter === "Y") return !onMac && (event.target as Element | null)?.closest?.("input, textarea, [contenteditable]") ? null : "allow_once";
  return letter === "Z" && event.altKey ? "reject_once" : null;
}

const CARD = '[data-slot="tool-fallback-approval"]';
/** The conversation panel's keys, off its chat. Claude Code's Esc stops the turn, as Stop does; Zed's ⇧Esc zooms the panel. Not from
 *  inside an open menu or dialog, which take Esc. Zed's card keys answer the card focus is in, else the only waiting
 *  card (two waiting and focus in neither, none), from inside the panel only: the window's ⌘Y is the chart's redo. A
 *  key presses the card's own button, so it shares the kit's lock (one answer per card) and its error under the card. */
export const panelKeys =
  ({ chat, stop, config, setOptions, runtime }: ChatState) =>
  (event: KeyboardEvent<HTMLElement>) => {
    const kind = keyed(event.nativeEvent);
    if (kind) {
      const waiting = event.currentTarget.querySelectorAll(CARD);
      const card = (event.target as Element).closest(CARD) ?? (waiting.length === 1 ? waiting[0] : null);
      const button = card?.querySelector<HTMLButtonElement>(`[data-answer="${kind}"]`);
      if (!button) return;
      event.preventDefault();
      button.click();
      return;
    }
    const inComposer = (event.target as Element).matches('[data-slot="aui_composer-shell"] textarea');
    // Codex's Tab: what is typed waits for the running turn's end.
    if (event.key === "Tab" && !event.shiftKey && !event.defaultPrevented && inComposer && chat.busy && !runtime.thread.composer.getState().isEmpty) {
      event.preventDefault();
      runtime.thread.composer.send({ steer: false });
      return;
    }
    if (event.key === "Tab" && event.shiftKey && inComposer) {
      const sets = nextMode(config);
      if (!sets) return;
      event.preventDefault();
      void setOptions(sets);
      return;
    }
    if (event.key !== "Escape" || (event.target as Element).closest('[role="menu"],[role="dialog"]')) return;
    if (!event.shiftKey && chat.busy) void stop();
    else return;
    event.preventDefault();
  };
