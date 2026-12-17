// taji-register against a throwaway home: the CLI end to end in a child whose
// home is that home alone (add-mcp and taji-register read `os.homedir()`: `$HOME` on
// POSIX, `%USERPROFILE%` on Windows), and the two platform branches through their `Host`.
import { afterAll, expect, test } from "bun:test";
import {
  existsSync,
  lstatSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join, sep } from "node:path";
import { claudeAppDir, type Entry, type Host, msix, museFound } from "./register";

const REGISTER = join(import.meta.dir, "register.ts");
const SKILL = join(import.meta.dir, "..", "skills", "taji");
const BRIDGE = "/opt/taji/resources/bin/taji";

const made: string[] = [];
afterAll(() => made.forEach((dir) => rmSync(dir, { recursive: true, force: true })));

function temp(): string {
  const dir = mkdtempSync(join(tmpdir(), "taji-register-"));
  made.push(dir);
  return dir;
}

/** A home where add-mcp finds two agents: Claude Code (`~/.claude`) and Cursor (`~/.cursor`). */
function home(): string {
  const dir = temp();
  mkdirSync(join(dir, ".claude"));
  mkdirSync(join(dir, ".cursor"));
  return dir;
}

// Muse Code documents no Windows path, so there it is never found.
const WIN = process.platform === "win32";

/** A path as the CLI prints it, `~` and the platform's separator, read with `/`. */
const posix = (text: string) => text.split(sep).join("/");

/** `taji-register <args>` under `home` and nothing else of this machine's environment. */
function run(home: string, args: string[], env: Record<string, string> = {}) {
  const child = Bun.spawnSync([process.execPath, REGISTER, ...args], {
    env: {
      PATH: process.env.PATH ?? "",
      HOME: home,
      USERPROFILE: home,
      TAJI_APPS_DIR: join(home, "Applications"),
      // Bun's transpiler cache lives under $HOME/Library/Caches on a Mac, where a home-wide diff would see it.
      BUN_RUNTIME_TRANSPILER_CACHE_PATH: "0",
      ...env,
    },
  });
  return { code: child.exitCode, lines: child.stdout.toString().split("\n").filter(Boolean) };
}

function register(home: string, args: string[], env: Record<string, string> = {}) {
  const { code, lines } = run(home, args, env);
  return { code, lines: lines.map(posix) };
}

type Row = { id: string; name: string; config: string; registered: boolean; command: string | null };

function listed(home: string): Row[] {
  const { code, lines } = run(home, ["list"]);
  expect(code).toBe(0);
  expect(lines).toHaveLength(1);
  return JSON.parse(lines[0]).map((r: Row) => ({ ...r, config: posix(r.config) }));
}

const row = (id: string, name: string, config: string, command: string | null): Row => ({
  id,
  name,
  config,
  registered: command !== null,
  command,
});

test("list is one JSON line naming every agent found, and mcp registers the bridge with each", () => {
  const at = home();
  expect(listed(at)).toEqual([
    row("claude-code", "Claude Code", "~/.claude.json", null),
    row("cursor", "Cursor", "~/.cursor/mcp.json", null),
  ]);
  expect(register(at, ["mcp", BRIDGE])).toEqual({
    code: 0,
    lines: ["registered: Claude Code (~/.claude.json)", "registered: Cursor (~/.cursor/mcp.json)"],
  });
  expect(listed(at)).toEqual([
    row("claude-code", "Claude Code", "~/.claude.json", BRIDGE),
    row("cursor", "Cursor", "~/.cursor/mcp.json", BRIDGE),
  ]);
});

test("--agent registers only the agents named, and a name not found here fails", () => {
  const at = home();
  expect(register(at, ["mcp", BRIDGE, "--agent", "cursor"])).toEqual({
    code: 0,
    lines: ["registered: Cursor (~/.cursor/mcp.json)"],
  });
  expect(listed(at).map((r) => [r.id, r.command])).toEqual([
    ["claude-code", null],
    ["cursor", BRIDGE],
  ]);
  expect(register(at, ["mcp", "/elsewhere/taji", "--agent", "codex", "--agent", "nonsense"])).toEqual({
    code: 1,
    lines: ["not registered: Codex: not found on this machine", "not registered: nonsense: not an agent add-mcp knows"],
  });
  expect(listed(at).map((r) => r.command)).toEqual([null, BRIDGE]);
  expect(register(at, ["mcp", "--agent", "cursor"]).code).toBe(2);
  expect(register(at, ["list", "--agent", "cursor"]).code).toBe(2);
});

test("TAJI_WIRE, when set, rides into the entry", () => {
  const at = home();
  expect(register(at, ["mcp", BRIDGE, "--agent", "claude-code"], { TAJI_WIRE: "7791" }).code).toBe(0);
  const config = JSON.parse(readFileSync(join(at, ".claude.json"), "utf8"));
  expect(config.mcpServers.taji).toEqual({ command: BRIDGE, args: ["mcp"], env: { TAJI_WIRE: "7791" } });
});

test("remove takes the entry from the agents named, and the skill where skills can", () => {
  const at = home();
  expect(register(at, ["mcp", BRIDGE]).code).toBe(0);
  expect(register(at, ["skills", SKILL, "--agent", "claude-code"])).toEqual({
    code: 0,
    lines: ["skill: taji → Claude Code"],
  });
  expect(existsSync(join(at, ".claude", "skills", "taji", "SKILL.md"))).toBe(true);
  // Cursor reads the shared ~/.agents/skills, which only a copy for it makes.
  expect(existsSync(join(at, ".agents", "skills", "taji"))).toBe(false);

  expect(register(at, ["remove", "--agent", "claude-code"])).toEqual({
    code: 0,
    lines: ["removed: Claude Code (~/.claude.json)"],
  });
  expect(existsSync(join(at, ".claude", "skills", "taji"))).toBe(false);
  expect(listed(at).map((r) => r.command)).toEqual([null, BRIDGE]);

  expect(register(at, ["remove"])).toEqual({
    code: 0,
    lines: ["nothing to remove: Claude Code (~/.claude.json)", "removed: Cursor (~/.cursor/mcp.json)"],
  });
  expect(listed(at).every((r) => !r.registered)).toBe(true);
});

test("remove says where the skill stays because another agent still has it", () => {
  const at = home();
  expect(register(at, ["skills", SKILL])).toEqual({ code: 0, lines: ["skill: taji → Claude Code, Cursor"] });
  expect(existsSync(join(at, ".agents", "skills", "taji", "SKILL.md"))).toBe(true);
  // Cursor's copy is the shared one, which skills keeps while Claude Code has its own.
  expect(register(at, ["remove", "--agent", "cursor"])).toEqual({
    code: 0,
    lines: [
      "nothing to remove: Cursor (~/.cursor/mcp.json)",
      "skill stays: Cursor (~/.agents/skills/taji): another agent still has it",
    ],
  });
  expect(register(at, ["remove"])).toEqual({
    code: 0,
    lines: ["nothing to remove: Claude Code (~/.claude.json)", "nothing to remove: Cursor (~/.cursor/mcp.json)"],
  });
  expect(existsSync(join(at, ".agents", "skills", "taji"))).toBe(false);
  expect(existsSync(join(at, ".claude", "skills", "taji"))).toBe(false);
});

test("a skill copied for one agent is never said to leave another that never had it", () => {
  const at = home();
  expect(register(at, ["skills", SKILL, "--agent", "claude-code"]).code).toBe(0);
  expect(register(at, ["remove"])).toEqual({
    code: 0,
    lines: ["nothing to remove: Claude Code (~/.claude.json)", "nothing to remove: Cursor (~/.cursor/mcp.json)"],
  });
  expect(existsSync(join(at, ".claude", "skills", "taji"))).toBe(false);
});

/** Every path under `dir`, a directory as "" and a file as its bytes. */
function tree(dir: string, at = ""): Record<string, string> {
  const out: Record<string, string> = {};
  for (const entry of readdirSync(join(dir, at), { withFileTypes: true })) {
    const path = join(at, entry.name);
    if (entry.isDirectory()) Object.assign(out, { [path]: "" }, tree(dir, path));
    else out[path] = readFileSync(join(dir, path), "utf8");
  }
  return out;
}

/** A home holding only the config dirs of Claude Code, Cursor, Codex, Antigravity and Muse Code. */
function bareHome(): string {
  const dir = temp();
  for (const sub of [".claude", ".cursor", ".codex", ".gemini/config", ".config/muse"]) {
    mkdirSync(join(dir, sub), { recursive: true });
  }
  return dir;
}

/** A skill named `name` in a dir of its own. */
function skillDir(name: string): string {
  const dir = join(temp(), name);
  mkdirSync(dir);
  writeFileSync(join(dir, "SKILL.md"), `---\nname: ${name}\ndescription: a stand-in\n---\n`);
  return dir;
}

test("connect then disconnect leaves a home holding only config dirs as it was", () => {
  const at = bareHome();
  const before = tree(at);
  expect(register(at, ["mcp", BRIDGE]).code).toBe(0);
  expect(register(at, ["skills", SKILL]).code).toBe(0);
  expect(Object.keys(tree(at)).length).toBeGreaterThan(Object.keys(before).length);
  expect(register(at, ["remove"]).code).toBe(0);
  expect(tree(at)).toEqual(before);
});

test("disconnect keeps a config that holds another server, and a skills dir that holds another skill", () => {
  const at = bareHome();
  const other = { command: "o", args: [] };
  writeFileSync(join(at, ".cursor", "mcp.json"), JSON.stringify({ mcpServers: { other } }));
  writeFileSync(join(at, ".codex", "config.toml"), '[mcp_servers.other]\ncommand = "o"\n');
  writeFileSync(join(at, ".config", "muse", "settings.json"), JSON.stringify({ mcp_servers: { other }, schema_version: 1 }));
  expect(register(at, ["skills", skillDir("other"), "--agent", "claude-code", "--agent", "cursor"]).code).toBe(0);
  expect(register(at, ["mcp", BRIDGE]).code).toBe(0);
  expect(register(at, ["skills", SKILL]).code).toBe(0);
  expect(register(at, ["remove"]).code).toBe(0);

  expect(JSON.parse(readFileSync(join(at, ".cursor", "mcp.json"), "utf8"))).toEqual({ mcpServers: { other } });
  expect(readFileSync(join(at, ".codex", "config.toml"), "utf8")).toContain("[mcp_servers.other]");
  expect(readFileSync(join(at, ".codex", "config.toml"), "utf8")).not.toContain("taji");
  expect(JSON.parse(readFileSync(join(at, ".config", "muse", "settings.json"), "utf8"))).toEqual({
    mcp_servers: { other },
    schema_version: 1,
  });
  expect(existsSync(join(at, ".claude", "skills", "other", "SKILL.md"))).toBe(true);
  expect(existsSync(join(at, ".agents", "skills", "other", "SKILL.md"))).toBe(true);
  expect(existsSync(join(at, ".claude", "skills", "taji"))).toBe(false);
  expect(existsSync(join(at, ".agents", "skills", "taji"))).toBe(false);
});

/** A home where Muse Code (`~/.config/muse/`) is the one agent found, its settings `settings` when given. */
function museHome(settings?: string): string {
  const dir = temp();
  mkdirSync(join(dir, ".config", "muse"), { recursive: true });
  if (settings !== undefined) writeFileSync(join(dir, ".config", "muse", "settings.json"), settings);
  return dir;
}

test("Muse Code is listed, registered into settings.json with schema_version, and removed keeping every other key", () => {
  const at = museHome(JSON.stringify({ model: "muse-spark-1.2", mcp_servers: { other: { transport: "stdio", command: "o" } } }));
  const file = join(at, ".config", "muse", "settings.json");
  if (WIN) {
    expect(listed(at)).toEqual([]);
    expect(register(at, ["mcp", BRIDGE, "--agent", "muse"])).toEqual({
      code: 1,
      lines: ["not registered: Muse Code: not found on this machine"],
    });
    return;
  }
  expect(listed(at)).toEqual([row("muse", "Muse Code", "~/.config/muse/settings.json", null)]);
  expect(register(at, ["mcp", BRIDGE, "--agent", "muse"], { TAJI_WIRE: "7791" })).toEqual({
    code: 0,
    lines: ["registered: Muse Code (~/.config/muse/settings.json)"],
  });
  expect(JSON.parse(readFileSync(file, "utf8"))).toEqual({
    model: "muse-spark-1.2",
    schema_version: 1,
    mcp_servers: {
      other: { transport: "stdio", command: "o" },
      taji: { transport: "stdio", command: BRIDGE, args: ["mcp"], env: { TAJI_WIRE: "7791" } },
    },
  });
  expect(listed(at)).toEqual([row("muse", "Muse Code", "~/.config/muse/settings.json", BRIDGE)]);
  expect(register(at, ["remove", "--agent", "muse"])).toEqual({
    code: 0,
    lines: ["removed: Muse Code (~/.config/muse/settings.json)"],
  });
  expect(JSON.parse(readFileSync(file, "utf8"))).toEqual({
    model: "muse-spark-1.2",
    schema_version: 1,
    mcp_servers: { other: { transport: "stdio", command: "o" } },
  });
});

test("Muse Code's missing settings.json is made, an unparseable one is left alone, and no muse dir is not found", () => {
  const at = museHome();
  expect(register(at, ["mcp", BRIDGE]).code).toBe(0);
  const bad = museHome("{ not json");
  const { code, lines } = register(bad, ["mcp", BRIDGE, "--agent", "muse"]);
  expect(code).toBe(1);
  expect(lines).toHaveLength(1);
  expect(readFileSync(join(bad, ".config", "muse", "settings.json"), "utf8")).toBe("{ not json");
  if (WIN) {
    expect(lines[0]).toBe("not registered: Muse Code: not found on this machine");
    expect(existsSync(join(at, ".config", "muse", "settings.json"))).toBe(false);
  } else {
    expect(lines[0]).toStartWith("not registered: muse code: ");
    expect(JSON.parse(readFileSync(join(at, ".config", "muse", "settings.json"), "utf8"))).toEqual({
      mcp_servers: { taji: { transport: "stdio", command: BRIDGE, args: ["mcp"] } },
      schema_version: 1,
    });
  }

  expect(register(home(), ["mcp", BRIDGE, "--agent", "muse"])).toEqual({
    code: 1,
    lines: ["not registered: Muse Code: not found on this machine"],
  });
  const xdg: Host = { platform: "linux", env: { XDG_CONFIG_HOME: join(at, ".config") }, home: "/nowhere" };
  expect(museFound(xdg)).toBe(join(at, ".config", "muse", "settings.json"));
  expect(museFound({ ...xdg, platform: "win32" })).toBeNull();
});

test("Muse Code's skill is the shared ~/.agents/skills copy, gone with Muse unless another agent reads it", () => {
  const at = museHome();
  const shared = join(at, ".agents", "skills", "taji");
  if (WIN) {
    expect(register(at, ["skills", SKILL, "--agent", "muse"])).toEqual({
      code: 1,
      lines: ["skill not installed: Muse Code: not found on this machine"],
    });
    expect(existsSync(shared)).toBe(false);
    return;
  }
  expect(register(at, ["skills", SKILL, "--agent", "muse"])).toEqual({ code: 0, lines: ["skill: taji → Muse Code"] });
  expect(existsSync(join(shared, "SKILL.md"))).toBe(true);
  expect(register(at, ["remove", "--agent", "muse"]).code).toBe(0);
  expect(existsSync(shared)).toBe(false);

  // Cursor shares the copy skills writes; removing Muse alone leaves it for Cursor.
  mkdirSync(join(at, ".cursor"));
  expect(register(at, ["skills", SKILL])).toEqual({
    code: 0,
    lines: ["skill: taji → Cursor", "skill: taji → Muse Code"],
  });
  expect(register(at, ["remove", "--agent", "muse"])).toEqual({
    code: 0,
    lines: [
      "nothing to remove: Muse Code (~/.config/muse/settings.json)",
      "skill stays: Muse Code (~/.agents/skills/taji): another agent still has it",
    ],
  });
  expect(existsSync(join(shared, "SKILL.md"))).toBe(true);
});

test("remove --agent muse on Windows says Muse Code is not found, as mcp and skills do, and touches nothing", () => {
  const at = museHome(JSON.stringify({ mcp_servers: { taji: { transport: "stdio", command: BRIDGE, args: ["mcp"] } }, schema_version: 1 }));
  const file = join(at, ".config", "muse", "settings.json");
  const before = readFileSync(file, "utf8");
  const host = JSON.stringify({ platform: "win32", env: {}, home: at });
  const driver = `const { remove } = await import(${JSON.stringify(REGISTER)}); process.exit(await remove(["muse"], ${host}));`;
  const ran = Bun.spawnSync([process.execPath, "-e", driver], { env: { PATH: process.env.PATH ?? "", HOME: at, USERPROFILE: at } });
  expect(ran.stdout.toString().trim()).toBe("not removed: Muse Code: not found on this machine");
  expect(ran.exitCode).toBe(1);
  expect(readFileSync(file, "utf8")).toBe(before);
});

const ENTRY: Entry = { command: "C:\\Users\\you\\AppData\\Local\\Programs\\Taji\\bin\\taji.exe", args: ["mcp"] };
const windows = (local: string): Host => ({ platform: "win32", env: { LOCALAPPDATA: local }, home: local });

/** One Store package's config dir under `local`, as the Claude app lays it. */
function claudePackage(local: string, name = "Claude_pzs8sxrjxfjjc"): string {
  const dir = join(local, "Packages", name, "LocalCache", "Roaming", "Claude");
  mkdirSync(dir, { recursive: true });
  return dir;
}

test("the Store Claude app's config gets the entry merged in, the rest kept, no BOM, and remove takes it out", () => {
  const local = temp();
  expect(msix(ENTRY, windows(local))).toBeNull();
  const file = join(claudePackage(local), "claude_desktop_config.json");
  const other = { command: "other", args: [] };
  writeFileSync(file, `\uFEFF${JSON.stringify({ mcpServers: { other }, globalShortcut: "Ctrl+Space" })}`);

  expect(msix(ENTRY, windows(local))).toBe("registered: claude app (msix)");
  const bytes = readFileSync(file);
  expect(bytes[0]).toBe("{".charCodeAt(0));
  expect(JSON.parse(bytes.toString("utf8"))).toEqual({
    mcpServers: { other, taji: ENTRY },
    globalShortcut: "Ctrl+Space",
  });

  expect(msix(null, windows(local))).toBe("removed: claude app (msix)");
  expect(JSON.parse(readFileSync(file, "utf8"))).toEqual({ mcpServers: { other }, globalShortcut: "Ctrl+Space" });
  expect(msix(null, windows(local))).toBeNull();
  // Not Windows: nothing to merge whatever LOCALAPPDATA holds.
  expect(msix(ENTRY, { ...windows(local), platform: "linux" })).toBeNull();
});

test("a Store package with no config is not found, two are refused, and a config that is not JSON says why", () => {
  const local = temp();
  const dir = claudePackage(local);
  expect(msix(ENTRY, windows(local))).toBe("not found: claude app (msix config)");
  expect(msix(null, windows(local))).toBeNull();

  writeFileSync(join(dir, "claude_desktop_config.json"), "{ not json");
  expect(msix(ENTRY, windows(local))).toStartWith("not registered: claude app (msix): ");
  expect(readFileSync(join(dir, "claude_desktop_config.json"), "utf8")).toBe("{ not json");

  claudePackage(local, "Claude_otherpublisher");
  expect(msix(ENTRY, windows(local))).toBe("not registered: claude app (msix): 2 Claude packages");
});

test("the Claude app's support dir is made on a Mac where the app is installed and never opened", () => {
  const at = temp();
  const apps = join(at, "Applications");
  const support = join(at, "Library", "Application Support", "Claude");
  const mac: Host = { platform: "darwin", env: {}, home: at };
  claudeAppDir(mac, apps);
  expect(existsSync(support)).toBe(false);
  mkdirSync(join(apps, "Claude.app"), { recursive: true });
  claudeAppDir({ ...mac, platform: "linux" }, apps);
  expect(existsSync(support)).toBe(false);
  claudeAppDir(mac, apps);
  expect(existsSync(support)).toBe(true);
});

test("an unparseable JSON config is refused with its bytes unchanged, while JSONC with comments is accepted", () => {
  const at = home();
  const bad = join(at, ".cursor", "mcp.json");
  writeFileSync(bad, "{ not json");
  expect(register(at, ["mcp", BRIDGE, "--agent", "cursor"])).toEqual({
    code: 1,
    lines: ["not registered: Cursor: ~/.cursor/mcp.json is not valid JSON"],
  });
  expect(readFileSync(bad, "utf8")).toBe("{ not json");
  expect(existsSync(`${bad}.taji-bak`)).toBe(false);

  const jsonc = join(at, ".claude.json");
  writeFileSync(jsonc, '// keep\n{\n  "mcpServers": {},\n}\n');
  expect(register(at, ["mcp", BRIDGE, "--agent", "claude-code"]).code).toBe(0);
  expect(listed(at).find((r) => r.id === "claude-code")?.command).toBe(BRIDGE);
});

test("a symlinked empty-table config survives remove", () => {
  const at = home();
  const target = join(temp(), "cursor-mcp.json");
  writeFileSync(target, "{}\n");
  const link = join(at, ".cursor", "mcp.json");
  symlinkSync(target, link);

  expect(register(at, ["mcp", BRIDGE, "--agent", "cursor"]).code).toBe(0);
  expect(register(at, ["remove", "--agent", "cursor"]).code).toBe(0);
  expect(lstatSync(link).isSymbolicLink()).toBe(true);
  expect(existsSync(target)).toBe(true);
});

test("re-registering keeps existing env keys other than TAJI_WIRE", () => {
  const at = bareHome();
  const claude = join(at, ".claude.json");
  const codex = join(at, ".codex", "config.toml");
  const museFile = join(at, ".config", "muse", "settings.json");
  writeFileSync(
    claude,
    JSON.stringify({ mcpServers: { taji: { command: "/old/taji-mcp", args: [], env: { CUSTOM: "keep", TAJI_WIRE: "7790" } } } }),
  );
  writeFileSync(
    codex,
    '[mcp_servers.taji]\ncommand = "/old/taji-mcp"\nargs = []\n\n[mcp_servers.taji.env]\nCUSTOM = "keep"\nTAJI_WIRE = "7790"\n',
  );
  writeFileSync(
    museFile,
    JSON.stringify({
      schema_version: 1,
      mcp_servers: { taji: { transport: "stdio", command: "/old/taji-mcp", args: [], env: { CUSTOM: "keep", TAJI_WIRE: "7790" } } },
    }),
  );

  const named = ["--agent", "claude-code", "--agent", "codex", ...(WIN ? [] : ["--agent", "muse"])];
  expect(register(at, ["mcp", BRIDGE, ...named], { TAJI_WIRE: "7791" }).code).toBe(0);
  expect(JSON.parse(readFileSync(claude, "utf8")).mcpServers.taji).toEqual({
    command: BRIDGE,
    args: ["mcp"],
    env: { CUSTOM: "keep", TAJI_WIRE: "7791" },
  });
  expect((Bun.TOML.parse(readFileSync(codex, "utf8")) as { mcp_servers: { taji: unknown } }).mcp_servers.taji).toEqual({
    command: BRIDGE,
    args: ["mcp"],
    env: { CUSTOM: "keep", TAJI_WIRE: "7791" },
  });
  if (!WIN) {
    expect(JSON.parse(readFileSync(museFile, "utf8")).mcp_servers.taji).toEqual({
      transport: "stdio",
      command: BRIDGE,
      args: ["mcp"],
      env: { CUSTOM: "keep", TAJI_WIRE: "7791" },
    });
  }

  expect(register(at, ["mcp", BRIDGE, ...named]).code).toBe(0);
  expect(JSON.parse(readFileSync(claude, "utf8")).mcpServers.taji.env).toEqual({ CUSTOM: "keep" });
  expect((Bun.TOML.parse(readFileSync(codex, "utf8")) as { mcp_servers: { taji: { env: unknown } } }).mcp_servers.taji.env).toEqual({
    CUSTOM: "keep",
  });
  if (!WIN) expect(JSON.parse(readFileSync(museFile, "utf8")).mcp_servers.taji.env).toEqual({ CUSTOM: "keep" });
});

test("vendor configs are backed up once before first write, and commented Codex and Grok TOML keep comments through register and remove", () => {
  const at = bareHome();
  mkdirSync(join(at, ".grok"), { recursive: true });
  const codexFile = join(at, ".codex", "config.toml");
  const grokFile = join(at, ".grok", "config.toml");
  const cursorFile = join(at, ".cursor", "mcp.json");
  const codexBefore = '# my model choice; keep this comment\nmodel = "gpt-5"   # inline note\n\n[mcp_servers.mine]\ncommand = "my-server"\n';
  const grokBefore = '# grok note\nmodel = "grok-3"\n';
  const cursorBefore = JSON.stringify({ mcpServers: { mine: { command: "m", args: [] } } });
  writeFileSync(codexFile, codexBefore);
  writeFileSync(grokFile, grokBefore);
  writeFileSync(cursorFile, cursorBefore);

  expect(register(at, ["mcp", BRIDGE, "--agent", "codex", "--agent", "grok-build", "--agent", "cursor"]).code).toBe(0);
  expect(readFileSync(`${codexFile}.taji-bak`, "utf8")).toBe(codexBefore);
  expect(readFileSync(`${grokFile}.taji-bak`, "utf8")).toBe(grokBefore);
  expect(readFileSync(`${cursorFile}.taji-bak`, "utf8")).toBe(cursorBefore);

  const codexAfter = readFileSync(codexFile, "utf8");
  expect(codexAfter).toContain("# my model choice; keep this comment");
  expect(codexAfter).toContain("# inline note");
  expect((Bun.TOML.parse(codexAfter) as { mcp_servers: { taji: { command: string } } }).mcp_servers.taji.command).toBe(BRIDGE);
  const grokAfter = readFileSync(grokFile, "utf8");
  expect(grokAfter).toContain("# grok note");
  expect((Bun.TOML.parse(grokAfter) as { mcp_servers: { taji: { command: string } } }).mcp_servers.taji.command).toBe(BRIDGE);

  // Second write does not overwrite the original backup.
  expect(register(at, ["mcp", "/second/taji", "--agent", "codex", "--agent", "cursor"]).code).toBe(0);
  expect(readFileSync(`${codexFile}.taji-bak`, "utf8")).toBe(codexBefore);
  expect(readFileSync(`${cursorFile}.taji-bak`, "utf8")).toBe(cursorBefore);

  expect(register(at, ["remove", "--agent", "codex", "--agent", "grok-build", "--agent", "cursor"]).code).toBe(0);
  const codexRemoved = readFileSync(codexFile, "utf8");
  expect(codexRemoved).toContain("# my model choice; keep this comment");
  expect(codexRemoved).toContain("# inline note");
  expect(codexRemoved).toContain("[mcp_servers.mine]");
  expect(codexRemoved).not.toContain("taji");
  const grokRemoved = readFileSync(grokFile, "utf8");
  expect(grokRemoved).toContain("# grok note");
  expect(grokRemoved).toContain('model = "grok-3"');
  expect(grokRemoved).not.toContain("taji");
});

test("Codex inline-table and dotted-key taji entries register cleanly, remove cleanly, and refuse uneditable forms unchanged", () => {
  // Inline table under [mcp_servers]
  const at1 = bareHome();
  const codex1 = join(at1, ".codex", "config.toml");
  writeFileSync(
    codex1,
    '# keep inline comment\n[mcp_servers]\nother = { command = "o", args = [] }\ntaji = { command = "/old/taji-mcp", args = [], env = { CUSTOM = "keep", TAJI_WIRE = "7790" } }\n',
  );
  expect(register(at1, ["mcp", BRIDGE, "--agent", "codex"], { TAJI_WIRE: "7791" }).code).toBe(0);
  const after1 = readFileSync(codex1, "utf8");
  expect(after1).toContain("# keep inline comment");
  expect(Bun.TOML.parse(after1)).toEqual({
    mcp_servers: {
      other: { command: "o", args: [] },
      taji: { command: BRIDGE, args: ["mcp"], env: { CUSTOM: "keep", TAJI_WIRE: "7791" } },
    },
  });
  expect(register(at1, ["remove", "--agent", "codex"])).toEqual({
    code: 0,
    lines: ["removed: Codex (~/.codex/config.toml)"],
  });
  const removed1 = readFileSync(codex1, "utf8");
  expect(removed1).toContain("# keep inline comment");
  expect(Bun.TOML.parse(removed1)).toEqual({ mcp_servers: { other: { command: "o", args: [] } } });
  expect(listed(at1).find((r) => r.id === "codex")?.registered).toBe(false);

  // Dotted keys at file root
  const at2 = bareHome();
  const codex2 = join(at2, ".codex", "config.toml");
  writeFileSync(
    codex2,
    '# keep dotted comment\nmcp_servers.taji.command = "/old/taji-mcp"\nmcp_servers.taji.args = []\nmcp_servers.other.command = "o"\n',
  );
  expect(register(at2, ["mcp", BRIDGE, "--agent", "codex"]).code).toBe(0);
  const after2 = readFileSync(codex2, "utf8");
  expect(after2).toContain("# keep dotted comment");
  expect(Bun.TOML.parse(after2)).toEqual({
    mcp_servers: {
      other: { command: "o" },
      taji: { command: BRIDGE, args: ["mcp"] },
    },
  });
  expect(register(at2, ["remove", "--agent", "codex"])).toEqual({
    code: 0,
    lines: ["removed: Codex (~/.codex/config.toml)"],
  });
  const removed2 = readFileSync(codex2, "utf8");
  expect(removed2).toContain("# keep dotted comment");
  expect(Bun.TOML.parse(removed2)).toEqual({ mcp_servers: { other: { command: "o" } } });

  // Single-line root inline mcp_servers table: cannot be safely text-edited, so refuse with bytes unchanged.
  const at3 = bareHome();
  const codex3 = join(at3, ".codex", "config.toml");
  const raw3 = 'mcp_servers = { taji = { command = "/old/taji-mcp", args = [] }, other = { command = "o", args = [] } }\n';
  writeFileSync(codex3, raw3);
  expect(register(at3, ["mcp", BRIDGE, "--agent", "codex"]).code).toBe(1);
  expect(readFileSync(codex3, "utf8")).toBe(raw3);
  expect(existsSync(`${codex3}.taji-bak`)).toBe(false);
  expect(register(at3, ["remove", "--agent", "codex"]).code).toBe(1);
  expect(readFileSync(codex3, "utf8")).toBe(raw3);
});
