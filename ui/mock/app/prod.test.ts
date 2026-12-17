import { afterAll, expect, test } from "bun:test";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import type { IncomingMessage, ServerResponse } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { layerRoutes } from "./prod";

const root = mkdtempSync(join(tmpdir(), "taji-prod-test-"));
afterAll(() => rmSync(root, { recursive: true, force: true }));

writeFileSync(join(root, "heavy.js"), "/* heavy */");
writeFileSync(join(root, "band.js"), "/* band */");
writeFileSync(join(root, "walls.js"), "/* walls */");

function call(handler: ReturnType<typeof layerRoutes>, url: string, host: string): { status: number; headers: Map<string, string>; body: string } {
  const headers = new Map<string, string>();
  let body = "";
  const res = {
    statusCode: 0,
    setHeader(name: string, value: string) {
      headers.set(name.toLowerCase(), value);
    },
    end(chunk?: string | Buffer) {
      body = chunk ? String(chunk) : "";
    },
  };
  handler({ method: "GET", url, headers: { host } } as IncomingMessage, res as unknown as ServerResponse, () => {
    throw new Error(`unexpected next() for ${url}`);
  });
  return { status: res.statusCode, headers, body };
}

test("layerRoutes uses the plugin's <label>.localhost frames host in script-src and the page's origin in frame-ancestors", () => {
  const origin = "http://localhost:57150";
  const handler = layerRoutes({ outsider: root, gate_loop: root, "taji-gex": root }, () => origin);

  // Frame document and script loaded from the plugin's own frames host (`framesAt`).
  const expected = `sandbox allow-scripts; default-src 'none'; script-src http://outsider.localhost:57150/plugin/outsider/ui/heavy.js; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors ${origin}`;
  expect(call(handler, "/plugin/outsider/layer/heavy", "outsider.localhost:57150").headers.get("content-security-policy")).toBe(expected);
  expect(call(handler, "/plugin/outsider/ui/heavy.js", "outsider.localhost:57150").headers.get("content-security-policy")).toBe(expected);

  // Escaped ids (`_` as `-0`, `-` as `-1`), matching `wire::frames_label` and `framesAt`.
  expect(call(handler, "/plugin/gate_loop/layer/band", "gate-0loop.localhost:57150").headers.get("content-security-policy")).toBe(
    `sandbox allow-scripts; default-src 'none'; script-src http://gate-0loop.localhost:57150/plugin/gate_loop/ui/band.js; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors ${origin}`,
  );
  expect(call(handler, "/plugin/taji-gex/layer/walls", "taji-1gex.localhost:57150").headers.get("content-security-policy")).toBe(
    `sandbox allow-scripts; default-src 'none'; script-src http://taji-1gex.localhost:57150/plugin/taji-gex/ui/walls.js; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors ${origin}`,
  );

  // Direct origin and foreign/mismatched Host headers fall back to the page origin (never echoed raw).
  const direct = `sandbox allow-scripts; default-src 'none'; script-src ${origin}/plugin/outsider/ui/heavy.js; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors ${origin}`;
  expect(call(handler, "/plugin/outsider/layer/heavy", "localhost:57150").headers.get("content-security-policy")).toBe(direct);
  expect(call(handler, "/plugin/outsider/layer/heavy", "other.localhost:57150").headers.get("content-security-policy")).toBe(direct);
});
