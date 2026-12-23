// The menu's two pure halves: what a terminal sees, and what a typed line means.
// The rest of `taji link` is driven end to end against the fake wire in
// `stdio.test.ts`, one line per field.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import linkedNode from "../../../engine/crates/taji/tests/fixtures/wire/link-linked.json";
import { choose, type Credential, dataLink, FORMS, formState, type Link, linked, menu, remoteForm, voiceLink } from "./link";
import type { Wire } from "./wire";

const PLUGINS = join(import.meta.dir, "../../../plugins");

/** One account row, as `link.accounts` holds it. `tail` is the venue's last four. */
const row = (brokerage: string, live: boolean, tail: string, arm: "sim" | "paper" | "live") => ({
  id: `019a1f3c-0000-7000-8000-00000000000${tail.length}`,
  brokerage,
  live,
  alias: `${brokerage} ${live ? "live" : "paper"}`,
  tail,
  kind: "",
  record: live ? `${brokerage}-live` : brokerage,
  arm,
  state: "bound" as const,
  bound: true,
  reason: null,
  classes: ["equity"],
  allocated_usd: "0",
  strategies: [],
  approvals: false,
  approved: true,
  linked_at: "2026-09-16T00:00:00Z",
  settling: false,
});

/** The kernel's own `link`: an Alpaca paper key, the sim and paper rows, a Databento key at `plan`. */
const LINKED = linkedNode as Link;
const NOTHING: Link = { ...LINKED, venues: {}, accounts: [], data: { databento: null } };
/** The paper row, after the sim row minted at first boot. */
const PAPER = LINKED.accounts[1];

test("the menu numbers every form in declaration order and ends with done", () => {
  expect(menu(NOTHING).split("\n")).toEqual([
    "1  alpaca-paper",
    "2  tradestation-sim",
    "3  databento          not linked",
    "4  massive            not linked",
    "5  fmp                not linked",
    "6  fred               not linked",
    "7  unusual-whales     not linked",
    "8  alpaca-live",
    "9  tradestation-live",
    "10  robinhood-agentic",
    "11  ibkr-paper",
    "12  ibkr-live",
    "13  schwab",
    "14  tradovate-demo",
    "15  tradovate-live",
    "16  alias              rename an account",
    "17  remote             set up in Taji's window",
    "0  done",
  ]);
});

test("every data provider's form is a terminal's too", () => {
  const forms = [...new Bun.Glob("*/taji-plugin.toml").scanSync(PLUGINS)].flatMap((path) => {
    const { link = [] } = Bun.TOML.parse(readFileSync(join(PLUGINS, path), "utf8")) as { link?: { form: string; group: string }[] };
    return link.filter((one) => one.group === "Data providers").map((one) => one.form);
  });
  expect(forms).toContain("fmp");
  for (const form of forms) expect(FORMS[form]).toEqual({ provider: form, method: "data", fields: ["API key"] });
});

test("the menu says what is linked beside the form that linked it", () => {
  const rows = menu(LINKED).split("\n");
  expect(rows[0]).toContain(`linked · ${PAPER.tail}`);
  expect(rows[1]).toBe("2  tradestation-sim");
  // The paper link is not the live form's.
  expect(rows[7]).toBe("8  alpaca-live");
  const live = menu({
    ...LINKED,
    venues: { alpaca: { provider: "alpaca", method: "key", tier: "basic", sealed: { paper: false, live: true }, source: "vault", plans: true } },
    accounts: [row("alpaca", true, "999000001", "live")],
  }).split("\n");
  expect(live[0]).toBe("1  alpaca-paper");
  expect(live[7]).toContain("linked · 999000001");
});

test("each TradeStation form lists only its own env's accounts", () => {
  const link = {
    ...NOTHING,
    venues: { tradestation: { provider: "tradestation", method: "oauth", tier: null, sealed: { paper: true, live: true }, source: "vault", plans: false } },
    accounts: [row("tradestation", false, "SIM1", "paper"), row("tradestation", true, "LIVE1", "live")],
  } as Link;
  expect(formState(link, FORMS["tradestation-sim"]!)).toBe("linked · SIM1");
  expect(formState(link, FORMS["tradestation-live"]!)).toBe("linked · LIVE1");
});

test("the schwab row lists its live accounts and says when the sign-in is due", () => {
  const schwab = (relink: boolean) =>
    menu({
      ...NOTHING,
      venues: { schwab: { provider: "schwab", method: "oauth", tier: null, sealed: { paper: false, live: true }, source: "vault", refresh_by_utc: 1_790_000_000, relink, plans: false } },
      accounts: [row("schwab", true, "999000002", "live")],
    }).split("\n")[12];
  expect(schwab(false)).toBe("13  schwab             linked · 999000002");
  expect(schwab(true)).toBe("13  schwab             linked · 999000002 · sign in again");
});

test("the databento row says whether its key is sealed", () => {
  const sealed = menu({ ...NOTHING, data: { databento: { enabled: true, tier: "plan", expired: false } } });
  expect(sealed.split("\n")[2]).toBe("3  databento          linked");
});

test("a number is its form; done, an empty line and anything else end the loop", () => {
  expect(choose("1")).toBe("alpaca-paper");
  expect(choose(" 2 \n")).toBe("tradestation-sim");
  expect(choose("3")).toBe("databento");
  expect(choose("4")).toBe("massive");
  expect(choose("5")).toBe("fmp");
  expect(choose("6")).toBe("fred");
  expect(choose("7")).toBe("unusual-whales");
  expect(choose("8")).toBe("alpaca-live");
  expect(choose("9")).toBe("tradestation-live");
  expect(choose("10")).toBe("robinhood-agentic");
  expect(choose("11")).toBe("ibkr-paper");
  expect(choose("12")).toBe("ibkr-live");
  expect(choose("13")).toBe("schwab");
  expect(choose("14")).toBe("tradovate-demo");
  expect(choose("15")).toBe("tradovate-live");
  expect(choose("16")).toBe("alias");
  expect(choose("17")).toBe("remote");
  for (const line of ["0", "", "18", "-1", "q"]) expect(choose(line)).toBeNull();
});

/**
 * A wire whose link post answers `answer` a turn later, or once `link/linking` has been read when `held`, and whose
 * `link/linking` reads `linking` meanwhile.
 */
function fake(answer: { status: number; body: unknown }, linking: unknown = null, held = false) {
  const reads: string[] = [];
  let release!: () => void;
  const read1 = new Promise<void>((done) => (release = done));
  const taji: Wire = {
    root: () => Promise.reject(new Error("unused")),
    prove: async () => {},
    async read(path) {
      reads.push(path);
      setTimeout(release, 0);
      return { status: 200, body: linking };
    },
    get: () => Promise.reject(new Error("unused")),
    post: () => Promise.reject(new Error("unused")),
    async verb() {
      await (held ? read1 : new Promise((turn) => setTimeout(turn, 0)));
      return answer;
    },
    changes: () => Promise.reject(new Error("a link waits on no frame")),
  };
  return { taji, reads };
}

const sign = (taji: Wire, onUrl?: (url: string) => void) =>
  linked(taji, "link/venue", "oauth", { venue: "tradestation", key: "k", secret: "s" }, FORMS["tradestation-sim"] as Credential, onUrl);

test("the TradeStation sign-in takes the user's own key and secret", () => {
  expect(FORMS["tradestation-sim"]!.fields).toEqual(["API key", "API secret"]);
});

test("a link answers its verdict in the post: the rows as the node said them, or the refusal word", async () => {
  const rows = [{ id: "tradestation_paper_000098", state: "connecting", bound: false, reason: "connecting to tradestation", settling: false }];
  const landed = await sign(fake({ status: 200, body: { record: "tradestation", venue: "tradestation", accounts: rows, tier: null } }).taji);
  expect(landed).toMatchObject({ ok: true, accounts: rows });
  const refused = await sign(fake({ status: 409, body: { error: "cancelled", record: "tradestation" } }).taji);
  expect(refused).toEqual({ ok: false, err: "cancelled" });
  await expect(sign(fake({ status: 409, body: { error: "linking", record: "alpaca", verb: "venue/link" } }).taji)).rejects.toThrow();
});

test("a sign-in hears the URL the kernel opened once `linking` names its own record", async () => {
  const url = "https://signin.tradestation.com/authorize?x=1";
  const heard: string[] = [];
  const { taji } = fake(
    { status: 504, body: { error: "timeout", record: "tradestation" } },
    { verb: "venue/oauth", record: "tradestation", url, since_utc: 1790726400 },
    true,
  );
  await sign(taji, (said) => heard.push(said));
  expect(heard).toEqual([url]);
  // Another record's link in flight is not this sign-in's page.
  const other = fake(
    { status: 200, body: { accounts: [] } },
    { verb: "venue/link", record: "alpaca", url: null, since_utc: 1790726400 },
  );
  const none: string[] = [];
  await sign(other.taji, (said) => none.push(said));
  expect(none).toEqual([]);
});

/** A data link the kernel refuses `budget_unset` first, then lands; `posts` counts the posts. */
function metered() {
  const answers = [
    { status: 409, body: { error: "budget_unset" } },
    { status: 200, body: { accounts: [] } },
  ];
  let posts = 0;
  const taji: Wire = {
    ...fake({ status: 200, body: null }).taji,
    async verb() {
      return answers[Math.min(posts++, 1)]!;
    },
  };
  return { taji, posts: () => posts };
}

const DATABENTO = FORMS.databento as Credential & { provider: string };

test("a data link waiting on the budget opens the form and posts again once it is set", async () => {
  const { taji, posts } = metered();
  const opened: string[][] = [];
  let polls = 0;
  const verdict = await dataLink(
    taji,
    DATABENTO,
    { key: "db-key" },
    async (args) => {
      opened.push(args);
    },
    async () => ++polls === 3,
    async () => {},
  );
  expect(verdict).toMatchObject({ ok: true });
  expect(opened).toEqual([["--form", "databento"]]);
  expect(polls).toBe(3);
  expect(posts()).toBe(2);
});

test("a data link whose budget is never set exits 1 and posts once", async () => {
  const { taji, posts } = metered();
  await expect(
    dataLink(taji, DATABENTO, { key: "db-key" }, async () => {}, async () => false, async () => {}),
  ).rejects.toMatchObject({ code: 1, message: expect.stringContaining("No data budget") });
  expect(posts()).toBe(1);
});

test("a voice form posts its provider and the key to voice/link, and carries the arm's refusal", async () => {
  const posted: unknown[] = [];
  const kernel = (answer: { status: number; body: unknown }): Wire => ({
    ...fake({ status: 200, body: null }).taji,
    async verb(node: string, verb: string, body: unknown) {
      posted.push([node, verb, body]);
      return answer;
    },
  });
  await voiceLink(kernel({ status: 200, body: { provider: "openai" } }), "openai", "sk-x");
  expect(posted).toEqual([["voice", "link", { provider: "openai", key: "sk-x" }]]);
  const refused = kernel({ status: 502, body: { error: "voice", reason: "Google did not accept that API key." } });
  await expect(voiceLink(refused, "gemini", "bad")).rejects.toMatchObject({
    code: 1,
    message: "link: voice: Google did not accept that API key.",
  });
});

test("a key or a sign-in goes out only once the listener proves it is Taji", async () => {
  const posted: unknown[] = [];
  const gone: Wire = {
    ...fake({ status: 200, body: null }).taji,
    prove: () => Promise.reject(new Error("not this Taji")),
    async verb(...call: unknown[]) {
      posted.push(call);
      return { status: 200, body: { accounts: [] } };
    },
  };
  await expect(voiceLink(gone, "openai", "sk-x")).rejects.toThrow("not this Taji");
  await expect(sign(gone)).rejects.toThrow("not this Taji");
  await expect(dataLink(gone, DATABENTO, { key: "db-key" })).rejects.toThrow("not this Taji");
  expect(posted).toEqual([]);
});

test("taji link remote asks the window to open the tailscale form and posts nothing", async () => {
  const opened: string[][] = [];
  const posts: unknown[] = [];
  const taji = { ...fake({ status: 200, body: null }).taji, verb: async (...call: unknown[]) => void posts.push(call) } as unknown as Wire;
  await remoteForm(taji, async (args) => void opened.push(args));
  expect(opened).toEqual([["--form", "tailscale"]]);
  expect(posts).toEqual([]);
});
