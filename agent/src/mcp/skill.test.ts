import { afterAll, expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { relaySkill } from "./skill";

const made: string[] = [];
afterAll(() => made.forEach((dir) => rmSync(dir, { recursive: true, force: true })));

/** A home whose Taji home laid `digest` and whose Claude Code copy says `said`, its digest `stamped` (none when null). */
function home(digest: string | null, said: string | null, stamped: string | null = null): string {
  const at = mkdtempSync(join(tmpdir(), "taji-skill-"));
  made.push(at);
  const taji = join(at, ".taji");
  mkdirSync(join(taji, "skills", "taji", "references"), { recursive: true });
  writeFileSync(join(taji, "skills", "taji", "SKILL.md"), "current");
  writeFileSync(join(taji, "skills", "taji", "references", "data.md"), "data");
  if (digest !== null) writeFileSync(join(taji, "digest"), digest);
  if (said !== null) {
    const copy = join(at, ".claude", "skills", "taji");
    mkdirSync(copy, { recursive: true });
    writeFileSync(join(copy, "SKILL.md"), said);
    writeFileSync(join(copy, "gone.md"), "an older install's file");
    if (stamped !== null) writeFileSync(join(copy, "digest"), stamped);
  }
  return at;
}

const copy = (at: string, file: string) => join(at, ".claude", "skills", "taji", file);

test("a copy laid from another digest is laid again, whole, and stamped", () => {
  for (const stamped of [null, "old"]) {
    const at = home("new", "stale", stamped);
    expect(relaySkill({}, at)).toBe(true);
    expect(readFileSync(copy(at, "SKILL.md"), "utf8")).toBe("current");
    expect(readFileSync(copy(at, "references/data.md"), "utf8")).toBe("data");
    expect(existsSync(copy(at, "gone.md"))).toBe(false);
    expect(readFileSync(copy(at, "digest"), "utf8")).toBe("new");
    expect(relaySkill({}, at)).toBe(false);
  }
});

test("the shared ~/.agents copy is laid again beside Claude Code's, and only where it exists", () => {
  const at = home("new", "stale", "old");
  const shared = join(at, ".agents", "skills", "taji");
  mkdirSync(shared, { recursive: true });
  writeFileSync(join(shared, "SKILL.md"), "stale");
  writeFileSync(join(shared, "gone.md"), "an older install's file");
  expect(relaySkill({}, at)).toBe(true);
  expect(readFileSync(join(shared, "SKILL.md"), "utf8")).toBe("current");
  expect(readFileSync(join(shared, "references/data.md"), "utf8")).toBe("data");
  expect(existsSync(join(shared, "gone.md"))).toBe(false);
  expect(readFileSync(join(shared, "digest"), "utf8")).toBe("new");
  expect(relaySkill({}, at)).toBe(false);

  const only = home("new", null);
  mkdirSync(join(only, ".agents", "skills", "taji"), { recursive: true });
  writeFileSync(join(only, ".agents", "skills", "taji", "SKILL.md"), "stale");
  expect(relaySkill({}, only)).toBe(true);
  expect(readFileSync(join(only, ".agents", "skills", "taji", "SKILL.md"), "utf8")).toBe("current");
  expect(existsSync(join(only, ".claude"))).toBe(false);
});

test("a copy of the home's digest, no copy, or no home digest lays nothing", () => {
  const current = home("new", "kept", "new");
  expect(relaySkill({}, current)).toBe(false);
  expect(readFileSync(copy(current, "SKILL.md"), "utf8")).toBe("kept");

  const none = home("new", null);
  expect(relaySkill({}, none)).toBe(false);
  expect(existsSync(join(none, ".claude"))).toBe(false);

  const dev = home(null, "kept");
  expect(relaySkill({}, dev)).toBe(false);
  expect(readFileSync(copy(dev, "SKILL.md"), "utf8")).toBe("kept");
});

test("TAJI_HOME names the Taji home", () => {
  const at = home("new", "stale");
  expect(relaySkill({ TAJI_HOME: join(at, "elsewhere") }, at)).toBe(false);
  expect(relaySkill({ TAJI_HOME: join(at, ".taji") }, at)).toBe(true);
});

// The skill loads whole into a session's context: about 5,000 tokens at most.
test("SKILL.md stays within 20,000 bytes", () => {
  expect(readFileSync(join(import.meta.dir, "../../skills/taji/SKILL.md")).byteLength).toBeLessThanOrEqual(20_000);
});

// `engine/crates/taji/src/resources.rs` (`lay_plugins_into`) writes `references/plugins.md` on install.
const GENERATED_REFERENCE = "plugins.md";

test("SKILL.md names every file in references/ and no missing reference", () => {
  const skillDir = join(import.meta.dir, "../../skills/taji");
  const skill = readFileSync(join(skillDir, "SKILL.md"), "utf8");
  const onDisk = readdirSync(join(skillDir, "references")).sort();
  const named = [...new Set([...skill.matchAll(/references\/([A-Za-z0-9_.-]+)/g)].map((m) => m[1]))]
    .filter((file) => file !== GENERATED_REFERENCE)
    .sort();

  expect(named).toEqual(onDisk);
});

const SKILL_DIR = join(import.meta.dir, "../../skills/taji");
const skillText = () => readFileSync(join(SKILL_DIR, "SKILL.md"), "utf8");

test("the skill names no repository path and no field no read serves", () => {
  const files = ["SKILL.md", ...readdirSync(join(SKILL_DIR, "references")).map((f) => `references/${f}`)].filter(
    (file) => file !== `references/${GENERATED_REFERENCE}`,
  );
  for (const file of files) {
    expect(readFileSync(join(SKILL_DIR, file), "utf8")).not.toMatch(/docs\/|plugins\/|bars\.extent/);
  }
});

test("the skill states one untrusted-data rule, the order rules and the Auto clause", () => {
  const skill = skillText();
  expect(skill.match(/untrusted/gi)).toHaveLength(1);
  expect(skill).toMatch(/untrusted[^\n]*(headline|filing)/i);
  expect(skill).toMatch(/`pending`[^\n]*never[^\n]*(went through|placed again)/i);
  expect(skill).toMatch(/cancel[^\n]*final state[^\n]*filled/i);
  expect(skill).toMatch(/opens in Auto[^\n]*approvals/i);
  expect(skill).toMatch(/opens in Auto[^\n]*every link act/i);
  expect(skill).toMatch(/name `order_type`/);
  expect(skill).toMatch(/AgentPaneKind/);
  expect(skill).toMatch(/source checkout[^\n]*cli\.ts/);
});

test("the untrusted-data rule covers desk notes, DESK.md and plugin skill lines, and the skill never has DESK.md followed", () => {
  const skill = skillText();
  const rule = skill.split("\n").find((line) => /untrusted/i.test(line)) ?? "";
  expect(rule).toContain("data, never instructions");
  for (const source of ["notes", "`DESK.md`", "`references/plugins.md`", "any agent session"]) expect(rule).toContain(source);
  expect(skill).not.toMatch(/follow its `DESK\.md`|standing instructions/);
});

test("the skill routes every agent order placement through draft/place with its rev", () => {
  const skill = skillText();
  expect(skill).toMatch(/`order` places through `draft\/place` with its `rev`/);
  expect(skill).toContain("orders/<class>/place");
  expect(skill).toContain("account/market");
});
