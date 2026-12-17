import { describe, expect, test } from "bun:test";
import {
  handedOf,
  standing,
  walked,
  yoursOf,
  type Flow,
  type FlowAt,
  type FlowsNode,
  type FlowStep,
  type Hand,
} from "./flows";

const step = (kind: FlowStep["kind"], yours = false, extra: Partial<FlowStep> = {}): FlowStep => ({
  id: kind,
  kind,
  title: kind,
  say: "",
  open: null,
  fails: [],
  done: false,
  yours,
  ...extra,
});

const flow = (over: Partial<Flow> = {}): Flow => ({
  title: "Provider",
  plugin: "prov",
  form: "prov.api",
  prompt: null,
  steps: [],
  carried: [],
  done: false,
  at: null,
  after: null,
  after_open: null,
  can: null,
  hand: null,
  ...over,
});

const at = (stepId: string): FlowAt => ({ step: stepId, word: null, say: null, detail: null, until_utc: null });

const hand = (state: Hand["state"], name = "Claude Code"): Hand => ({ session: "s1", agent: "claude", name, state, why: null, last: null, flow: null });

describe("yoursOf", () => {
  const cases: [string, FlowStep, boolean][] = [
    ["kernel yours=true on do", step("do", true), true],
    ["kernel yours=true on pair", step("pair", true), true],
    ["type step even when yours=false", step("type", false), true],
    ["type step when yours=true", step("type", true), true],
    ["do step when yours=false", step("do", false), false],
    ["vault step when yours=false", step("vault", false), false],
    ["pair step when yours=false", step("pair", false), false],
    ["sign_in step when yours=false", step("sign_in", false), false],
  ];

  test.each(cases)("%s", (_label, s, expected) => {
    expect(yoursOf(s)).toBe(expected);
  });
});

describe("standing", () => {
  const s1 = step("do", false, { id: "s1", done: true });
  const s2 = step("do", false, { id: "s2", done: true });
  const s3 = step("type", false, { id: "s3", done: true });

  test("done flow with do, do, type stands on type", () => {
    expect(standing(flow({ done: true, steps: [s1, s2, s3] }))?.id).toBe("s3");
  });

  test("done flow with all do steps stands on the last", () => {
    expect(standing(flow({ done: true, steps: [s1, s2] }))?.id).toBe("s2");
  });

  test("done flow with at set stands on at's step", () => {
    expect(standing(flow({ done: true, at: at("s1"), steps: [s1, s2, s3] }))?.id).toBe("s1");
  });

  test("empty done flow stands on null", () => {
    expect(standing(flow({ done: true, steps: [] }))).toBeNull();
  });

  test("a flow nowhere whose first step can fail stands nowhere, though a later step cannot", () => {
    const steps = [step("do", true, { id: "account", fails: ["signed_out"] }), step("do", true, { id: "secure" })];
    expect(standing(flow({ steps }))).toBeNull();
  });
});

describe("walked", () => {
  const s1 = step("do", false, { id: "s1", done: true });
  const s2 = step("do", false, { id: "s2", done: true });
  const s3 = step("type", false, { id: "s3", done: true });

  test("done flow with at null marks steps before standing done and from standing on not done", () => {
    const f = flow({ done: true, at: null, steps: [s1, s2, s3] });
    expect(walked(f, s3).map((s) => s.done)).toEqual([true, true, false]);
  });

  test("done flow with at set keeps steps as served", () => {
    const f = flow({ done: true, at: at("s1"), steps: [s1, s2, s3] });
    expect(walked(f, s1).map((s) => s.done)).toEqual([true, true, true]);
  });

  test("not-done flow keeps steps as served", () => {
    const f = flow({ done: false, at: null, steps: [{ ...s1, done: true }, { ...s2, done: false }] });
    expect(walked(f, s2).map((s) => s.done)).toEqual([true, false]);
  });

  test("null stand keeps steps as served", () => {
    const f = flow({ done: true, at: null, steps: [s1, s2] });
    expect(walked(f, null).map((s) => s.done)).toEqual([true, true]);
  });
});

describe("handedOf", () => {
  const a = flow({ plugin: "alpaca", form: "alpaca.paper", hand: null });
  const b = flow({ plugin: "alpaca", form: "alpaca.live", hand: hand("working") });
  const c = flow({ plugin: "alpaca", form: "alpaca.other", hand: hand("stopped") });
  const d = flow({ plugin: "discord", form: "discord.bot", hand: hand("asking") });

  test("returns null when flows is undefined or no flow of plugin has a hand", () => {
    expect(handedOf(undefined, "alpaca")).toBeNull();
    expect(handedOf({ [a.form]: a, [d.form]: d }, "alpaca")).toBeNull();
  });

  test("returns the first flow of plugin with a hand", () => {
    const flows: FlowsNode = { [a.form]: a, [b.form]: b, [c.form]: c, [d.form]: d };
    expect(handedOf(flows, "alpaca")?.form).toBe("alpaca.live");
    expect(handedOf(flows, "discord")?.form).toBe("discord.bot");
  });
});
