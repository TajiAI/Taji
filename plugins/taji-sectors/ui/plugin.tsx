// `taji-sectors.map`: an index's members as a treemap, grouped by sector, sized by index weight and coloured by the day's change.
import { useCallback, useEffect, useMemo, useState, useSyncExternalStore } from "react";
import { act, definePlugin, onSettings, Refused, rereadWhere, setSymbol, setting, useDisplayTz, useNode, usePaneShown, useRows, wallParts, type LinkNode, type PaneProps } from "@taji/plugin";
import { needSentence, readyOn, turnedOff, type Readiness } from "@taji/kit/connections/readiness";
import { classOf } from "@taji/kit/state/item";
import { Chart, stepped, treemap, type PlotTokens, type Units } from "@taji/plugin/chart";
import { columnsOf, cssOf, rgbaOf, type Columns } from "@taji/plugin/layer";
import "./sectors.css";

/** This plugin's `GET /read/plugins` row as far as its pane's readiness. */
type Listed = { id: string; ui?: { panes: { kind: string; readiness?: Readiness }[] } | null };

type Row = { symbol: string; name: string; sector: string; industry: string; weight: number; last: number; change_pct: number };
const UNITS: Units<Row> = { weight: "percent", change_pct: { unit: "percent", signed: true }, last: "price" };
const TIP = ["name", "sector", "industry", "last", "weight", "change_pct"] as const;
const OPTS = { size: "weight", group: "sector", colour: "change_pct", step: 1, labels: ["symbol", "change_pct"] } as const;
const STEPS = [-3, -2, -1, 0, 1, 2, 3];
// `Chart` reads its tokens from these properties; the legend's swatches read the same so they match the tiles.
const TOKENS: Record<keyof PlotTokens, string> = { up: "--up", down: "--down", ink: "--ink", muted: "--ink-3", surface1: "--surface-1", surface2: "--surface-2" };

const INDEX_KEY = "plugin.taji-sectors.index";
const indexOf = () => setting(INDEX_KEY, "index:$SPX");

// A session's first read quotes each member in turn (about 100 s keyless), so past a moment the pane says so and counts.
function Reading({ name }: { name: string }) {
  const [start] = useState(Date.now);
  const [now, setNow] = useState(start);
  useEffect(() => {
    const tick = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(tick);
  }, []);
  const seconds = Math.floor((now - start) / 1000);
  return (
    <div className="sectors-said">
      <p className="pending-line" role="status" data-eid="taji-sectors.map.pending">
        {seconds < 3 ? "Reading…" : `Reading ${name}'s members and their quotes, ${seconds} s. A session's first read can take up to two minutes.`}
      </p>
    </div>
  );
}

function Map({ chart }: PaneProps) {
  const index = useSyncExternalStore(onSettings, indexOf);
  const { data, error, pending } = useRows("constituents", `symbols=${encodeURIComponent(index)}`);
  const shown = usePaneShown();
  const readiness = useNode<Listed[]>("plugins").data?.find((one) => one.id === "taji-sectors")?.ui?.panes.find((one) => one.kind === "taji-sectors.map")?.readiness;
  const ready = readyOn(readiness, classOf(index));
  const link = useNode<LinkNode>("link").data;
  useEffect(() => {
    if (!shown) return;
    const every = setInterval(() => rereadWhere((path) => path.startsWith("get/constituents?")), 60_000);
    return () => clearInterval(every);
  }, [shown]);

  const served = data?.rows ?? [];
  const rows = useMemo(
    () =>
      columnsOf(
        (data?.rows ?? []).map((row) => ({ ...row, sector: row.sector ?? "No sector" })),
        ["weight", "last", "change_pct"],
        [],
        ["symbol", "name", "sector", "industry"],
      ) as unknown as Columns<Row>,
    [data],
  );

  const zone = useDisplayTz();
  const [tokens, setTokens] = useState<PlotTokens | null>(null);
  // The foot mounts with the pane; its tokens are read then, before paint.
  const foot = useCallback((el: HTMLElement | null) => {
    if (!el) return;
    const css = getComputedStyle(el);
    setTokens(Object.fromEntries(Object.entries(TOKENS).map(([key, name]) => [key, rgbaOf(css.getPropertyValue(name))])) as PlotTokens);
  }, []);

  // A read refused for a need a link (or a provider turned on) would serve says that, in place of the refusal.
  const said = error ? (
    <p className="sectors-said" data-eid="taji-sectors.map.error">
      {ready?.state === "link" ? needSentence(ready.missing, turnedOff(link)) : error instanceof Refused ? (error.body as { reason: string }).reason : error.message}
    </p>
  ) : pending ? (
    <Reading name={index.slice(index.indexOf(":") + 1)} />
  ) : served.length === 0 ? (
    <p className="sectors-said">No members stated</p>
  ) : null;

  const name = index.slice(index.indexOf(":") + 1);
  let left = name;
  if (!said) {
    const oldest = Math.min(...served.map((row) => row.knowable_utc as number));
    const at = wallParts(zone, oldest * 1000);
    const note = tokens && treemap(rows, OPTS, { w: 1, h: 1 }, tokens).note;
    left = [name, `as of ${at.hour}:${String(at.minute).padStart(2, "0")}`, served.some((row) => row.delayed === true) && "delayed", note].filter(Boolean).join(" · ");
  }
  return (
    <div className="sectors" data-eid="taji-sectors.map">
      <div className="sectors-plot">
        {said ?? (
          <Chart
            label={`${index} members by sector`}
            onPick={(row) => {
              if (!chart) return;
              const post = setSymbol(chart, `equity:${rows.symbol[row]}`);
              void act(post.path, post.body, post.patches ?? []);
            }}
            rows={rows}
            shapes={(size, plot) => treemap(rows, OPTS, size, plot)}
            tip={TIP}
            units={UNITS}
          />
        )}
      </div>
      <footer className="sectors-foot" ref={foot}>
        <span>{left}</span>
        <span className="sectors-key">
          size: index weight
          {tokens &&
            STEPS.map((v) => (
              <span className="sectors-swatch" key={v} style={{ background: cssOf(stepped(v, 1, tokens)) }}>
                {v < 0 ? `−${-v}%` : v > 0 ? `+${v}%` : "0%"}
              </span>
            ))}
        </span>
      </footer>
    </div>
  );
}

export default definePlugin({
  id: "taji-sectors",
  panes: [{ kind: "taji-sectors.map", label: "Sector heatmap", Icon: () => <i />, Body: Map, link: true }],
});
