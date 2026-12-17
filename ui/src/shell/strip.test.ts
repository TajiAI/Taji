import { expect, test } from "bun:test";
import { said } from "./strip";

const reads = (nodes: Record<string, unknown>) => (path: string) => nodes[path];
const account = (state: string) => ({ state });

test("link and link/vault read bound accounts and held sources over every one listed", () => {
  const link = { accounts: [account("bound"), account("connecting"), account("bound")], data: { polygon: { enabled: true }, fred: null, tradier: { enabled: false } } };
  for (const path of ["link", "link/vault"]) expect(said(path, reads({ link }))).toBe("connected 4 of 6");
});

test("a source an account is bound through counts once: one Robinhood account is 1 of 1", () => {
  const link = { accounts: [{ state: "bound", brokerage: "robinhood" }], data: { robinhood: { enabled: true } } };
  expect(said("link", reads({ link }))).toBe("connected 1 of 1");
});

test("data/hub, data/liveness and link/data read live upstreams over all", () => {
  const liveness = { upstreams: [{ state: "live" }, { state: "dialing" }, { state: "live" }, { state: "lapsed" }] };
  for (const path of ["data/hub", "data/liveness", "link/data"]) expect(said(path, reads({ "data/liveness": liveness }))).toBe("2 of 4 feeds live");
});

test("an acted event reads its title; a placed one with who sent it; any other nothing", () => {
  const log = (row: object) => reads({ events: { rows: [{ kind: "filled", title: "old" }, row] } });
  expect(said("events", log({ kind: "acted", title: "add alert" }))).toBe("add alert");
  expect(said("events", log({ kind: "placed", title: "Buy 1 NQ", sent_by: "you" }))).toBe("Buy 1 NQ · sent by you");
  expect(said("events", log({ kind: "filled", title: "Filled" }))).toBeNull();
});

const card = (more: object = {}) => ({ rows: [{ all: { n: 34 }, events: 40 }], variant: 1, variants: 1, not_point_in_time: null, ...more });
const study = "desk/a/studies/s1";

test("a running study reads symbols done of all", () => {
  expect(said(study, reads({ [study]: { state: "running", done: 3, of: 12, card: null } }))).toBe("testing · 3 of 12 symbols");
});

test("a done study reads the card head's n, point-in-time and its seconds", () => {
  const run = { state: "done", done: 12, of: 12, card: card(), elapsed_ms: 1449 };
  expect(said(study, reads({ [study]: run }))).toBe("34 events · point-in-time · 1.4 s");
});

test("a done variant names its place; an input not point-in-time drops the claim", () => {
  const run = { state: "done", card: card({ variant: 2, variants: 2, not_point_in_time: "earnings revisions" }), elapsed_ms: 900 };
  expect(said(study, reads({ [study]: run }))).toBe("34 events · variant 2 of 2 · 0.9 s");
});

test("an agent's draft reads the fixed line; the hand's nothing", () => {
  const draft = "trading/acct/draft";
  expect(said(draft, reads({ [draft]: { actor: { Agent: { session_id: "s", rationale: "" } } } }))).toBe("drawn by your agent · placed only by you");
  expect(said(draft, reads({ [draft]: { actor: { session_id: "s", rationale: "" } } }))).toBe("drawn by your agent · placed only by you");
  expect(said(draft, reads({ [draft]: { actor: "human" } }))).toBeNull();
  expect(said(draft, reads({ [draft]: null }))).toBeNull();
});

test("a path the readout does not take, or a node not yet read, says nothing", () => {
  expect(said("desk/a/layout", reads({}))).toBeNull();
  expect(said("link", reads({}))).toBeNull();
  expect(said("desk/a/studies", reads({}))).toBeNull();
});
