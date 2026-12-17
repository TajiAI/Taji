// The film's call-wall study on the planted gap, run once per kernel and its id kept on `Film`, so a chapter after ch4 runs alone:
// price crossing up `fake.levels`' call wall on FAKEGAP's 5m closes, a hit a close back under it within six bars, split three ways,
// with the days most like today (`engine/crates/taji-open/tests/headless/generative.rs` `call_wall_spec`).
import type { components } from "@taji/wire";
import { act } from "./agent";
import type { Film } from "./run";

type StudyRun = components["schemas"]["StudyRun"];

const GAP = "equity:FAKEGAP";
/** A whole regular session, seconds: the gap's sessions skip early closes. */
const SESSION_S = 390 * 60;

const wall = { name: "fake.levels", column: "call_wall" };
const net = { name: "fake.levels", column: "net" };
const fake = { close: { symbol: "equity:FAKE" } };

/** The spec over the gap's sessions: `fake.levels` holds one row at each session's open. */
const spec = (from: number, to: number) => ({
  events: { trigger: { symbol: GAP, when: "crosses_up", of: "price", price: { product: wall }, interval: "5m", session: "regular" }, timeframe: "5m" },
  measure: { path: { span: [0, 6] } },
  hit: { touches: { level: { column: "call_wall" }, closes: "below" } },
  from_utc: from,
  to_utc: to,
  bins: 0.25,
  splits: [{ of: { product: net }, above: 0, as: ["Positive gamma", "Negative gamma"] }, { of: "time", above: 4 }, { of: fake, above: 0 }],
  near: [
    { as: "regime", of: { product: net } },
    { as: "distance to the wall", of: { distance: wall } },
    { as: "time", of: "time" },
    { as: "VIX", of: fake },
    { as: "overnight gap", of: "gap" },
    { as: "trend", of: { trend: 12 } },
  ],
});

/** The study's id on `film.desk`, run there by the agent the first time and ended `done`; a run that does not end done is an assert. */
export async function callWall(film: Film): Promise<string> {
  if (film.study) return film.study;
  const opens = (await film.get(`fake.levels?symbols=${GAP}&from=0`)).map((row) => Number(row.ts_utc));
  if (opens.length === 0) throw new Error(`fake.levels serves no ${GAP} rows`);
  const [ran] = await act("Does the call wall hold?", [{ route: `verb/desk/${film.desk}/studies/run`, body: spec(opens[0]!, opens.at(-1)! + SESSION_S) }], { during: () => film.working("studies/run") });
  const id = (ran!.body as { id?: string } | null)?.id;
  if (!id) throw new Error(`studies/run answered ${ran!.status} ${JSON.stringify(ran!.body).slice(0, 300)}`);
  film.study = id;
  await film.see("the call-wall study to end done", async () => {
    const run = await film.read<StudyRun>(`desk/${film.desk}/studies/${id}`);
    return run.state === "done" ? true : `state ${run.state}${run.reason ? `: ${run.reason}` : ""}`;
  });
  return id;
}
