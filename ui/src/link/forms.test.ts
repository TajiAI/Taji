import { expect, test } from "bun:test";
import type { LinkNode } from "@taji/plugin";
import served from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";
import {
  formOf,
  linkPost,
  refusal,
  settled,
  steps,
  vaultOf,
  linkFailed,
  deviceOnly,
  isFree,
  type FormsNode,
} from "./forms";
import { named, setProviders } from "@taji/kit/link/forms";

const FORMS = (served as unknown as FormsNode).forms;
const at = (form: string) => FORMS.find((one) => one.form === form)!;
const post = (form: string, typed: Record<string, string>, again = false) => linkPost(at(form), typed, again);

const vault = (state: LinkNode["vault"]["state"]): LinkNode["vault"] => ({
  state,
  locks_at: null,
  ttl_hours: null,
  device: { kind: null, enrolled: false, bound: false },
});

const link = (over: Partial<LinkNode>): LinkNode => ({
  vault: vault("unlocked"),
  venues: {},
  accounts: [],
  data: { databento: null },
  data_budget: null,
  metered: [],
  prefer: { orders: {}, data: {}, routing: "auto" },
  linking: { verb: null, record: null, url: null, since_utc: null },
  last: { verb: null, record: null, at_utc: null, ok: null, err: null, reason: null, accounts: null },
  ...over,
});

test("the vault form is mint, unlock or rekey by the vault's state", () => {
  expect(steps("vault", "unsealed")).toEqual(["mint"]);
  expect(steps("vault", "locked")).toEqual(["unlock"]);
  expect(steps("vault", "unlocked")).toEqual(["rekey"]);
});

test("a provider on a closed vault opens it first, and alone on an open one", () => {
  expect(steps("alpaca-paper", "unsealed")).toEqual(["mint", "provider"]);
  expect(steps("databento", "locked")).toEqual(["unlock", "provider"]);
  expect(steps("robinhood-agentic", "unlocked")).toEqual(["provider"]);
});

test("a vault state the page does not know reads as unsealed", () => {
  expect(vaultOf(undefined)).toBe("unsealed");
  expect(vaultOf(link({ vault: vault("locked") }))).toBe("locked");
  expect(vaultOf(link({ vault: vault("sideways" as LinkNode["vault"]["state"]) }))).toBe("unsealed");
});

test("each form posts its own verb", () => {
  expect(post("alpaca-paper", { key: "PKEXAMPLE", secret: "s" })).toEqual({
    route: "link/venue/link",
    body: { venue: "alpaca", env: "paper", key: "PKEXAMPLE", secret: "s" },
  });
  expect(post("alpaca-live", { key: "k", secret: "s" }).body.env).toBe("live");
  expect(post("tradestation-sim", { key: "k", secret: "s" })).toEqual({
    route: "link/venue/oauth",
    body: { venue: "tradestation", key: "k", secret: "s" },
  });
  expect(post("schwab", { key: "k", secret: "s" })).toEqual({
    route: "link/venue/oauth",
    body: { venue: "schwab", key: "k", secret: "s", callback: "https://127.0.0.1:8182" },
  });
  // The re-link sends nothing typed: the kernel takes the sealed record's.
  expect(post("schwab", { key: "k", secret: "s" }, true)).toEqual({ route: "link/venue/oauth", body: { venue: "schwab" } });
  expect(post("schwab", { key: "k", secret: "s", callback: " https://127.0.0.1:8443/cb " }).body.callback).toBe(
    "https://127.0.0.1:8443/cb",
  );
  expect(post("robinhood-agentic", {})).toEqual({ route: "link/venue/start", body: { venue: "robinhood-agentic" } });
  expect(post("robinhood-web", {})).toEqual({ route: "link/venue/start", body: { venue: "robinhood-web" } });
  expect(at("robinhood-web")).toMatchObject({ kind: "start", record: "robinhood-web", handoff: true });
  expect(post("ibkr-paper", {})).toEqual({ route: "link/venue/link", body: { venue: "ibkr", env: "paper" } });
  expect(post("ibkr-live", {})).toEqual({ route: "link/venue/link", body: { venue: "ibkr", env: "live", live: true } });
  expect(post("tradovate-demo", { name: "u", password: "p", cid: "7", sec: "s" })).toEqual({
    route: "link/venue/link",
    body: { venue: "tradovate", env: "paper", name: "u", password: "p", cid: "7", sec: "s" },
  });
  expect(post("tradovate-live", {}).body.env).toBe("live");
  expect(post("databento", { key: "db-EXAMPLE" })).toEqual({
    route: "link/data/link",
    body: { provider: "databento", key: "db-EXAMPLE" },
  });
  expect(post("fred", { key: "fred-EXAMPLE" })).toEqual({
    route: "link/data/link",
    body: { provider: "fred", key: "fred-EXAMPLE" },
  });
});

test("a link settles off its own record's last outcome since the post, once it is no longer in flight", () => {
  const posted = Date.parse("2026-09-25T23:01:30Z");
  const last = (record: string, err: string | null = null, at_utc = "2026-09-25T23:01:40Z") =>
    link({ last: { verb: "venue/link", record, at_utc, ok: err === null, err, reason: null, accounts: [] } });
  expect(settled(at("alpaca-paper").record, last("alpaca"), posted)).toEqual({ ok: true, err: null });
  expect(settled(at("tradestation-sim").record, last("tradestation", "cancelled"), posted)).toEqual({ ok: false, err: "cancelled" });
  expect(settled(at("robinhood-agentic").record, last("robinhood-agentic"), posted)).toEqual({ ok: true, err: null });
  // Another record's outcome is not this one's.
  expect(settled(at("alpaca-live").record, last("alpaca"), posted)).toBeNull();
  expect(settled(at("ibkr-paper").record, last("alpaca"), posted)).toBeNull();
  expect(settled(at("tradovate-live").record, last("tradovate"), posted)).toBeNull();
  expect(settled(at("tradovate-live").record, last("tradovate-live"), posted)).toEqual({ ok: true, err: null });
  // An outcome from before the post is an earlier link's; the post's own second counts.
  expect(settled(at("ibkr-paper").record, last("ibkr", null, "2026-09-25T23:00:00Z"), posted)).toBeNull();
  expect(settled(at("ibkr-paper").record, last("ibkr", null, "2026-09-25T23:01:30Z"), posted + 600)).toEqual({ ok: true, err: null });
  // Still in flight: no verdict yet, whatever `last` says.
  const flying = link({
    linking: { verb: "venue/oauth", record: "tradestation", url: null, since_utc: "2026-09-25T23:01:30Z" },
    last: { verb: "venue/oauth", record: "tradestation", at_utc: "2026-09-25T23:01:40Z", ok: false, err: "denied", reason: null, accounts: [] },
  });
  expect(settled(at("tradestation-sim").record, flying, posted)).toBeNull();
  expect(settled(at("tradestation-sim").record, link({}), posted)).toBeNull();
  // A data key is no ceremony: its answer is its verdict.
  expect(settled(at("databento").record, last("databento"), posted)).toBeNull();
  // Robinhood web's post only opens Chrome; `link.ts` posts the pair, whose verdict is `last`.
  expect(settled(at("robinhood-web").record, last("robinhood-web"), posted)).toEqual({ ok: true, err: null });
  expect(settled(at("robinhood-web").record, last("robinhood-web", "rejected"), posted)).toEqual({ ok: false, err: "rejected" });
  // A relink over a live sign-in waits for its own verdict, not the record already held.
  const relink = link({
    data: { databento: null, "robinhood-web": { enabled: true, tier: null, expired: false } },
    last: { verb: "data/link", record: "robinhood-web", at_utc: "2026-09-25T23:00:00Z", ok: true, err: null, reason: null, accounts: [] },
  });
  expect(settled(at("robinhood-web").record, relink, posted)).toBeNull();
});

// The `plugins` rows a window reads, trimmed to what the map holds.
const ROWS = [
  { id: "schwab", name: "Schwab" },
  { id: "tradovate", name: "Tradovate" },
  { id: "robinhood-agentic", name: "Robinhood Agentic" },
  { id: "robinhood-web", name: "Robinhood Web" },
  { id: "fred", name: "FRED", free: true },
];

test("board rows map to their doors and their names", () => {
  setProviders(ROWS);
  expect(formOf("alpaca", FORMS)).toBe("alpaca-paper");
  expect(formOf("robinhood-agentic", FORMS)).toBe("robinhood-agentic");
  expect(formOf("tradestation", FORMS)).toBe("tradestation-sim");
  expect(formOf("schwab", FORMS)).toBe("schwab");
  expect(named("schwab")).toBe("Schwab");
  expect(formOf("tradovate", FORMS)).toBe("tradovate-demo");
  expect(named("tradovate")).toBe("Tradovate");
  expect(formOf("acme", FORMS)).toBeNull();
  expect(named("robinhood-agentic")).toBe("Robinhood Agentic");
  expect(formOf("robinhood-web", FORMS)).toBe("robinhood-web");
  expect(named("robinhood-web")).toBe("Robinhood Web");
  expect(at("robinhood-web").waiting).toBe("Waiting for browser sign-in");
  expect(at("robinhood-agentic").waiting).toBe("Waiting for Robinhood");
  expect(at("ibkr-paper").waiting).toBe("Looking for IB Gateway");
  expect(at("schwab").waiting).toBeNull();
  expect(named("acme")).toBe("acme");
  expect(formOf("fred", FORMS)).toBe("fred");
  expect(named("fred")).toBe("FRED");
  expect(named("store")).toBe("Store");
});

test("a row is free when its plugin row says so, and a name follows the rows as they arrive", () => {
  setProviders(ROWS);
  expect([isFree("fred"), isFree("schwab"), isFree("acme")]).toEqual([true, false, false]);
  setProviders([{ id: "schwab", name: "Schwab Brokerage", free: true }]);
  expect([named("schwab"), isFree("schwab"), named("fred")]).toEqual(["Schwab Brokerage", true, "fred"]);
});

test("a refusal prints the kernel's word, never a bare number unless there is none", () => {
  expect(refusal(409, { error: "wrong_password", reason: "wrong password" })).toBe("Wrong password");
  expect(refusal(409, { error: "vault", reason: "the vault would not open" })).toBe("The vault would not open");
  expect(refusal(409, { error: "linking", record: "tradestation" })).toBe("Another link is in flight: tradestation");
  expect(refusal(500, null)).toBe("HTTP 500");
});

test("a refusal is the kernel's reason, sentence-cased, else its word; a link in flight names its record", () => {
  expect(refusal(400, { error: "bad_ask", reason: "no venue zzz" })).toBe("No venue zzz");
  expect(refusal(409, { error: "not_running" })).toBe("Not_running");
  expect(refusal(409, { error: "linking", record: "tradestation", verb: "venue/start" })).toBe("Another link is in flight: tradestation");
  expect(refusal(500, null)).toBe("HTTP 500");
});

test("a failed link's tagged 409 is the flow's `at` to say, none here; any other refusal prints as itself", () => {
  expect(linkFailed(409, { error: "rejected", reason: "Key not found.", record: "massive" })).toBeNull();
  expect(linkFailed(409, { error: "cancelled", record: "tradestation" })).toBeNull();
  expect(linkFailed(409, { error: "linking", record: "tradestation", verb: "venue/start" })).toBe("Another link is in flight: tradestation");
  expect(linkFailed(400, { error: "bad_ask", reason: "no venue zzz" })).toBe("No venue zzz");
  expect(linkFailed(502, { error: "channel", reason: "url must be https" })).toBe("Url must be https");
});

test("a form whose sign-in returns to the device's browser is the device's alone, as is the pairing form", () => {
  const needing = FORMS.filter((one) => deviceOnly(one) === "sign_in").map((one) => one.form);
  expect(needing.sort()).toEqual(["robinhood-agentic", "robinhood-web", "schwab", "tradestation-live", "tradestation-sim"]);
  expect(FORMS.filter((one) => !needing.includes(one.form)).every((one) => deviceOnly(one) === null)).toBe(true);
  expect(deviceOnly({ ...at("fred"), post: { route: "remote/link", body: {} } })).toBe("pair");
  expect(deviceOnly({ ...at("schwab"), post: { route: "remote/link", body: {} } })).toBe("pair");
});
