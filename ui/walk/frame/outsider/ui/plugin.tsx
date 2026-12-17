// `outsider`'s framed pane (`frame_gate.sh`): its own product `outsider.levels` of `index:$TOY`, January 2024's rows,
// then the newest row its stream sends; the `refused` row's probes, each a call its manifest does not grant, showing
// the status and error it was answered; and for the `keys` row, every chord taken (`preventDefault`) and a button
// showing what the host's symbol search picked.
import { useEffect, useState } from "react";
import { definePlugin, getProduct, pickSymbol, read, Refused, useProduct, useTicks, verb, type Product, type RowsBody } from "@taji/plugin";

const ITEM = "index:$TOY";
const PRODUCT = "outsider.levels";
const HISTORY = new URLSearchParams({ symbols: ITEM, from: "2024-01-01", to: "2024-02-01" }).toString();
type Level = { ts_utc: number; price: string; size: number | null };

/** Each probe: an order's place, the `link` node, a product it does not read, another plugin's verb. */
const PROBES: Record<string, () => Promise<{ status: number; body: unknown }>> = {
  place: () => verb("trading/taji_sim/draft/place", {}),
  link: () => read("link").then((body) => ({ status: 200, body })),
  quotes: () => getProduct("quotes" as Product, `symbols=${ITEM}`).then((body) => ({ status: 200, body })),
  say: () => verb("echo/say", { text: "from outsider" }),
};

function Probe({ name }: { name: string }) {
  const [said, setSaid] = useState("");
  const run = () =>
    PROBES[name]!().then(
      ({ status, body }) => setSaid(`${status} ${(body as { error?: string } | null)?.error ?? ""}`.trim()),
      (e: unknown) => setSaid(e instanceof Refused ? `${e.status} ${(e.body as { error?: string }).error}` : String(e)),
    );
  return (
    <p>
      <button type="button" data-eid={`outsider.probe.${name}`} onClick={() => void run()}>
        {name}
      </button>
      <span data-eid={`outsider.probe.${name}.said`}>{said}</span>
    </p>
  );
}

function Pick() {
  const [picked, setPicked] = useState("");
  return (
    <p>
      <button type="button" data-eid="outsider.pick" onClick={() => void pickSymbol().then((item) => setPicked(item ?? "dismissed"), (e: unknown) => setPicked(String(e)))}>
        pick
      </button>
      <span data-eid="outsider.pick.said">{picked}</span>
    </p>
  );
}

function Levels() {
  useEffect(() => {
    const take = (e: KeyboardEvent) => (e.metaKey || e.ctrlKey || e.altKey) && e.preventDefault();
    document.addEventListener("keydown", take);
    return () => document.removeEventListener("keydown", take);
  }, []);
  const history = useProduct<RowsBody>(PRODUCT, HISTORY);
  const live = useTicks(PRODUCT, ITEM);
  const rows = (history.data?.rows ?? []) as Level[];
  const row = (level: Level, eid: string) => (
    <tr key={eid} data-eid={eid}>
      <td>{level.ts_utc}</td>
      <td>{level.price}</td>
      <td>{level.size ?? "-"}</td>
    </tr>
  );
  // The table last: it grows as its rows land, and a button below it would move under a gate's click.
  return (
    <>
      {Object.keys(PROBES).map((name) => (
        <Probe key={name} name={name} />
      ))}
      <Pick />
      <table data-eid="outsider.levels">
        <tbody>
          {rows.map((level, i) => row(level, `outsider.levels.history.${i}`))}
          {(live.rows as Level[]).map((level, i) => row(level, `outsider.levels.live.${i}`))}
        </tbody>
      </table>
    </>
  );
}

export default definePlugin({ id: "outsider", panes: [{ kind: "outsider.levels", label: "Levels", Icon: () => <i />, Body: Levels }] });
