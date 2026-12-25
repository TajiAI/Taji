// The open desk's layouts as tabs in the top bar: a click picks one, a double click renames it in place, its menu (⋮,
// a right-click, ↓) renames, duplicates, downloads the chart's data, flips the active layout's Sync switches and removes it, and `+` opens a layout
// on one chart. A tab drags to a new place, or its menu moves it left or right. The tabs scroll inside their tablist in whole
// tabs (the first one shown starts at the edge), the active one kept in view, a chevron at each end where more lies past it. A
// pick, rename or remove shows before the kernel answers, a picked layout seen before with its grid, and a refusal restores it.
import { Menu } from "@base-ui/react/menu";
import { Tabs } from "@base-ui/react/tabs";
import { Check, ChevronLeft, ChevronRight, Ellipsis, Plus } from "lucide-react";
import { useEffect, useId, useRef, useState, type KeyboardEvent, type PointerEvent } from "react";
import { act as post, invalidate, run as command, useNode, verb, type Patch } from "@taji/plugin";
import { queryClient } from "@taji/plugin/window";
import { refusalLine } from "@taji/kit/trade/refusal";
import { Item } from "@taji/kit/ui/bar";
import { MenuPop } from "@taji/kit/ui/Pop";
import Said, { useSaid } from "@taji/kit/ui/Said";
import type { LayoutNode, LayoutRow } from "@taji/kit/shell/layout";
import { tipKeys, useKeymap } from "@taji/kit/shell/keymap";
import { DangerConfirm, useNaming } from "./LeftBar";
import { heldLayout, layoutOf, markPick, refusedLine, setSyncAct } from "./layout";
import { orderLayouts, stepped, useReorder } from "./reorder";

/** The active layout's Sync switches, each with the words a tooltip says. */
const SYNCS = [
  { key: "symbol", label: "Symbol", tip: "Symbol changes on all charts within the layout" },
  { key: "interval", label: "Interval", tip: "Interval changes on all charts within the layout" },
  { key: "crosshair", label: "Crosshair", tip: "Crosshair is synced across all charts within the layout" },
  { key: "time", label: "Time", tip: "When a chart is clicked, all charts within the layout display the same point of time" },
  { key: "date_range", label: "Date range", tip: "Date range changes on all charts within the layout" },
] as const;

type Body = { id?: number; name?: string };

/** The rows a pick, rename or remove leaves in the cache before the kernel hears it, and the grid a pick of a layout seen
 *  before brings, as it was last; any other grid is the kernel's. */
export function layoutsAct(deskId: string, name: "pick" | "rename" | "remove", body: { id: number; name?: string }) {
  const grid: Patch = {
    key: `desk/${deskId}/layout`,
    field: [],
    apply: (prior) => {
      const node = prior as LayoutNode | undefined;
      const rows = queryClient.getQueryData<LayoutRow[]>(["read", `desk/${deskId}/layouts`]);
      if (!node || layoutOf(rows, node)?.id === body.id) return prior;
      const held = heldLayout(deskId, rows, body.id);
      // The answers are the desk's, in no layout.
      return held ? { ...held, answers: node.answers, shown: node.shown } : prior;
    },
  };
  const answer = post(`desk/${deskId}/layouts/${name}`, body, [
    {
      key: `desk/${deskId}/layouts`,
      field: [],
      apply: (prior) => {
        const rows = prior as LayoutRow[] | undefined;
        if (!rows?.some((row) => row.id === body.id)) return prior;
        if (name === "remove") return rows.filter((row) => row.id !== body.id);
        const next = rows.map((row) => {
          if (name === "pick") return row.active === (row.id === body.id) ? row : { ...row, active: row.id === body.id };
          return row.id === body.id && row.name !== body.name ? { ...row, name: body.name! } : row;
        });
        return next.some((row, at) => row !== rows[at]) ? next : prior;
      },
    },
    ...(name === "pick" ? [grid] : []),
  ]);
  if (name === "pick") markPick(deskId, answer);
  return answer;
}

/** Posts `layouts/<act>`; a refusal comes back as its line. Add and copy wait for the new layout's id, then reread the list and the grid. */
async function act(deskId: string, name: "add" | "pick" | "rename" | "remove" | "copy", body: Body): Promise<string | null> {
  const waits = name === "add" || name === "copy";
  const answer = waits ? await verb(`desk/${deskId}/layouts/${name}`, body) : await layoutsAct(deskId, name as "pick", body as { id: number });
  if (answer.status !== 200) return refusalLine(answer.status, answer.body);
  if (waits) await invalidate(`desk/${deskId}/layouts`);
  if (name !== "rename") await invalidate(`desk/${deskId}/layout`);
  return null;
}

/** Adds a layout and makes it the active one; a refusal comes back as its line. */
export const addLayout = (deskId: string) => act(deskId, "add", {});

/** Picks layout `id`; a refusal comes back as its line. */
export const pickLayout = (deskId: string, id: number) => act(deskId, "pick", { id });

/** The layout `step` places from the active one, wrapping at the ends. */
export function stepLayout(deskId: string, rows: LayoutRow[], step: 1 | -1): void {
  const at = rows.findIndex((row) => row.active);
  if (at < 0 || rows.length < 2) return;
  void act(deskId, "pick", { id: rows[(at + step + rows.length) % rows.length]!.id });
}

export default function LayoutTabs({ deskId, rows }: { deskId: string | null; rows: LayoutRow[] | undefined }) {
  useKeymap();
  const [said, say] = useSaid();
  const list = useRef<HTMLDivElement>(null);
  const sync = useNode<LayoutNode>(deskId ? `desk/${deskId}/layout` : null).data?.sync;
  const activeId = rows?.find((row) => row.active)?.id;

  // Where more tabs lie past each end, which a chevron there says, and whether the first one shown is cut (the strip's end
  // leaves no room to start on a tab), which a fade says.
  const [before, setBefore] = useState(false);
  const [after, setAfter] = useState(false);
  const [cut, setCut] = useState(false);
  const starts = () => [...list.current!.querySelectorAll<HTMLElement>(".lt-tab")].map((tab) => tab.offsetLeft);
  const edges = () => {
    const bar = list.current!;
    setBefore(bar.scrollLeft > 1);
    setAfter(bar.scrollLeft + bar.clientWidth < bar.scrollWidth - 1);
    setCut(bar.scrollLeft > 1 && !starts().some((start) => Math.abs(start - bar.scrollLeft) <= 1));
  };
  // The active tab kept in view, as the tabs are picked, renamed, added or the bar narrows: scrolled to a tab's start, so no
  // tab shows cut at the left edge.
  const reveal = () => {
    const bar = list.current;
    const tab = bar?.querySelector<HTMLElement>('[aria-selected="true"]')?.parentElement;
    if (!bar || !tab) return;
    const end = tab.offsetLeft + tab.offsetWidth;
    if (tab.offsetLeft < bar.scrollLeft) bar.scrollLeft = tab.offsetLeft;
    // The first tab start, no later than the tab's own, that leaves its end in view; a tab wider than the room keeps its own start.
    else if (end > bar.scrollLeft + bar.clientWidth) bar.scrollLeft = starts().find((start) => start <= tab.offsetLeft && end - start <= bar.clientWidth) ?? tab.offsetLeft;
    edges();
  };
  const shown = `${activeId} ${rows?.length} ${rows?.find((row) => row.active)?.name}`;
  const revealed = useRef<string | null>(null);
  useEffect(() => {
    if (revealed.current === shown) return;
    revealed.current = shown;
    reveal();
  });
  useEffect(edges);
  useEffect(() => {
    const sized = new ResizeObserver(reveal);
    sized.observe(list.current!);
    return () => sized.disconnect();
  }, []);
  // A chevron moves the first tab shown by one.
  const step = (by: 1 | -1) => {
    const bar = list.current!;
    const all = starts();
    const first = all.findIndex((start) => start >= bar.scrollLeft - 1);
    bar.scrollLeft = all[Math.max(0, Math.min(all.length - 1, first + by))]!;
  };

  // Arrows move along the tabs (Tabs' own) and stop here: the toolbar's own arrows are not these.
  const keys = (event: KeyboardEvent<HTMLElement>) => {
    if (["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) event.stopPropagation();
  };

  const ids = rows?.map((row) => row.id) ?? [];
  const order = async (next: number[]) => {
    if (!deskId) return;
    const answer = await orderLayouts(deskId, next);
    say(answer.status === 200 ? null : refusalLine(answer.status, answer.body));
  };
  const reorder = useReorder({ list, axis: "x", items: ".lt-tab", ids, label: (id) => rows?.find((row) => row.id === id)?.name ?? "", onOrder: (next) => void order(next) });

  // One menu and one Remove confirm for every tab, outside the tablist: an open popup's portal leaves its own nodes where
  // it renders, and a tablist owns only tabs. Each tab's ⋯ is a detached trigger whose payload is its row's id.
  const [menu] = useState(() => Menu.createHandle<number>());
  const triggers = useId();
  const triggerOf = (id: number) => `${triggers}-${id}`;
  const acted = useRef(false);
  const [named, setNamed] = useState<number | null>(null);
  const [removing, setRemoving] = useState<{ row: LayoutRow; open: boolean } | null>(null);
  const naming = useNaming(
    async (name) => {
      const was = rows?.find((row) => row.id === named);
      if (!deskId || !was || name.trim() === "" || name.trim() === was.name) return;
      say(await act(deskId, "rename", { id: was.id, name: name.trim() }));
    },
    "Layout name",
    `toolbar.layouts.${named}.field`,
  );
  const rename = (row: LayoutRow) => {
    setNamed(row.id);
    naming.begin(row.name);
  };

  return (
    <div className="lt">
      <Tabs.Root className="lt-tabs" value={activeId === undefined ? null : String(activeId)} onValueChange={(id) => deskId && void act(deskId, "pick", { id: Number(id) }).then(say)}>
        {/* A tablist owns only tabs: the chevrons are the pointer's way, the keyboard's the arrows along the tabs. */}
        {before && (
          <button type="button" className="lt-edge" data-eid="toolbar.layouts.before" aria-hidden="true" tabIndex={-1} data-tip="Earlier layouts" data-tip-side="bottom" onClick={() => step(-1)}>
            <ChevronLeft size={16} strokeWidth={1.75} aria-hidden="true" />
          </button>
        )}
        <Tabs.List ref={list} className="lt-list" aria-label="Layouts" data-eid="toolbar.layouts" data-cut={cut || undefined} onKeyDown={keys} onScroll={edges}>
          {reorder.line}
          {rows?.map((row) => (
            <Tab key={row.id} row={row} menu={menu} trigger={triggerOf(row.id)} naming={named === row.id && naming.open} refocus={named === row.id ? naming.refocus : undefined} onRename={() => rename(row)} onPress={reorder.press(row.id)} />
          ))}
        </Tabs.List>
        {after && (
          <button type="button" className="lt-edge" data-eid="toolbar.layouts.after" aria-hidden="true" tabIndex={-1} data-tip="Later layouts" data-tip-side="bottom" onClick={() => step(1)}>
            <ChevronRight size={16} strokeWidth={1.75} aria-hidden="true" />
          </button>
        )}
      </Tabs.Root>
      {/* A tablist owns only tabs: the field is drawn over the tab it names, from outside. */}
      {named !== null && naming.field}
      <Menu.Root handle={menu} onOpenChange={(open) => open && (acted.current = false)}>
        {({ payload }) => {
          const row = rows?.find((one) => one.id === payload);
          if (!row) return null;
          const [left, right] = [stepped(ids, row.id, -1), stepped(ids, row.id, 1)];
          const run = (then: () => void) => () => {
            acted.current = true;
            then();
          };
          // A copy is of the active layout, so another tab is picked first.
          const duplicate = async () => {
            if (!deskId) return;
            const refused = row.active ? null : await act(deskId, "pick", { id: row.id });
            say(refused ?? (await act(deskId, "copy", {})));
          };
          return (
            <Actions
              row={row}
              only={rows!.length < 2}
              sync={sync}
              finalFocus={() => !acted.current && document.querySelector<HTMLElement>(`[data-eid="toolbar.layouts.${row.id}"]`)}
              onRename={run(() => rename(row))}
              onCopy={run(() => void duplicate())}
              onDownload={run(() => void command("chart.downloadData@1"))}
              onLeft={left && run(() => void order(left))}
              onRight={right && run(() => void order(right))}
              onSync={(key, on) => {
                if (!deskId) return;
                say(null);
                void setSyncAct(deskId, { [key]: on }).then((answer) => say(refusedLine(answer)));
              }}
              onRemove={run(() => setRemoving({ row, open: true }))}
            />
          );
        }}
      </Menu.Root>
      {removing && (
        <DangerConfirm
          open={removing.open}
          onClose={() => setRemoving({ ...removing, open: false })}
          eid={`toolbar.layouts.${removing.row.id}`}
          title={`Remove ${removing.row.name}?`}
          words="The layout and its panes go, and this cannot be undone."
          keepWord="Keep layout"
          goWord="Remove layout"
          onGo={() => {
            setRemoving({ ...removing, open: false });
            if (deskId) void act(deskId, "remove", { id: removing.row.id }).then(say);
          }}
        />
      )}
      <Item className="tb-btn" data-eid="toolbar.layouts.add" aria-label="New layout" data-tip="New layout" data-tip-side="bottom" {...tipKeys("newLayout")} disabled={!deskId} onClick={() => deskId && void addLayout(deskId).then(say)}>
        <Plus size={16} strokeWidth={1.75} aria-hidden="true" />
      </Item>
      <Said className="tb-said" data-eid="toolbar.layouts.said" said={said} />
    </div>
  );
}

/** One layout: its name picks it, a double click renames it, its ⋯, a right-click or ArrowDown opens the one menu for it. */
function Tab({ row, menu, trigger, naming, refocus, onRename, onPress }: { row: LayoutRow; menu: Menu.Handle<number>; trigger: string; naming: boolean; refocus: ((el: HTMLElement | null) => void) | undefined; onRename: () => void; onPress: (event: PointerEvent<HTMLElement>) => void }) {
  const eid = `toolbar.layouts.${row.id}`;
  return (
    <div
      className="lt-tab"
      data-active={row.active || undefined}
      data-naming={naming || undefined}
      onContextMenu={(event) => {
        event.preventDefault();
        menu.open(trigger);
      }}
    >
      <Tabs.Tab
        value={String(row.id)}
        className="lt-name"
        data-eid={eid}
        data-tip={row.name}
        ref={refocus}
        aria-haspopup="menu"
        aria-keyshortcuts="ArrowDown"
        onDoubleClick={onRename}
        onPointerDown={onPress}
        onKeyDown={(event) => {
          if (event.key !== "ArrowDown") return;
          event.preventDefault();
          menu.open(trigger);
        }}
      >
        <span className="lt-tt">{row.name}</span>
      </Tabs.Tab>
      {/* A tablist owns only tabs: the pointer's way in is hidden, and the keyboard's (ArrowDown on the tab) returns there. */}
      <Menu.Trigger handle={menu} payload={row.id} id={trigger} className="lt-more" data-eid={`${eid}.menu`} aria-hidden="true" data-tip="Layout actions" tabIndex={-1}>
        <Ellipsis size={16} strokeWidth={1.75} aria-hidden="true" />
      </Menu.Trigger>
    </div>
  );
}

type SyncKey = (typeof SYNCS)[number]["key"];

/** A layout's menu: Rename, Duplicate, the active one's Download, Move left and right where it can go, the active one's Sync switches, then Remove beside another layout. */
function Actions({ row, only, sync, finalFocus, onRename, onCopy, onDownload, onLeft, onRight, onSync, onRemove }: { row: LayoutRow; only: boolean; sync: LayoutNode["sync"] | undefined; finalFocus: () => HTMLElement | false | null; onRename: () => void; onCopy: () => void; onDownload: () => void; onLeft: (() => void) | null; onRight: (() => void) | null; onSync: (key: SyncKey, on: boolean) => void; onRemove: () => void }) {
  const eid = `toolbar.layouts.${row.id}`;
  return (
    <MenuPop data-eid={`${eid}.actions`} finalFocus={finalFocus}>
      <Menu.Item className="tb-item" data-eid={`${eid}.rename`} onClick={onRename}>
        Rename
      </Menu.Item>
      <Menu.Item className="tb-item" data-eid={`${eid}.copy`} onClick={onCopy}>
        Duplicate
      </Menu.Item>
      {row.active && (
        <Menu.Item className="tb-item" data-eid={`${eid}.download`} onClick={onDownload}>
          Download chart data…
        </Menu.Item>
      )}
      {onLeft && (
        <Menu.Item className="tb-item" data-eid={`${eid}.left`} onClick={onLeft}>
          Move left
        </Menu.Item>
      )}
      {onRight && (
        <Menu.Item className="tb-item" data-eid={`${eid}.right`} onClick={onRight}>
          Move right
        </Menu.Item>
      )}
      {row.active && (
        <>
          <Menu.Separator className="tb-sep" />
          <Menu.Group>
            <Menu.GroupLabel className="tb-cap">Sync in layout</Menu.GroupLabel>
            {SYNCS.map(({ key, label, tip }) => (
              <Menu.CheckboxItem key={key} className="tb-item tb-item--check" data-eid={`${eid}.sync.${key}`} data-tip={tip} checked={!!sync?.[key]} onCheckedChange={(on) => onSync(key, on)}>
                <Menu.CheckboxItemIndicator className="tb-check" keepMounted>
                  <Check size={16} strokeWidth={1.75} aria-hidden />
                </Menu.CheckboxItemIndicator>
                {label}
              </Menu.CheckboxItem>
            ))}
          </Menu.Group>
        </>
      )}
      {!only && (
        <>
          <Menu.Separator className="tb-sep" />
          <Menu.Item className="tb-item tb-item--down" data-eid={`${eid}.remove`} onClick={onRemove}>
            Remove…
          </Menu.Item>
        </>
      )}
    </MenuPop>
  );
}
