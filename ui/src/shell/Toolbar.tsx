// The top row: the left bar's switch, on a page its close (Escape's too), the plugins' fills (`toolbar.left@1` the focused chart's symbol), the desk's
// layout tabs, then past the spacer the center, the right fills, fullscreen and the Trade group
// (the agent chip, then what `toolbar.trade@1` fills). A chart's own tools are in its pane's head. The tabs' scroll takes
// what the rest leaves, down to `FOLD_FLOOR`.
import { Toolbar as Bar } from "@base-ui/react/toolbar";
import { Lock, PanelLeft, X } from "lucide-react";
import { createPortal } from "react-dom";
import { useNode, useStage, type LinkNode, type View } from "@taji/plugin";
import { Slot, unlockAgain } from "@taji/plugin/window";
import { useLocksSoon } from "../link/Vault";
import { fullscreen } from "@taji/kit/shell/keys";
import { tipKeys, useKeymap } from "@taji/kit/shell/keymap";
import AgentChip from "./AgentChip";
import type { ChatAsk } from "../agent/chats";
import LayoutTabs from "./LayoutTabs";
import type { LayoutRow } from "@taji/kit/shell/layout";
import { type Bar as LeftBar } from "./LeftBar";
import * as G from "@taji/kit/shell/tbglyphs";
import { Div, Item } from "@taji/kit/ui/bar";

/** The narrowest bar whose items all fit side by side (`mock/app/toolbar.ts` measures it, down to 390px phone width). */
export const FOLD_FLOOR = 378;

export default function Toolbar({
  bar: side,
  deskId,
  chart,
  desk = true,
  enabled,
  link,
  linkRefused,
  layouts,
  onView,
  onAgent,
}: {
  bar: LeftBar;
  deskId: string | null;
  /** The focused chart's node, null with none on screen. */
  chart: string | null;
  /** On a desk (not a page): the chart fills render on the toolbar. */
  desk?: boolean;
  /** A desk's charts are on screen: the chart fills act. */
  enabled: boolean;
  link: LinkNode | undefined;
  /** The kernel's refusal of `link` with no accounts in hand. */
  linkRefused: Error | null;
  layouts: LayoutRow[] | undefined;
  onView: (view: View) => void;
  /** Opens the conversation on the desk's chat. */
  onAgent: (ask: ChatAsk | null) => void;
}) {
  useKeymap();
  const stage = useStage();
  const props = { deskId, chart, enabled, link, linkRefused, onView };

  return (
    <div className="fr-top">
      <Bar.Root className="fr-toolbar" aria-label="Top bar" data-eid="toolbar">
        <Item className="tb-btn" data-eid="toolbar.side" aria-label="Sidebar" aria-expanded={side.shown} data-tip={side.shown ? "Hide sidebar" : "Show sidebar"} data-tip-side="bottom" {...tipKeys("bar")} onClick={side.toggle}>
          <PanelLeft size={16} strokeWidth={1.75} aria-hidden="true" />
        </Item>
        {!desk && (
          <Item className="tb-btn" data-eid="toolbar.close" aria-label="Close" data-tip="Back to your desk" data-tip-side="bottom" {...tipKeys("escape")} onClick={() => onView("desk")}>
            <X size={16} strokeWidth={1.75} aria-hidden="true" />
          </Item>
        )}
        {desk && <Slot name="toolbar.left@1" {...props} />}
        {enabled && <LayoutTabs deskId={deskId} rows={layouts} />}
        <span className="tb-sp" />
        {desk && <Slot name="toolbar.center@1" {...props} />}
        {desk && <Div />}
        {desk && <Slot name="toolbar.right@1" {...props} />}
        <VaultLock link={link} />
        <Item className="tb-btn" data-eid="toolbar.fullscreen" aria-label="Fullscreen mode" data-tip="Fullscreen mode" data-tip-side="bottom" {...tipKeys("fullscreen")} onClick={fullscreen}>
          <G.Fullscreen />
        </Item>
        <div className="trade" data-eid="toolbar.trade" data-stage={stage ?? undefined}>
          <AgentChip deskId={deskId} onChat={onAgent} />
          <Slot name="toolbar.trade@1" {...props} />
        </div>
        {/* On the body: the fixed lines hang under the toolbar, taking no width from it. */}
        {createPortal(
          <div className="tb-notes">
            <VaultClock link={link} />
            <UpdateLine />
          </div>,
          document.body,
        )}
      </Bar.Root>
    </div>
  );
}

/** While the vault is locked: the lock that opens its unlock; unlocked, nothing. */
export function VaultLock({ link }: { link: LinkNode | undefined }) {
  if (link?.vault?.state !== "locked") return null;
  return (
    <Item className="tb-btn" data-eid="toolbar.vault.locked" aria-label="Vault locked — unlock" data-tip="Vault locked — unlock" data-tip-side="bottom" onClick={() => unlockAgain()}>
      <Lock size={16} strokeWidth={1.75} aria-hidden="true" />
    </Item>
  );
}

/** Within 10 minutes of the vault's lock: when, and the unlock that restarts both clocks. */
export function VaultClock({ link }: { link: LinkNode | undefined }) {
  const at = useLocksSoon(link);
  if (at === null) return null;
  return (
    <span className="tb-note" data-eid="toolbar.vault">
      Vault locks {at}
      <button type="button" data-eid="toolbar.vault.again" onClick={() => unlockAgain()}>
        Unlock again
      </button>
    </span>
  );
}

/** The kernel's notice that a newer release is out; the guide says how to install it. */
export function UpdateLine() {
  const out = useNode<{ version: string } | null>("update").data;
  return out ? (
    <span className="tb-note" data-eid="toolbar.update">
      Taji {out.version} is out.
    </span>
  ) : null;
}
