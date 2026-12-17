#!/usr/bin/env bun
// `taji-cli`: the bridge's route catalog from a shell, on the same `agent-token` and refusals as the MCP tools.
//   taji-cli describe [<route> | --under <path> | --q <words>] [--page <n>]
//   taji-cli read <route> [<key>=<value>...] [--out <file>]
//   taji-cli call|commit|stage|order <route> [<json object> | -]
//   taji-cli wait <path> [--timeout <ms>] [--since <seq>]
// Every verb but `read` is the bridge's tool of that name; `read` is the tool less its 24 KB budget, and
// `--out` follows `meta.cursor` through every page into one file. stdout is the answer verbatim.
// `--wire-token` acts on `<state dir>/wire-token` and the catalog's `local` scope, for the user's own scripts;
// the kernel still holds what it holds for approval.
// Exit: 0 answered; 1 refused or failed; 2 usage; 3 held for the user's approval in Taji's window.
// `TAJI_WIRE`, `TAJI_STATE_DIR` and `TAJI_BIN` are read as `stdio.ts` reads them; nothing listening boots Taji.
import { resolve } from "node:path";
import { parseArgs } from "node:util";
import { boot } from "./boot";
import type { Scope } from "./catalog";
import { blocks } from "./provenance";
import { type TajiTools, tajiTools } from "./tools";
import { agentToken, type Image, wirePort, wireToken } from "./wire";

export type Io = {
  out(text: string): Promise<void>;
  err(text: string): void;
  stdin(): Promise<string>;
  write(path: string, data: string | Uint8Array): Promise<void>;
};

const USAGE = `usage:
  taji-cli describe [<route> | --under <path> | --q <words>] [--page <n>]
  taji-cli read <route> [<key>=<value>...] [--out <file>]
  taji-cli call|commit|stage|order <route> [<json object> | -]
  taji-cli wait <path> [--timeout <ms>] [--since <seq>]
  --wire-token, on any verb: act on wire-token, not agent-token`;

class Usage extends Error {}

const parse = (args: string[]) =>
  parseArgs({
    args,
    strict: true,
    allowPositionals: true,
    options: {
      under: { type: "string" },
      q: { type: "string" },
      page: { type: "string" },
      out: { type: "string" },
      timeout: { type: "string" },
      since: { type: "string" },
      "wire-token": { type: "boolean" },
    },
  });

/** The bridge on `scope`'s token, as the entry block and `stdio.ts` make it. */
export function connect(scope: Scope): TajiTools {
  const token = scope === "local" ? wireToken : agentToken;
  return tajiTools({
    port: wirePort,
    token: token(),
    scope,
    boot: () => boot(token),
  });
}

const counted = (flag: string, value: string | undefined) => {
  if (value !== undefined && !/^\d+$/.test(value)) throw new Usage(`--${flag} is an integer`);
  return value === undefined ? undefined : Number(value);
};

const isImage = (body: unknown): body is Image => (body as Partial<Image> | null)?.type === "image";

export async function run(
  argv: string[],
  open: (scope: Scope) => Pick<TajiTools, "call" | "get">,
  io: Io,
): Promise<number> {
  const say = (text: string) => io.err(text.split("\n").map((line) => `taji-cli: ${line}`).join("\n"));
  try {
    let parsed: ReturnType<typeof parse>;
    try {
      parsed = parse(argv);
    } catch (err) {
      throw new Usage(err instanceof Error ? err.message : String(err));
    }
    const { values, positionals } = parsed;
    const [verb, route, ...rest] = positionals;
    const only = (...names: string[]) => {
      for (const name of Object.keys(values)) {
        if (name !== "wire-token" && !names.includes(name)) throw new Usage(`--${name} does not belong to \`${verb}\``);
      }
    };
    const taji = () => open(values["wire-token"] ? "local" : "agent");

    if (verb === "describe") {
      only("under", "q", "page");
      if (rest.length > 0) throw new Usage("describe takes one route");
      if ([route, values.under, values.q].filter((one) => one !== undefined).length > 1) {
        throw new Usage("describe takes one of a route, --under and --q");
      }
      if (values.page !== undefined && !/^[1-9]\d*$/.test(values.page)) throw new Usage("--page is an integer of 1 or more");
      const args: Record<string, unknown> = {};
      if (route !== undefined) args.route = route;
      if (values.under !== undefined) args.under = values.under;
      if (values.q !== undefined) args.q = values.q;
      if (values.page !== undefined) args.page = Number(values.page);
      const answer = await taji().call("describe", args);
      const text = answer.content.map((part) => (part.type === "text" ? part.text : "")).join("\n");
      if (answer.isError) {
        say(text);
        return 1;
      }
      await io.out(`${text}\n`);
      return 0;
    }

    if (verb === "read") {
      only("out");
      if (route === undefined) throw new Usage("read takes a route");
      const query: Record<string, string> = {};
      for (const word of rest) {
        const at = word.indexOf("=");
        if (at < 0) throw new Usage(`\`${word}\` is no key=value`);
        query[word.slice(0, at)] = word.slice(at + 1);
      }
      const args = { route, ...(Object.keys(query).length > 0 ? { query } : {}) };
      if (values.out === undefined) {
        const { body, untrusted } = await taji().get(args, false);
        if (isImage(body)) throw new Usage("this route answers a PNG: give --out <file>");
        await io.out(`${JSON.stringify(body)}\n`);
        for (const block of blocks(untrusted)) io.err(block);
        return 0;
      }
      const { body, untrusted } = await taji().get(args, true);
      const path = resolve(values.out);
      const data = isImage(body) ? Buffer.from(body.data, "base64") : JSON.stringify(body);
      const rows = !isImage(body) && Array.isArray(body.rows) ? body.rows.length : undefined;
      await io.write(path, data);
      const bytes = typeof data === "string" ? Buffer.byteLength(data) : data.length;
      await io.out(`${JSON.stringify({ out: path, bytes, ...(rows === undefined ? {} : { rows }), ...(untrusted.length === 0 ? {} : { untrusted }) })}\n`);
      for (const block of blocks(untrusted)) io.err(block);
      return 0;
    }

    if (verb === "wait") {
      only("timeout", "since");
      if (route === undefined || rest.length > 0) throw new Usage("wait takes one path");
      const args: Record<string, unknown> = { path: route };
      const [timeout_ms, since] = [counted("timeout", values.timeout), counted("since", values.since)];
      if (timeout_ms !== undefined) args.timeout_ms = timeout_ms;
      if (since !== undefined) args.since = since;
      const answer = await taji().call("wait", args);
      const text = answer.content.map((part) => (part.type === "text" ? part.text : "")).join("\n");
      if (answer.isError) {
        say(text);
        return 1;
      }
      await io.out(`${text}\n`);
      return 0;
    }

    if (verb === "call" || verb === "commit" || verb === "stage" || verb === "order") {
      only();
      if (route === undefined) throw new Usage(`${verb} takes a route`);
      if (rest.length > 1) throw new Usage(`${verb} takes one body`);
      const args: Record<string, unknown> = { route };
      if (rest[0] !== undefined) {
        let body: unknown;
        try {
          body = JSON.parse(rest[0] === "-" ? await io.stdin() : rest[0]);
        } catch {
          throw new Usage("the body is not JSON");
        }
        if (typeof body !== "object" || body === null || Array.isArray(body)) throw new Usage("the body is a JSON object");
        args.body = body;
      }
      const answer = await taji().call(verb, args);
      const text = answer.content.map((part) => (part.type === "text" ? part.text : "")).join("\n");
      if (answer.isError) {
        say(text);
        return 1;
      }
      const [first = "", ...later] = text.split("\n");
      let held: { approval?: unknown } | undefined;
      try {
        const parsed: unknown = JSON.parse(first);
        if (typeof parsed === "object" && parsed !== null && !Array.isArray(parsed) && "approval" in parsed) held = parsed;
      } catch {}
      await io.out(`${first}\n`);
      if (held) {
        const id = String(held.approval);
        say(`held, not done: approve it in Taji's window; \`taji-cli wait approvals\`, then \`taji-cli read read/approvals/${id}\``);
        return 3;
      }
      if (later.length > 0) say(later.join("\n"));
      return 0;
    }

    throw new Usage(verb === undefined ? "no verb" : `no verb \`${verb}\``);
  } catch (err) {
    if (err instanceof Usage) {
      say(`${err.message}\n${USAGE}`);
      return 2;
    }
    say(err instanceof Error ? err.message : String(err));
    return 1;
  }
}

if (import.meta.main) {
  let taji: TajiTools | undefined;
  const code = await run(process.argv.slice(2), (scope) => (taji = connect(scope)), {
    out: async (text) => void (await Bun.write(Bun.stdout, text)),
    err: (text) => void process.stderr.write(`${text}\n`),
    stdin: () => Bun.stdin.text(),
    write: async (path, data) => void (await Bun.write(path, data)),
  });
  taji?.close();
  process.exit(code);
}
