// The chart's top-bar fills (`plugin.tsx`): the symbol pill, which sets the focused chart's symbol, and quick search;
// and the window's chart dialogs the heads open (Create alert, Settings) and the alert fires.
import { useLayoutEffect } from "react";
import { textOf } from "@taji/kit/state/item";
import { useNode, type ToolbarProps } from "@taji/plugin";
import { SymbolSearch } from "@taji/plugin/window";
import * as G from "@taji/kit/shell/tbglyphs";
import { Div, Item } from "@taji/kit/ui/bar";
import AlertDialog from "./AlertDialog";
import { askSearch, closeSearch, setLive, useSearch } from "./toolbar";
import ChartSettings from "./ChartSettings";
import AlertFires from "./toasts";
import { tipKeys, useKeymap } from "@taji/kit/shell/keymap";

/** `symbol` is the pane's item. */
type ViewNode = { symbol?: string | null };

/** The symbol pill and the divider after it, and the window's chart dialogs. */
export function Left({ deskId, chart, enabled }: ToolbarProps) {
  useKeymap();
  const live = enabled && chart !== null;
  const item = useNode<ViewNode>(live ? `${chart}/view` : null).data?.symbol ?? null;
  const symbol = item === null ? null : textOf(item);
  const search = useSearch();
  useLayoutEffect(() => {
    setLive(live);
    return () => setLive(false);
  }, [live]);
  return (
    <>
      <span className="tb-pill">
        <Item
          className="tb-symbol"
          data-eid="toolbar.symbol"
          aria-label={symbol === null ? "Change symbol" : `Change symbol, ${symbol}`}
          data-tip="Change symbol" data-tip-side="bottom" {...tipKeys("symbol")}
          disabled={!live}
          onClick={() => askSearch("")}
        >
          <span className="tb-symbol-v">{symbol}</span>
        </Item>
      </span>
      {/* The pill runs over the divider after it. */}
      <Div />
      {live && <SymbolSearch chart={chart} item={item} open={search} onClose={closeSearch} />}
      <AlertDialog />
      <AlertFires deskId={enabled ? deskId : null} chart={chart} />
      <ChartSettings />
    </>
  );
}

/** Quick search: the focused chart's symbol search, as the symbol pill's. */
export function Right({ chart, enabled }: ToolbarProps) {
  useKeymap();
  const live = enabled && chart !== null;
  return (
    <Item className="tb-btn" data-eid="toolbar.quick" aria-label="Quick search" data-tip="Quick search" data-tip-side="bottom" {...tipKeys("symbol")} disabled={!live} onClick={() => askSearch("")}>
      <G.Quick />
    </Item>
  );
}
