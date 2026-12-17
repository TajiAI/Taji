import { expect, test } from "bun:test";
import type { components } from "@taji/wire";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import type { AccountRow, LinkNode } from "./account";
import type { BarStatus, Candidate, Draw, Segment } from "./bars";
import type { Limit, LimitsNode, Login } from "./limits";
import type { PositionRow } from "./positions";
import type { Header } from "./socket";
import { heard, onFrame, queryClient, useNode, useNodes } from "./store";
import { read } from "./wire";

type Schemas = components["schemas"];
type Exact<A, B> = (<T>() => T extends A ? 1 : 2) extends <T>() => T extends B ? 1 : 2 ? true : false;
const assertType = <T extends true>(_ok?: T) => {};

test("read and useNode resolve route response types from @taji/wire", () => {
  // Type-only checks (never executed at runtime, verified by `tsc --noEmit`).
  const check = (acct: string, desk: string, cond: boolean) => {
    const root = read("");
    assertType<Exact<Awaited<typeof root>, Schemas["Root"]>>();

    const held = read("held?symbol=AAPL");
    assertType<Exact<Awaited<typeof held>, Schemas["Held"]>>();

    const link = read("link");
    assertType<Exact<Awaited<typeof link>, Schemas["Link"]>>();

    const ui = read("ui");
    assertType<Exact<Awaited<typeof ui>, Schemas["WindowState"]>>();

    const cov = read("data/coverage/equity");
    assertType<Exact<Awaited<typeof cov>, Schemas["ClassCoverage"]>>();

    const ticket = read(`trading/${acct}/ticket`);
    assertType<Exact<Awaited<typeof ticket>, Schemas["Ticket"]>>();

    const bookFills = read("trading/book/fills");
    assertType<Exact<Awaited<typeof bookFills>, Schemas["Fills"]>>();

    const acctFills = read(`trading/${acct}/fills`);
    assertType<Exact<Awaited<typeof acctFills>, Schemas["AccountFills"]>>();

    const view = read(`desk/${desk}/chart/view`);
    assertType<Exact<Awaited<typeof view>, Schemas["ChartView"]>>();

    const payoff = read("options/payoff?legs=AAPL");
    assertType<Exact<Awaited<typeof payoff>, Schemas["PricedSpread"]>>();

    const linkNode = useNode("link");
    assertType<Exact<typeof linkNode.data, Schemas["Link"] | undefined>>();

    const maybeUi = useNode(cond ? "ui" : null);
    assertType<Exact<typeof maybeUi.data, Schemas["WindowState"] | undefined>>();

    const tz = useNode("ui", (u) => u.display_tz);
    assertType<Exact<typeof tz.data, string | undefined>>();

    const ticketNode = useNode(`trading/${acct}/ticket`);
    assertType<Exact<typeof ticketNode.data, Schemas["Ticket"] | undefined>>();

    const many = useNodes(["link"]);
    assertType<Exact<(typeof many)[number]["data"], Schemas["Link"] | undefined>>();

    // @ts-expect-error nonexistent field on a typed route answer must fail type-check
    void linkNode.data?.not_a_wire_field;
  };
  expect(typeof check).toBe("function");
});

test("Header and client node types are bound to @taji/wire schemas", () => {
  assertType<Exact<Limit, Schemas["RateLimit"]>>();
  assertType<Exact<Login, Schemas["LoginRateLimits"]>>();
  assertType<Exact<LimitsNode, Schemas["RateLimits"]>>();
  assertType<Exact<AccountRow, Schemas["LinkedAccount"]>>();
  assertType<Exact<LinkNode, Schemas["Link"]>>();
  assertType<Exact<Segment, Schemas["Segment"]>>();
  assertType<Exact<Draw, Schemas["Draw"]>>();
  assertType<Exact<Candidate, Schemas["ProviderCandidate"]>>();
  assertType<PositionRow extends Schemas["Position"] ? true : false>();

  // Generated frame schemas are assignable to Header, and an invented frame type is rejected.
  const envelope: Schemas["Envelope"] = { type: "changed", seq: 1, paths: [{ path: "ui" }] };
  const beat: Schemas["Beat"] = { type: "beat" };
  const okHeader: Header[] = [envelope, beat];
  // @ts-expect-error unknown frame type must not satisfy Header
  const badHeader: Header = { type: "not_a_kernel_frame", seq: 1 };
  expect(okHeader.length).toBe(2);
  expect(badHeader).toBeDefined();

  // The kernel's ws-market-status fixture conforms to NumberedStatus and BarStatus.
  const fixturePath = resolve(import.meta.dir, "../../../engine/crates/taji/tests/fixtures/wire/ws-market-status.json");
  const statusFixture = JSON.parse(readFileSync(fixturePath, "utf8")) as Schemas["NumberedStatus"];
  const { type: _t, seq: _s, id: _i, symbol: _sym, ...barStatus } = statusFixture;
  const typedStatus: BarStatus = barStatus;
  expect(typedStatus.provider).toBe("alpaca");
});

test("heard() applies typed /ws/live frames (Envelope, Failure, Lagged, RateLimitsChanged)", () => {
  const seen: string[] = [];
  const off = onFrame((event, data) => void seen.push(`${event}:${data.path ?? ""}:${data.err ?? ""}`));
  try {
    queryClient.setQueryData<LimitsNode>(["read", "link/rate_limits"], { logins: [] });

    const envelope: Schemas["Envelope"] = { type: "changed", seq: 10, paths: [{ path: "desks" }] };
    const failure: Schemas["Failure"] = { type: "failed", seq: 11, path: "link", err: "denied" };
    const lagged: Schemas["Lagged"] = { type: "lagged", seq: 12 };
    const limits: Schemas["RateLimitsChanged"] = {
      type: "rate_limits",
      logins: [{ provider: "alpaca", login: "a1", limits: [] }],
    };

    heard(envelope.type, envelope);
    heard(failure.type, failure);
    heard(lagged.type, lagged);
    heard(limits.type, limits);

    expect(seen).toEqual(["changed:desks:", "failed:link:denied", "lagged::"]);
    expect(queryClient.getQueryData<LimitsNode>(["read", "link/rate_limits"])).toEqual({
      logins: [{ provider: "alpaca", login: "a1", limits: [] }],
    });
  } finally {
    off();
    queryClient.clear();
  }
});
