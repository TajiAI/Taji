import { expect, test } from "bun:test";
import { HOLD_MS, heard, QUIET, said, strip } from "./strip";

const reads = (nodes: Record<string, unknown>) => (path: string) => nodes[path];
const account = (state: string) => ({ state });

test("link and link/vault light keys: bound accounts and held sources over every one listed", () => {
  const link = { accounts: [account("bound"), account("connecting"), account("bound")], data: { polygon: { enabled: true }, fred: null, tradier: { enabled: false } } };
  for (const path of ["link", "link/vault"]) expect(said(path, reads({ link }))).toEqual({ lit: "keys", readout: "connected 4 of 6" });
});

test("data/hub, data/liveness and link/data light data: live upstreams over all", () => {
  const liveness = { upstreams: [{ state: "live" }, { state: "dialing" }, { state: "live" }, { state: "lapsed" }] };
  for (const path of ["data/hub", "data/liveness", "link/data"]) expect(said(path, reads({ "data/liveness": liveness }))).toEqual({ lit: "data", readout: "2 of 4 feeds live" });
});

test("an acted event lights figures with its title; a placed one orders with who sent it; any other none", () => {
  const log = (row: object) => reads({ events: { rows: [{ kind: "filled", title: "old" }, row] } });
  expect(said("events", log({ kind: "acted", title: "add alert" }))).toEqual({ lit: "figures", readout: "add alert" });
  expect(said("events", log({ kind: "placed", title: "Buy 1 NQ", sent_by: "you" }))).toEqual({ lit: "orders", readout: "Buy 1 NQ · sent by you" });
  expect(said("events", log({ kind: "filled", title: "Filled" }))).toBeNull();
});

const card = (more: object = {}) => ({ rows: [{ all: { n: 34 }, events: 40 }], variant: 1, variants: 1, not_point_in_time: null, ...more });
const study = "desk/a/studies/s1";

test("a running study lights tests with symbols done of all", () => {
  expect(said(study, reads({ [study]: { state: "running", done: 3, of: 12, card: null } }))).toEqual({ lit: "tests", readout: "testing · 3 of 12 symbols" });
});

test("a done study reads the card head's n, point-in-time and its seconds", () => {
  const run = { state: "done", done: 12, of: 12, card: card(), elapsed_ms: 1449 };
  expect(said(study, reads({ [study]: run }))).toEqual({ lit: "tests", readout: "34 events · point-in-time · 1.4 s" });
});

test("a done variant names its place; an input not point-in-time drops the claim", () => {
  const run = { state: "done", card: card({ variant: 2, variants: 2, not_point_in_time: "earnings revisions" }), elapsed_ms: 900 };
  expect(said(study, reads({ [study]: run }))?.readout).toBe("34 events · variant 2 of 2 · 0.9 s");
});

test("an agent's draft lights orders with the fixed line; the hand's lights nothing", () => {
  const draft = "trading/acct/draft";
  expect(said(draft, reads({ [draft]: { actor: { Agent: { session_id: "s", rationale: "" } } } }))).toEqual({ lit: "orders", readout: "drawn by your agent · placed only by you" });
  expect(said(draft, reads({ [draft]: { actor: { session_id: "s", rationale: "" } } }))?.lit).toBe("orders");
  expect(said(draft, reads({ [draft]: { actor: "human" } }))).toBeNull();
  expect(said(draft, reads({ [draft]: null }))).toBeNull();
});

test("a path no segment takes, or a node not yet read, says nothing", () => {
  expect(said("desk/a/layout", reads({}))).toBeNull();
  expect(said("link", reads({}))).toBeNull();
  expect(said("desk/a/studies", reads({}))).toBeNull();
});

test("the newest word lights its segment for the hold, then none; its readout stays until replaced", () => {
  let held = heard(QUIET, { lit: "keys", readout: "connected 1 of 2" }, 1000);
  held = heard(held, null, 1200);
  expect(strip(held, 1000 + HOLD_MS - 1, false)).toEqual({ lit: "keys", readout: "connected 1 of 2", busy: false });
  expect(strip(held, 1000 + HOLD_MS, false)).toEqual({ lit: null, readout: "connected 1 of 2", busy: false });
  held = heard(held, { lit: "tests", readout: "testing · 1 of 4 symbols" }, 5000);
  expect(strip(held, 5100, true)).toEqual({ lit: "tests", readout: "testing · 1 of 4 symbols", busy: true });
  expect(strip(QUIET, 0, false)).toEqual({ lit: null, readout: "", busy: false });
});
