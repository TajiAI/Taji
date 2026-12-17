#!/usr/bin/env bun
// taji-register: registration with the agents add-mcp detects, and Muse Code, run by the
// kernel as `taji register` (`wire/agents.rs`), bundled into
// `taji-register.js` for the shipped bun, since a stranger's machine has no Node to
// npx add-mcp with. One line per agent; none of its TUI.
//
//   taji register list                                    one JSON line: every agent found,
//                                                         {id, name, config, registered, command}
//   taji register mcp <abs taji> [--agent <id>]…          the server as `taji`, with TAJI_WIRE when set
//   taji register skills <abs skill dir> [--agent <id>]…  the skill, copied
//   taji register remove [--agent <id>]…                  the server and the skill's copy, gone
//
// No `--agent` is every agent found.

import {
  agents,
  detectGlobalAgents,
  listInstalledServers,
  removeServer,
  upsertServer,
  type AgentType,
} from "add-mcp";
import {
  copyFileSync,
  cpSync,
  existsSync,
  lstatSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  realpathSync,
  rmdirSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { homedir } from "node:os";
import { basename, dirname, join } from "node:path";
import { parse as parseJsonc, type ParseError } from "jsonc-parser";

/** What the two platform branches read off the process, injected so a test on Linux can name another OS. */
export type Host = { platform: NodeJS.Platform; env: NodeJS.ProcessEnv; home: string };

const HERE: Host = { platform: process.platform, env: process.env, home: homedir() };

const xdgConfig = process.env.XDG_CONFIG_HOME || join(homedir(), ".config");
const envHome = (name: string, dot: string) => process.env[name]?.trim() || join(homedir(), dot);

/**
 * Where the `skills` CLI (1.9.1, `agents` in dist/_chunks/remove.mjs) puts a
 * global skill for each add-mcp agent it knows, and its name for it; the rest
 * have no skills. A `shared` agent reads the one copy under ~/.agents/skills,
 * and `dir` is then only where an older copy is cleared from.
 */
type SkillHome = { name: string; dir: string; shared?: true };
const SKILL_HOMES: Partial<Record<AgentType, SkillHome>> = {
  antigravity: { name: "Antigravity", dir: join(homedir(), ".gemini", "config", "skills") },
  cline: { name: "Cline", dir: join(homedir(), ".agents", "skills"), shared: true },
  "claude-code": { name: "Claude Code", dir: join(envHome("CLAUDE_CONFIG_DIR", ".claude"), "skills") },
  codex: { name: "Codex", dir: join(homedir(), ".agents", "skills"), shared: true },
  cursor: { name: "Cursor", dir: join(homedir(), ".cursor", "skills"), shared: true },
  "factory-droid": { name: "Droid", dir: join(homedir(), ".factory", "skills"), shared: true },
  fx: { name: "fx", dir: join(homedir(), ".agents", "skills"), shared: true },
  "gemini-cli": { name: "Gemini CLI", dir: join(homedir(), ".gemini", "skills"), shared: true },
  goose: { name: "Goose", dir: join(xdgConfig, "goose", "skills") },
  "github-copilot-cli": { name: "GitHub Copilot", dir: join(homedir(), ".copilot", "skills"), shared: true },
  "grok-build": { name: "Grok Build", dir: join(envHome("GROK_HOME", ".grok"), "skills") },
  hermes: { name: "Hermes Agent", dir: join(envHome("HERMES_HOME", ".hermes"), "skills") },
  junie: { name: "Junie", dir: join(homedir(), ".junie", "skills") },
  "kilo-code": { name: "Kilo Code", dir: join(homedir(), ".kilo", "skills"), shared: true },
  "kimi-code": { name: "Kimi Code CLI", dir: join(homedir(), ".agents", "skills"), shared: true },
  "kiro-cli": { name: "Kiro CLI", dir: join(homedir(), ".kiro", "skills") },
  opencode: { name: "OpenCode", dir: join(xdgConfig, "opencode", "skills"), shared: true },
  pi: { name: "Pi", dir: join(homedir(), ".agents", "skills"), shared: true },
  windsurf: { name: "Windsurf", dir: join(homedir(), ".codeium", "windsurf", "skills") },
  zed: { name: "Zed", dir: join(homedir(), ".agents", "skills"), shared: true },
};

const SHARED = join(homedir(), ".agents", "skills");
const skillsDirOf = (home: SkillHome) => (home.shared ? SHARED : home.dir);

const tilde = (path: string) => path.replace(homedir(), "~");

/** Whether `config` holds nothing but the empty table at `path`, and the `also` keys at the top. */
function onlyEmptyTable(config: unknown, path: string[], also: Record<string, unknown> = {}): boolean {
  if (!config || typeof config !== "object" || Array.isArray(config)) return false;
  const table = config as Record<string, unknown>;
  if (path.length === 0) return Object.keys(table).length === 0;
  const [head, ...rest] = path;
  return (
    Object.hasOwn(table, head) &&
    Object.keys(table).every((key) => key === head || (Object.hasOwn(also, key) && table[key] === also[key])) &&
    onlyEmptyTable(table[head], rest)
  );
}

/** What registration alone would have written: the file is gone once its server table is empty. */
function dropEmptyConfig(agent: AgentType, file: string): void {
  const { configKey, format } = agents[agent];
  try {
    if (lstatSync(file).isSymbolicLink()) return;
    const text = readFileSync(file, "utf8");
    const config = format === "json" ? JSON.parse(text) : format === "toml" ? Bun.TOML.parse(text) : null;
    if (onlyEmptyTable(config, configKey.split("."))) rmSync(file);
  } catch {
    // Commented JSON or a format not read here: not ours to judge, so left as it is.
  }
}

/** Global config path for an add-mcp agent. */
function configPathOf(agent: AgentType): string {
  const cfg = agents[agent];
  return cfg.resolveConfigPath ? cfg.resolveConfigPath(cfg, { local: false, cwd: process.cwd() }) : cfg.configPath;
}

/** Copy an existing vendor config once to `<file>.taji-bak` before Taji's first write to it. */
function backupOnce(file: string): void {
  const bak = `${file}.taji-bak`;
  if (existsSync(file) && !existsSync(bak)) copyFileSync(file, bak);
}

/** Whether an existing JSON/JSONC config parses as an object (empty file counts as empty object). */
function isValidJsonConfig(file: string): boolean {
  const raw = readFileSync(file, "utf8").replace(/^\uFEFF/, "");
  if (!raw.trim()) return true;
  const errors: ParseError[] = [];
  const parsed = parseJsonc(raw, errors, { allowTrailingComma: true });
  return errors.length === 0 && parsed !== null && typeof parsed === "object" && !Array.isArray(parsed);
}

/** Whether `file` holds only `taji` under `configKey` (so removing `taji` drops the file). */
function onlyTajiTable(agent: AgentType, file: string): boolean {
  const { configKey, format } = agents[agent];
  if (format !== "json" && format !== "toml") return false;
  try {
    if (lstatSync(file).isSymbolicLink()) return false;
    const raw = readFileSync(file, "utf8");
    const config = format === "json" ? JSON.parse(raw) : Bun.TOML.parse(raw);
    let cur: unknown = config;
    for (const key of configKey.split(".")) {
      if (!cur || typeof cur !== "object" || Array.isArray(cur)) return false;
      const keys = Object.keys(cur);
      if (keys.length !== 1 || keys[0] !== key) return false;
      cur = (cur as Record<string, unknown>)[key];
    }
    if (!cur || typeof cur !== "object" || Array.isArray(cur)) return false;
    const keys = Object.keys(cur);
    return keys.length === 1 && keys[0] === "taji";
  } catch {
    return false;
  }
}

function envOf(config: Record<string, unknown> | undefined): unknown {
  return config?.env ?? config?.envs ?? config?.environment;
}

/** Existing string env keys other than `TAJI_WIRE`, with `wire` set when given. */
function mergedEnv(existing: unknown, wire: string | undefined): Record<string, string> | undefined {
  const env: Record<string, string> = {};
  if (existing && typeof existing === "object" && !Array.isArray(existing)) {
    for (const [k, v] of Object.entries(existing)) {
      if (k !== "TAJI_WIRE" && typeof v === "string") env[k] = v;
    }
  }
  if (wire) env.TAJI_WIRE = wire;
  return Object.keys(env).length > 0 ? env : undefined;
}

/** Split a TOML dotted key path outside quotes, unquoting string segments. */
function splitTomlPath(inner: string): string[] {
  const parts: string[] = [];
  let cur = "";
  let inQuote: '"' | "'" | null = null;
  for (let i = 0; i < inner.length; i++) {
    const ch = inner[i];
    if (inQuote) {
      cur += ch;
      if (inQuote === '"' && ch === "\\") cur += inner[++i] ?? "";
      else if (ch === inQuote) inQuote = null;
    } else if (ch === '"' || ch === "'") {
      inQuote = ch;
      cur += ch;
    } else if (ch === ".") {
      parts.push(cur.trim());
      cur = "";
    } else {
      cur += ch;
    }
  }
  parts.push(cur.trim());
  return parts.map((p) => {
    if (p.startsWith('"') && p.endsWith('"')) {
      try {
        return String(JSON.parse(p));
      } catch {
        return p.slice(1, -1);
      }
    }
    if (p.startsWith("'") && p.endsWith("'")) return p.slice(1, -1);
    return p;
  });
}

/** Segments of a TOML `[a.b]` or `[[a.b]]` table header line, or null for any other line. */
function tomlHeader(line: string): string[] | null {
  const trimmed = line.trim();
  if (!trimmed.startsWith("[")) return null;
  let inQuote: '"' | "'" | null = null;
  let end = trimmed.length;
  for (let i = 0; i < trimmed.length; i++) {
    const ch = trimmed[i];
    if (inQuote) {
      if (inQuote === '"' && ch === "\\") i++;
      else if (ch === inQuote) inQuote = null;
    } else if (ch === '"' || ch === "'") {
      inQuote = ch;
    } else if (ch === "#") {
      end = i;
      break;
    }
  }
  const body = trimmed.slice(0, end).trim();
  const inner =
    body.startsWith("[[") && body.endsWith("]]")
      ? body.slice(2, -2)
      : body.startsWith("[") && body.endsWith("]")
        ? body.slice(1, -1)
        : null;
  return inner === null ? null : splitTomlPath(inner);
}

/** Key path and value text of a TOML `k = v` line, or null for non-assignment lines. */
function tomlKeyAssignment(line: string): { path: string[]; rhs: string } | null {
  const trimmed = line.trim();
  if (!trimmed || trimmed.startsWith("#") || trimmed.startsWith("[")) return null;
  let inQuote: '"' | "'" | null = null;
  for (let i = 0; i < trimmed.length; i++) {
    const ch = trimmed[i];
    if (inQuote) {
      if (inQuote === '"' && ch === "\\") i++;
      else if (ch === inQuote) inQuote = null;
    } else if (ch === '"' || ch === "'") {
      inQuote = ch;
    } else if (ch === "#") {
      return null;
    } else if (ch === "=") {
      const lhs = trimmed.slice(0, i).trim();
      if (!lhs) return null;
      return { path: splitTomlPath(lhs), rhs: trimmed.slice(i + 1) };
    }
  }
  return null;
}

/** Net open bracket/brace depth on a TOML value fragment outside quotes and comments. */
function tomlBracketDelta(text: string): number {
  let delta = 0;
  let inQuote: '"' | "'" | null = null;
  for (let i = 0; i < text.length; i++) {
    const ch = text[i];
    if (inQuote) {
      if (inQuote === '"' && ch === "\\") i++;
      else if (ch === inQuote) inQuote = null;
    } else if (ch === '"' || ch === "'") {
      inQuote = ch;
    } else if (ch === "#") {
      break;
    } else if (ch === "[" || ch === "{") {
      delta++;
    } else if (ch === "]" || ch === "}") {
      delta--;
    }
  }
  return delta;
}

const tomlKey = (key: string) => (/^[A-Za-z0-9_-]+$/.test(key) ? key : JSON.stringify(key));

function formatTajiToml(entry: Entry): string {
  const lines = [
    "[mcp_servers.taji]",
    `command = ${JSON.stringify(entry.command)}`,
    `args = [${entry.args.map((a) => JSON.stringify(a)).join(", ")}]`,
  ];
  if (entry.env && Object.keys(entry.env).length > 0) {
    lines.push("", "[mcp_servers.taji.env]");
    for (const [k, v] of Object.entries(entry.env)) {
      lines.push(`${tomlKey(k)} = ${JSON.stringify(v)}`);
    }
  }
  return lines.join("\n");
}

function readTajiTable(parsed: unknown): Record<string, unknown> | undefined {
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return undefined;
  const servers = (parsed as Record<string, unknown>).mcp_servers;
  if (!servers || typeof servers !== "object" || Array.isArray(servers)) return undefined;
  const taji = (servers as Record<string, unknown>).taji;
  if (!taji || typeof taji !== "object" || Array.isArray(taji)) return undefined;
  return taji as Record<string, unknown>;
}

function sameStringRecord(a: unknown, b: Record<string, string> | undefined): boolean {
  if (!b || Object.keys(b).length === 0) {
    return a === undefined || (typeof a === "object" && a !== null && !Array.isArray(a) && Object.keys(a).length === 0);
  }
  if (!a || typeof a !== "object" || Array.isArray(a)) return false;
  const rec = a as Record<string, unknown>;
  const keys = Object.keys(b);
  return Object.keys(rec).length === keys.length && keys.every((k) => rec[k] === b[k]);
}

function matchesTajiEntry(parsed: unknown, entry: Entry): boolean {
  const taji = readTajiTable(parsed);
  if (!taji) return false;
  if (taji.command !== entry.command) return false;
  if (!Array.isArray(taji.args) || taji.args.length !== entry.args.length) return false;
  if (!entry.args.every((arg, i) => (taji.args as unknown[])[i] === arg)) return false;
  return sameStringRecord(taji.env, entry.env);
}

/** Strip matching TOML sections and key assignments from `raw`, keeping comments and every other table intact. */
function stripTomlSections(
  raw: string,
  dropSection: (header: string[]) => boolean,
  dropKey: (fullPath: string[]) => boolean,
): { text: string; removed: boolean } {
  const eol = raw.includes("\r\n") ? "\r\n" : "\n";
  const lines = raw.split(/\r?\n/);
  const kept: string[] = [];
  let currentHeader: string[] = [];
  let skippingSection = false;
  let skippingDepth = 0;
  let removed = false;
  for (const line of lines) {
    if (skippingDepth > 0) {
      skippingDepth += tomlBracketDelta(line);
      continue;
    }
    const header = tomlHeader(line);
    if (header) {
      currentHeader = header;
      skippingSection = dropSection(header);
      if (skippingSection) {
        removed = true;
        if (kept.length > 0 && kept[kept.length - 1].trim() === "") kept.pop();
      }
      if (!skippingSection) kept.push(line);
      continue;
    }
    if (skippingSection) continue;
    const assign = tomlKeyAssignment(line);
    if (assign && dropKey([...currentHeader, ...assign.path])) {
      removed = true;
      skippingDepth = Math.max(0, tomlBracketDelta(assign.rhs));
      continue;
    }
    kept.push(line);
  }
  while (kept.length > 0 && kept[kept.length - 1].trim() === "") kept.pop();
  return { text: kept.length > 0 ? kept.join(eol) + eol : "", removed };
}

function upsertTajiToml(file: string, entry: Entry): { success: boolean; path: string; error?: string } {
  try {
    const had = existsSync(file);
    const raw = had ? readFileSync(file, "utf8") : "";
    if (raw.trim()) Bun.TOML.parse(raw);
    const eol = raw.includes("\r\n") ? "\r\n" : "\n";
    const { text } = stripTomlSections(
      raw,
      (h) => h[0] === "mcp_servers" && h[1] === "taji" && (h.length === 2 || (h.length === 3 && h[2] === "env")),
      (p) => p[0] === "mcp_servers" && p[1] === "taji",
    );
    const block = formatTajiToml(entry).replace(/\n/g, eol);
    const out = text ? `${text}${eol}${block}${eol}` : `${block}${eol}`;
    const after = Bun.TOML.parse(out);
    if (!matchesTajiEntry(after, entry)) {
      return { success: false, path: file, error: "could not update mcp_servers.taji cleanly" };
    }
    if (had) backupOnce(file);
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, out);
    return { success: true, path: file };
  } catch (err) {
    return { success: false, path: file, error: err instanceof Error ? err.message : String(err) };
  }
}

function removeTajiToml(file: string): { success: boolean; path: string; removed: boolean; error?: string } {
  if (!existsSync(file)) return { success: true, path: file, removed: false };
  try {
    const raw = readFileSync(file, "utf8");
    const before = raw.trim() ? Bun.TOML.parse(raw) : {};
    const hadTaji = readTajiTable(before) !== undefined;
    const { text, removed } = stripTomlSections(
      raw,
      (h) => h[0] === "mcp_servers" && h[1] === "taji",
      (p) => p[0] === "mcp_servers" && p[1] === "taji",
    );
    if (!hadTaji && !removed) return { success: true, path: file, removed: false };
    const after = text.trim() ? Bun.TOML.parse(text) : {};
    if (readTajiTable(after) !== undefined) {
      return { success: false, path: file, removed: false, error: "could not remove mcp_servers.taji cleanly" };
    }
    if (!text && !lstatSync(file).isSymbolicLink()) {
      rmSync(file);
      return { success: true, path: file, removed: true };
    }
    backupOnce(file);
    writeFileSync(file, text);
    return { success: true, path: file, removed: true };
  } catch (err) {
    return { success: false, path: file, removed: false, error: err instanceof Error ? err.message : String(err) };
  }
}

const rmdirIfEmpty = (dir: string) => existsSync(dir) && readdirSync(dir).length === 0 && rmdirSync(dir);

/** The `taji` entry, as add-mcp and the Claude app both spell it. */
export type Entry = { command: string; args: string[]; env?: Record<string, string> };

/**
 * add-mcp detects the Claude app by its support dir, which a never-opened app
 * lacks: made here, before anything detects, wherever the app is installed.
 */
export function claudeAppDir(host: Host = HERE, apps = "/Applications"): void {
  if (host.platform !== "darwin" || !existsSync(join(apps, "Claude.app"))) return;
  mkdirSync(join(host.home, "Library", "Application Support", "Claude"), { recursive: true });
}

/**
 * The Claude app from the Store is MSIX: it reads its own copy of the config
 * under its package's LocalCache, which shadows %APPDATA%\Claude once it
 * exists, and add-mcp writes only the latter. So the
 * entry `mcp` gave the real file is merged into the package's copy, and
 * `remove` (`entry` null) takes it out again. Answers the line to print, null
 * where there is nothing to say.
 */
export function msix(entry: Entry | null, host: Host = HERE): string | null {
  const local = host.env.LOCALAPPDATA;
  if (host.platform !== "win32" || !local) return null;
  const refused = entry ? "not registered" : "not removed";
  let packaged: string[];
  try {
    packaged = readdirSync(join(local, "Packages"), { withFileTypes: true })
      .filter((dir) => dir.isDirectory() && /^claude_/i.test(dir.name))
      .map((dir) => join(local, "Packages", dir.name, "LocalCache", "Roaming", "Claude"))
      .filter((dir) => existsSync(dir) && statSync(dir).isDirectory());
  } catch {
    return null;
  }
  if (packaged.length > 1) return `${refused}: claude app (msix): ${packaged.length} Claude packages`;
  if (packaged.length === 0) return null;
  const file = join(packaged[0], "claude_desktop_config.json");
  if (!existsSync(file) || !statSync(file).isFile()) {
    return entry ? "not found: claude app (msix config)" : null;
  }
  try {
    // Windows PowerShell's -Encoding UTF8 writes a BOM, and JSON.parse refuses it.
    const raw = readFileSync(file, "utf8").replace(/^\uFEFF/, "");
    const config = raw.trim() ? JSON.parse(raw) : {};
    if (!config || typeof config !== "object" || Array.isArray(config)) throw new Error("not a JSON object");
    const servers = config.mcpServers && typeof config.mcpServers === "object" ? config.mcpServers : {};
    if (!entry && !Object.hasOwn(servers, "taji")) return null;
    if (entry) {
      const prev = servers.taji && typeof servers.taji === "object" ? (servers.taji as Record<string, unknown>).env : undefined;
      const env = mergedEnv(prev, entry.env?.TAJI_WIRE);
      servers.taji = { command: entry.command, args: entry.args, ...(env ? { env } : {}) };
    } else delete servers.taji;
    config.mcpServers = servers;
    backupOnce(file);
    // UTF-8 without a BOM, which is all writeFileSync writes.
    writeFileSync(file, JSON.stringify(config, null, 2));
    return entry ? "registered: claude app (msix)" : "removed: claude app (msix)";
  } catch (err) {
    return `${refused}: claude app (msix): ${err instanceof Error ? err.message : String(err)}`;
  }
}

const MUSE = "Muse Code";

/**
 * Muse Code's settings.json, which add-mcp 2.6.1 does not know;
 * null on Windows, where Muse documents no path.
 */
export function museSettings(host: Host = HERE): string | null {
  if (host.platform === "win32") return null;
  return join(host.env.XDG_CONFIG_HOME || join(host.home, ".config"), "muse", "settings.json");
}

/** The settings path where `<config>/muse/` exists, else null. */
export function museFound(host: Host = HERE): string | null {
  const file = museSettings(host);
  return file && existsSync(join(file, "..")) ? file : null;
}

/** settings.json as an object; {} where it is missing. Throws on anything not a JSON object. */
function museRead(file: string): Record<string, unknown> {
  if (!existsSync(file)) return {};
  const raw = readFileSync(file, "utf8");
  const config = raw.trim() ? JSON.parse(raw) : {};
  if (!config || typeof config !== "object" || Array.isArray(config)) throw new Error("not a JSON object");
  return config;
}

/**
 * The `taji` stdio server merged into Muse's settings.json, every other key
 * kept, or taken out (`entry` null). Muse refuses to start without
 * `schema_version`, so a file made or written here carries it.
 */
export function muse(entry: Entry | null, host: Host = HERE): { said: string; ok: boolean } {
  const file = museSettings(host);
  if (!file) return { said: `${entry ? "not registered" : "not removed"}: muse code: no path on this OS`, ok: false };
  const where = `${MUSE} (${tilde(file)})`;
  try {
    const config = museRead(file);
    const servers =
      config.mcp_servers && typeof config.mcp_servers === "object" ? (config.mcp_servers as Record<string, unknown>) : {};
    if (!entry && !Object.hasOwn(servers, "taji")) return { said: `nothing to remove: ${where}`, ok: true };
    if (entry) {
      const prev = servers.taji && typeof servers.taji === "object" ? (servers.taji as Record<string, unknown>).env : undefined;
      const env = mergedEnv(prev, entry.env?.TAJI_WIRE);
      servers.taji = { transport: "stdio", command: entry.command, args: entry.args, ...(env ? { env } : {}) };
    } else delete servers.taji;
    config.mcp_servers = servers;
    config.schema_version ??= 1;
    if (!entry && onlyEmptyTable(config, ["mcp_servers"], { schema_version: 1 }) && !lstatSync(file).isSymbolicLink()) {
      rmSync(file);
      return { said: `removed: ${where}`, ok: true };
    }
    backupOnce(file);
    mkdirSync(join(file, ".."), { recursive: true });
    writeFileSync(file, JSON.stringify(config, null, 2));
    return { said: `${entry ? "registered" : "removed"}: ${where}`, ok: true };
  } catch (err) {
    const why = err instanceof Error ? err.message : String(err);
    return { said: `${entry ? "not registered" : "not removed"}: muse code: ${why}`, ok: false };
  }
}

/** The command an entry runs however the agent spells it: `cmd` in Goose, an argv in OpenCode and fx. */
function commandOf(config: Record<string, unknown>): string | null {
  const { command, cmd } = config;
  if (typeof command === "string") return command;
  if (typeof cmd === "string") return cmd;
  if (Array.isArray(command) && typeof command[0] === "string") return command[0];
  return null;
}

/**
 * Every agent found, or the ones `named` of those, Muse apart since add-mcp
 * does not know it; a name add-mcp does not know, or one not found here, is
 * one `refused` line and a failure.
 */
async function found(
  named: string[],
  refused: string,
): Promise<{ chosen: AgentType[]; muse: boolean; failed: boolean }> {
  const here = await detectGlobalAgents();
  const museHere = museFound() !== null;
  if (named.length === 0) return { chosen: here, muse: museHere, failed: false };
  const chosen: AgentType[] = [];
  let museChosen = false;
  let failed = false;
  for (const id of new Set(named)) {
    if (id === "muse" && museHere) {
      museChosen = true;
    } else if (id === "muse") {
      console.log(`${refused}: ${MUSE}: not found on this machine`);
      failed = true;
    } else if (!Object.hasOwn(agents, id)) {
      console.log(`${refused}: ${id}: not an agent add-mcp knows`);
      failed = true;
    } else if (!here.includes(id as AgentType)) {
      console.log(`${refused}: ${agents[id as AgentType].displayName}: not found on this machine`);
      failed = true;
    } else {
      chosen.push(id as AgentType);
    }
  }
  return { chosen, muse: museChosen, failed };
}

type Row = { id: string; name: string; config: string; registered: boolean; command: string | null };

async function list(): Promise<number> {
  const rows: Row[] = (await listInstalledServers({ global: true })).map((agent) => {
    const taji = agent.servers.find((server) => server.serverName === "taji");
    return {
      id: agent.agentType,
      name: agent.displayName,
      config: tilde(agent.configPath),
      registered: taji !== undefined,
      command: taji ? commandOf(taji.config) : null,
    };
  });
  const settings = museFound();
  if (settings) {
    let taji: Record<string, unknown> | undefined;
    try {
      const servers = museRead(settings).mcp_servers as Record<string, Record<string, unknown>> | undefined;
      taji = servers?.taji;
    } catch {
      taji = undefined;
    }
    rows.push({
      id: "muse",
      name: MUSE,
      config: tilde(settings),
      registered: taji !== undefined,
      command: taji ? commandOf(taji) : null,
    });
  }
  console.log(JSON.stringify(rows));
  return 0;
}

async function mcp(target: string, named: string[]): Promise<number> {
  const wire = process.env.TAJI_WIRE;
  const entry: Entry = { command: target, args: ["mcp"], ...(wire ? { env: { TAJI_WIRE: wire } } : {}) };
  const { chosen, muse: museChosen, failed: missing } = await found(named, "not registered");
  const installed = new Map(
    (await listInstalledServers({ global: true })).map((a) => [
      a.agentType,
      a.servers.find((s) => s.serverName === "taji")?.config,
    ]),
  );
  let failed = missing;
  for (const agent of chosen) {
    const file = configPathOf(agent);
    if (agents[agent].format === "json" && existsSync(file) && !isValidJsonConfig(file)) {
      console.log(`not registered: ${agents[agent].displayName}: ${tilde(file)} is not valid JSON`);
      failed = true;
      continue;
    }
    const env = mergedEnv(envOf(installed.get(agent)), wire);
    const agentEntry: Entry = { command: target, args: ["mcp"], ...(env ? { env } : {}) };
    let done: { success: boolean; path: string; error?: string };
    if (agents[agent].format === "toml") {
      done = upsertTajiToml(file, agentEntry);
    } else {
      backupOnce(file);
      done = upsertServer(agent, "taji", agentEntry);
    }
    if (done.success) {
      console.log(`registered: ${agents[agent].displayName} (${tilde(done.path)})`);
    } else {
      console.log(`not registered: ${agents[agent].displayName}: ${done.error}`);
      failed = true;
    }
  }
  // The package's copy beside the file add-mcp wrote; whatever it says fails nothing.
  const said = named.length === 0 || named.includes("claude-desktop") ? msix(entry) : null;
  if (said) console.log(said);
  if (museChosen) {
    const done = muse(entry);
    console.log(done.said);
    failed ||= !done.ok;
  }
  return failed ? 1 : 0;
}

/** What `skills add <target> -g -y --copy` did: each agent's copy replaced, the shared one once. */
async function skills(target: string, named: string[]): Promise<number> {
  const { chosen, muse: museChosen, failed } = await found(named, "skill not installed");
  const name = basename(target);
  const homes = chosen.flatMap((a) => SKILL_HOMES[a] ?? []);
  let ok = !failed;
  if (homes.length > 0) {
    try {
      for (const dir of new Set(homes.map(skillsDirOf))) {
        rmSync(join(dir, name), { recursive: true, force: true });
        cpSync(target, join(dir, name), { recursive: true, dereference: true });
      }
      console.log(`skill: ${name} → ${homes.map((h) => h.name).join(", ")}`);
    } catch (err) {
      console.log(`skill not installed: ${err instanceof Error ? err.message : String(err)}`);
      ok = false;
    }
  }
  if (museChosen) {
    // Muse reads ~/.agents/skills: the shared copy just written for another agent, else one copied here.
    const shared = join(SHARED, name);
    try {
      if (!existsSync(shared)) cpSync(target, shared, { recursive: true });
      console.log(`skill: ${name} → ${MUSE}`);
    } catch (err) {
      console.log(`skill not installed: ${MUSE}: ${err instanceof Error ? err.message : String(err)}`);
      ok = false;
    }
  }
  return ok ? 0 : 1;
}

/** Whether `copy` is the shared copy itself, or that copy reached through a symlinked parent. */
function isShared(copy: string, shared: string): boolean {
  if (copy === shared) return true;
  try {
    return !lstatSync(copy).isSymbolicLink() && realpathSync(copy) === realpathSync(shared);
  } catch {
    return false;
  }
}

/** The entry from each agent named, found or not, and the skill's copy for each that has skills. */
export async function remove(named: string[], host: Host = HERE): Promise<number> {
  let failed = false;
  const here = await detectGlobalAgents();
  const chosen: AgentType[] = named.length === 0 ? [...here] : [];
  const museHasPath = museSettings(host) !== null;
  const museChosen = named.length === 0 ? museFound(host) !== null : named.includes("muse") && museHasPath;
  for (const id of new Set(named)) {
    if (id === "muse") {
      if (!museHasPath) {
        console.log(`not removed: ${MUSE}: not found on this machine`);
        failed = true;
      }
    } else if (Object.hasOwn(agents, id)) {
      chosen.push(id as AgentType);
    } else {
      console.log(`not removed: ${id}: not an agent add-mcp knows`);
      failed = true;
    }
  }
  const hasTaji = new Set(
    (await listInstalledServers({ global: true }))
      .filter((a) => a.servers.some((s) => s.serverName === "taji"))
      .map((a) => a.agentType),
  );
  for (const agent of chosen) {
    const file = configPathOf(agent);
    let done: { success: boolean; path: string; removed: boolean; error?: string };
    if (agents[agent].format === "toml") {
      done = removeTajiToml(file);
    } else {
      if (hasTaji.has(agent) && existsSync(file) && !onlyTajiTable(agent, file)) backupOnce(file);
      done = removeServer(agent, "taji");
    }
    const name = agents[agent].displayName;
    if (done.success) {
      console.log(`${done.removed ? "removed" : "nothing to remove"}: ${name} (${tilde(done.path)})`);
      if (done.removed) dropEmptyConfig(agent, done.path);
    } else {
      console.log(`not removed: ${name}: ${done.error}`);
      failed = true;
    }
  }
  const said = named.length === 0 || named.includes("claude-desktop") ? msix(null) : null;
  if (said) console.log(said);
  if (museChosen) {
    const done = muse(null, host);
    console.log(done.said);
    failed ||= !done.ok;
  }
  const skilled = chosen.flatMap((agent) => SKILL_HOMES[agent] ?? []);
  const shared = join(SHARED, "taji");
  // Each named agent's copy goes, and the shared one unless an agent found
  // here and not named still has its copy: what `skills remove` did.
  const stillHas = (agent: AgentType) => {
    const home = SKILL_HOMES[agent];
    if (chosen.includes(agent) || !home) return false;
    return lstatSync(join(skillsDirOf(home), "taji"), { throwIfNoEntry: false }) !== undefined;
  };
  if (skilled.length > 0) {
    for (const home of skilled) {
      for (const copy of new Set([join(skillsDirOf(home), "taji"), join(home.dir, "taji")])) {
        if (!isShared(copy, shared)) rmSync(copy, { recursive: true, force: true });
      }
    }
    if (!here.some(stillHas)) rmSync(shared, { recursive: true, force: true });
  }
  // Muse goes unless an agent found here and not named reads the shared copy.
  if (museChosen && existsSync(shared)) {
    const kept = here.some((agent) => !chosen.includes(agent) && SKILL_HOMES[agent]?.shared);
    if (!kept) rmSync(shared, { recursive: true, force: true });
  }
  if (existsSync(shared)) {
    const readers = [...skilled.filter((home) => home.shared), ...(museChosen ? [{ name: MUSE }] : [])];
    for (const { name } of readers) {
      console.log(`skill stays: ${name} (${tilde(shared)}): another agent still has it`);
    }
  }
  // What the install made and the removal left empty.
  const emptied = new Set([...skilled.map((home) => home.dir), ...(museChosen ? [SHARED] : [])]);
  emptied.forEach(rmdirIfEmpty);
  if (emptied.size > 0) rmdirIfEmpty(dirname(SHARED));
  return failed ? 1 : 0;
}

/** `--agent <id>`, repeated, and nothing else; null for anything else. */
function agentFlags(args: string[]): string[] | null {
  const ids: string[] = [];
  for (let i = 0; i < args.length; i += 2) {
    if (args[i] !== "--agent" || !args[i + 1]) return null;
    ids.push(args[i + 1]);
  }
  return ids;
}

function usage(): number {
  console.error(
    "usage: taji register list | mcp <abs taji> [--agent <id>]… | " +
      "skills <abs skill dir> [--agent <id>]… | remove [--agent <id>]…",
  );
  return 2;
}

async function main(mode: string | undefined, args: string[]): Promise<number> {
  const [target, ...flags] = args;
  const named = agentFlags(mode === "mcp" || mode === "skills" ? flags : args);
  if (named === null) return usage();
  if ((mode === "mcp" || mode === "skills") && (!target || target.startsWith("-"))) return usage();
  if (mode === "list" && args.length > 0) return usage();
  if (mode !== "list" && mode !== "mcp" && mode !== "skills" && mode !== "remove") return usage();
  // `TAJI_APPS_DIR` keeps a test's throwaway home off this machine's own Claude.app.
  claudeAppDir(HERE, process.env.TAJI_APPS_DIR ?? "/Applications");
  if (mode === "list") return list();
  if (mode === "mcp") return mcp(target, named);
  if (mode === "skills") return skills(target, named);
  return remove(named);
}

if (import.meta.main) {
  const [, , mode, ...args] = process.argv;
  process.exit(await main(mode, args));
}
