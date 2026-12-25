#!/usr/bin/env bun
// Taji as a stdio MCP server on protocol 2026-07-28 and the 2025-era handshake:
// one process per agent session, serving the catalog (`server.ts`) off the wire
// on 127.0.0.1:$TAJI_WIRE (unset or `0`: the port in `<state dir>/wire-port`).
// Nine tools, the same whatever Taji runs: `describe` finds a route, `read`,
// `call`, `commit`, `stage` and `order` reach it, `wait` waits, `ui_open` opens Taji's
// window and `link_choose` links a venue; there are no resources.
// Headless Taji is the state owner — this holds nothing, so the desks and the
// book outlive the session. When nothing listens on the port, the first
// request boots Taji headless (`TAJI_BIN`, else `taji` beside this binary),
// detached, so it outlives the bridge.
//
// Register the bundled bridge, or this file for dev (`-s user` is every project's; the
// name comes before `-e`, which swallows what follows it; `taji.exe` on Windows):
//   claude mcp add -s user taji -e TAJI_WIRE=7780 -- /Applications/Taji.app/Contents/Resources/bin/taji mcp
//   claude mcp add -s user taji -e TAJI_WIRE=7780 -- <repo>/target/debug/taji mcp
// Other clients: `taji register mcp <abs taji> --agent <id>`.
// Add `-e TAJI_STATE_DIR=<dir>` when Taji runs on one: the token is read there.
// No tool takes a secret: keys and the vault's backup password go in on Taji's own
// window's link sheet (`ui_open` with a `form`) or through `taji-link` (`link.ts`);
// the device (Touch ID, Windows Hello) is asked by the kernel itself.
import { StdioServerTransport } from "@modelcontextprotocol/server/stdio";
import { boot } from "./boot";
import { serveTaji } from "./server";
import { relaySkill } from "./skill";
import { agentToken, wirePort } from "./wire";

try {
  relaySkill();
} catch (err) {
  console.error(`taji: the skill was not laid again: ${err instanceof Error ? err.message : String(err)}`);
}

const transport = new StdioServerTransport();
serveTaji(
  {
    port: wirePort,
    token: agentToken(),
    boot: () => boot(agentToken),
    picker: true,
    // The Agent panel names the chat it started this bridge for.
    loaded: process.env.TAJI_CHAT !== undefined,
  },
  transport,
);
// Claude Code hung up, or Taji quit and the server closed behind it: either
// way a bridge with no one on one end is nothing.
const closed = transport.onclose;
transport.onclose = () => {
  closed?.();
  process.exit(0);
};
