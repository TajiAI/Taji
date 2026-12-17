// The Catalog page: every part a desk can be composed of, as the Desk's catalog serves it (`GET /read/desk/<id>/catalog`,
// `catalog.rs`), one kind per tab and searched by the kernel's own `q`. A row says where it is from, the kernel's short line for
// its needs on the focused chart's class (its sentence in the tip) and its study badge; its one act adds a pane, a product's number column to the
// watchlist, or opens a playbook's desk in the requirements sheet (`Plan`). With no desk open it reads the kernel's catalog,
// which holds no desk's own rows.
import { Menu } from "@base-ui/react/menu";
import { Tabs } from "@base-ui/react/tabs";
import { createColumnHelper } from "@tanstack/react-table";
import { Search } from "lucide-react";
import { useState } from "react";
import { Refused, useNode, verb, Versions } from "@taji/plugin";
import { openView } from "@taji/plugin/window";
import type { components } from "@taji/wire";
import { classTitle, readyOn } from "@taji/kit/connections/readiness";
import { useCompact } from "@taji/kit/shell/compact";
import { tipKeys } from "@taji/kit/shell/keymap";
import { classOf } from "@taji/kit/state/item";
import Table, { features } from "@taji/kit/table/Table";
import { said as sentence } from "@taji/kit/trade/refusal";
import Act, { actClass } from "@taji/kit/ui/Act";
import { MenuPop } from "@taji/kit/ui/Pop";
import Said, { useSaid } from "@taji/kit/ui/Said";
import PhoneSheet from "@taji/kit/ui/Sheet";
import TabBar from "@taji/kit/ui/TabBar";
import { addKind } from "../shell/layout";
import "@taji/kit/ui/page.css";
import Plan from "./Plan";
import "./page.css";

type Row = components["schemas"]["CatalogRow"];

/** Each tab's `kind`; Indicators lists layers too, as the Indicators dialog does. */
const TABS = [
  { kind: "pane", name: "Panes" },
  { kind: "indicator,layer", name: "Indicators" },
  { kind: "layer", name: "Layers" },
  { kind: "product", name: "Data" },
  { kind: "playbook", name: "Playbooks" },
] as const;
type Kind = (typeof TABS)[number]["kind"];

/** The node of the catalog's rows of `kind` ranked by `q`: the desk's when one is open. */
export const catalogPath = (deskId: string | null, kind: string, q: string) => {
  const words = q.trim();
  return `${deskId ? `desk/${deskId}/` : ""}catalog?kind=${kind}${words ? `&q=${encodeURIComponent(words)}` : ""}`;
};

/** Where a desk's own custom indicator or saved playbook lists and seats its versions. */
const versionsBase = (deskId: string, row: Row) => (row.kind === "indicator" ? `desk/${deskId}/indicators/${row.id}` : row.kind === "playbook" ? `desk/${deskId}/playbooks/${row.id}` : null);

const col = createColumnHelper<typeof features, Row>();

export default function CatalogPage({ deskId, chart }: { deskId: string | null; chart: string | null }) {
  const compact = useCompact();
  const [kind, setKind] = useState<Kind>("pane");
  const [query, setQuery] = useState("");
  const [said, say] = useSaid();
  const [picking, setPicking] = useState<Row | null>(null);
  const [planning, setPlanning] = useState<Row | null>(null);
  const read = useNode<{ rows: Row[] }>(catalogPath(deskId, kind, query));
  const rows = read.data?.rows ?? [];
  const plugins = useNode<{ rows: Row[] }>(rows.some((row) => row.origin === "plugin") ? catalogPath(deskId, "plugin", "") : null).data?.rows;
  const symbol = useNode<{ symbol?: string | null }>(chart ? `${chart}/view` : null).data?.symbol;
  const cls = symbol ? classOf(symbol) : null;

  const from = (row: Row) => (row.origin === "yours" ? "Written on this desk" : row.origin === "plugin" ? (plugins?.find((one) => one.id === row.plugin)?.title ?? "") : "Taji");
  const add = async (row: Row) => {
    say(null);
    say((await addKind(deskId!, row.id)) ?? `${row.title} added to the desk`);
  };
  const watch = async (row: Row, column: string) => {
    say(null);
    const answer = await verb(`desk/${deskId}/watchlist/set`, { add: [{ product: { name: row.id, column } }] } satisfies Partial<components["schemas"]["ListDisplay"]>);
    say(answer.status === 200 ? `${column} added to the watchlist` : sentence(answer.body));
  };
  const off = deskId === null ? { disabled: true, "data-tip": "Opens on a desk" } : {};

  const act = (row: Row) => {
    if (row.kind === "pane")
      return (
        <Act eid={`catalog.add.${row.id}`} aria-label={`Add ${row.title}`} {...off} onClick={() => void add(row)}>
          Add
        </Act>
      );
    if (row.kind === "playbook")
      return (
        row.desk && (
          <Act eid={`catalog.build.${row.id}`} aria-label={`Build desk from ${row.title}`} onClick={() => setPlanning(row)}>
            Build desk
          </Act>
        )
      );
    const shown = row.kind === "product" ? (row.columns ?? []).filter((column) => column.watch) : [];
    if (shown.length === 0) return null;
    const eid = `catalog.watch.${row.id}`;
    if (compact)
      return (
        <Act eid={eid} aria-label={`Add ${row.title} to watchlist`} {...off} onClick={() => setPicking(row)}>
          Add to watchlist
        </Act>
      );
    return (
      <Menu.Root>
        <Menu.Trigger className={actClass()} data-eid={eid} aria-label={`Add ${row.title} to watchlist`} {...off}>
          Add to watchlist
        </Menu.Trigger>
        <MenuPop align="end">
          {shown.map((column) => (
            <Menu.Item key={column.name} className="tb-item" data-eid={`${eid}.${column.name}`} onClick={() => void watch(row, column.name)}>
              {column.name}
            </Menu.Item>
          ))}
        </MenuPop>
      </Menu.Root>
    );
  };

  // Untested is every row's default: the column shows only a study's verdict.
  const badged = rows.some((row) => row.badge?.tested);
  const columns = col.columns([
    col.accessor((row) => row.title, {
      id: "name",
      header: "Name",
      meta: { width: "34%", td: "cat-name" },
      cell: (c) => (
        <>
          <span className="cat-title">{c.row.original.title}</span>
          {c.row.original.about && <span className="cat-about">{c.row.original.about}</span>}
        </>
      ),
    }),
    col.accessor((row) => from(row), {
      id: "from",
      header: "From",
      meta: { width: "14%" },
      cell: (c) => {
        const row = c.row.original;
        const base = deskId !== null && row.origin === "yours" ? versionsBase(deskId, row) : null;
        return base ? (
          <Versions base={base} tip={`Versions of ${row.title}`} className="select" eid={`catalog.versions.${row.id}`} keys={tipKeys("versions")} onSaid={say}>
            <span className="select-v">{c.getValue()}</span>
          </Versions>
        ) : (
          c.getValue()
        );
      },
    }),
    ...(cls
      ? [
          col.display({
            id: "ready",
            header: classTitle(cls),
            meta: { width: badged ? "24%" : "36%", td: "cat-ready" },
            cell: (c) => {
              const ready = readyOn(c.row.original.readiness, cls);
              return (
                ready && (
                  <span data-state={ready.state} data-tip={ready.sentence} data-tip-tap="">
                    {ready.short}
                  </span>
                )
              );
            },
          }),
        ]
      : []),
    ...(badged ? [col.display({ id: "badge", header: "Tested", meta: { width: "12%", td: "cat-badge" }, cell: (c) => (c.row.original.badge?.tested ? c.row.original.badge.text : null) })] : []),
    col.display({ id: "act", header: "", meta: { width: "16%", td: "cat-act" }, cell: (c) => act(c.row.original) }),
  ]);

  // The sheet sits outside the page: the page's descendant rules would reach its table.
  return (
    <>
      <div className="catalog gpage" data-eid="catalog">
        <div className="cat-main">
          <div className="cat-page">
            <header className="cat-head">
              <h1 tabIndex={-1} data-eid="page.title">
                Catalog
              </h1>
              <p className="purpose" data-eid="page.purpose">
                Add charts, tables and tools to your desk.
              </p>
            </header>
            <div className="cat-find" role="search">
              <Search size={16} strokeWidth={1.75} aria-hidden="true" />
              <input
                type="search"
                data-eid="catalog.search"
                aria-label="Search the catalog"
                placeholder="Search"
                autoComplete="off"
                autoCorrect="off"
                autoCapitalize="none"
                spellCheck={false}
                value={query}
                onChange={(event) => setQuery(event.target.value)}
              />
            </div>
            <Tabs.Root value={kind} onValueChange={(next) => setKind(next as Kind)}>
              <TabBar tabs={TABS.map((tab) => ({ value: tab.kind, name: tab.name, eid: `catalog.tab.${tab.name.toLowerCase()}` }))} value={kind} label="Kinds" eid="catalog.tabs" />
            </Tabs.Root>
            <Said as="p" className="cat-said" data-eid="catalog.said" said={said} />
            <Table
              columns={columns}
              rows={rows}
              rowKey={(row) => `${row.kind}:${row.id}`}
              label="Catalog"
              empty={
                read.data === undefined ? (
                  read.error ? (
                    read.error instanceof Refused ? sentence(read.error.body) : read.error.message
                  ) : (
                    <p className="pending-line" role="status">
                      Reading the catalog…
                    </p>
                  )
                ) : query.trim() ? (
                  "Nothing matches"
                ) : (
                  `No ${TABS.find((tab) => tab.kind === kind)!.name.toLowerCase()}`
                )
              }
              rowProps={(row) => {
                // A row with versions takes the keyboard's focus: ⌘⌥R and ⌘⌥V (`Frame.tsx`) act on the focused one.
                const base = deskId !== null && row.origin === "yours" ? versionsBase(deskId, row) : null;
                return { "data-eid": `catalog.row.${row.kind}.${row.id}`, "data-origin": row.origin, ...(base && { "data-versions-base": base, tabIndex: 0 }) };
              }}
            />
          </div>
        </div>
        {compact && (
          <PhoneSheet open={picking !== null} height="hug" onHeight={() => {}} onClose={() => setPicking(null)} title={picking ? `Add ${picking.title} to watchlist` : ""}>
            <div className="cat-sheet" data-eid="catalog.watch.sheet">
              {picking &&
                (picking.columns ?? []).filter((column) => column.watch).map((column) => (
                  <button
                    key={column.name}
                    type="button"
                    className="cat-sheet-item"
                    onClick={() => {
                      setPicking(null);
                      void watch(picking, column.name);
                    }}
                  >
                    {column.name}
                  </button>
                ))}
            </div>
          </PhoneSheet>
        )}
      </div>
      {planning && (
        <Plan
          of={{ playbook: { id: planning.id, desk: planning.origin === "yours" ? (deskId ?? undefined) : undefined } }}
          title={planning.title}
          onClose={() => setPlanning(null)}
          onBuilt={() => {
            setPlanning(null);
            openView("desk");
          }}
        />
      )}
    </>
  );
}
