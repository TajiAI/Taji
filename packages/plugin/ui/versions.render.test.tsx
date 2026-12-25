// The version menu over a fetch that records each read and post: a written plugin's (`plugins/<id>`) and a Desk custom's (`desk/<d>/indicators/<name>`).
import { afterAll, afterEach, beforeAll, beforeEach, expect, test } from "bun:test";
import { registerDom, until } from "@taji/kit/test/dom";

registerDom("http://localhost/app/");
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { Versions, runsBefore, seatAt } = await import("../index");

let client: InstanceType<typeof QueryClient>;
let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
let reads: string[] = [];
let posts: { path: string; body: unknown }[] = [];
let answer: { status: number; body: unknown } = { status: 200, body: {} };
const realFetch = globalThis.fetch;

beforeAll(() => {
  globalThis.fetch = ((url: RequestInfo | URL, init?: RequestInit) => {
    if (init?.method !== "POST") {
      reads.push(String(url));
      return new Promise<Response>(() => {});
    }
    posts.push({ path: String(url).replace(/^.*\/verb\//, ""), body: JSON.parse(String(init.body)) });
    return Promise.resolve(new Response(JSON.stringify(answer.body), { status: answer.status }));
  }) as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = realFetch;
});
beforeEach(() => {
  reads = [];
  posts = [];
  answer = { status: 200, body: {} };
  client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

const at = Math.floor(Date.now() / 1000) - 3600;

async function draw(base: string, onSaid?: (line: string, seated: boolean) => void, keys?: { "data-tip-keys"?: string }) {
  await act(async () => {
    root.render(
      <QueryClientProvider client={client}>
        <Versions base={base} tip="Versions of pulse" className="lg-versions" eid="legend.versions" onSaid={onSaid} keys={keys}>
          <span className="said">pulse</span>
        </Versions>
      </QueryClientProvider>,
    );
  });
  return host.querySelector<HTMLElement>('[data-eid="legend.versions"]')!;
}

async function open(trigger: HTMLElement) {
  await act(async () => trigger.click());
  await until(() => document.querySelector('[data-eid="versions"]') !== null);
  return [...document.querySelectorAll<HTMLElement>('[data-eid="version"]')];
}

test("the trigger is a button wearing the caller's class, eid, tip and children, and reads nothing until it opens", async () => {
  const trigger = await draw("desk/d/indicators/pulse");
  expect(trigger.tagName).toBe("BUTTON");
  expect(trigger.className).toContain("lg-versions");
  expect(trigger.getAttribute("data-tip")).toBe("Versions of pulse");
  expect(trigger.querySelector(".said")?.textContent).toBe("pulse");
  expect(trigger.querySelector(".glass-ui-select__icon")).not.toBeNull();
  expect(reads).toEqual([]);
  await act(async () => trigger.click());
  await until(() => reads.length > 0);
  expect(reads.map((url) => url.replace(/^.*\/read\//, ""))).toEqual(["desk/d/indicators/pulse/versions"]);
});

test("a Desk custom's versions list newest first, each @N with its note and time, the seated one checked; a pick posts {version} to its seat and says what runs", async () => {
  client.setQueryData(["read", "desk/d/indicators/pulse/versions"], {
    head: 2,
    seated: 2,
    versions: [
      { version: 1, note: "first cut", at_utc: at },
      { version: 2, note: "smooth it", at_utc: at },
    ],
  });
  const said: [string, boolean][] = [];
  const rows = await open(await draw("desk/d/indicators/pulse", (line, seated) => said.push([line, seated])));
  expect(rows.map((row) => row.querySelector(".pv-n")?.textContent)).toEqual(["@2", "@1"]);
  expect(rows.map((row) => row.querySelector(".pv-note")?.textContent)).toEqual(["smooth it", "first cut"]);
  expect(rows.map((row) => row.getAttribute("aria-checked"))).toEqual(["true", "false"]);
  expect(rows.every((row) => row.querySelector(".pv-at")?.textContent === "1 hour ago")).toBe(true);
  await act(async () => rows[1]!.click());
  expect(posts).toEqual([{ path: "desk/d/indicators/pulse/seat", body: { version: 1 } }]);
  await until(() => said.length > 0);
  expect(said).toEqual([["Now runs @1.", true]]);
});

test("a written plugin's version names the version it was forked from after its note", async () => {
  client.setQueryData(["read", "plugins/levels/versions"], {
    follow: true,
    head: 2,
    seated: 1,
    versions: [
      { version: 1, at_utc: at, from: null, hosts: [], note: "rank", sha256: "" },
      { version: 2, at_utc: at, from: "other@2", hosts: [], note: "cap", sha256: "" },
    ],
  });
  const rows = await open(await draw("plugins/levels"));
  expect(rows.map((row) => row.querySelector(".pv-note")?.textContent)).toEqual(["cap, from other@2", "rank"]);
  expect(rows.map((row) => row.getAttribute("aria-checked"))).toEqual(["false", "true"]);
});

test("a version that changed expected answers says each sentence on its own line under its note", async () => {
  const told = ["two-prints (the trader said so): `short_interest` at 2026-01-30 was 1500, now 3000", "flat (worked by hand): case was dropped"];
  client.setQueryData(["read", "plugins/levels/versions"], {
    head: 2,
    seated: 2,
    versions: [
      { version: 1, note: "first cut", at_utc: at, expected_changed: [] },
      { version: 2, note: "both prints", at_utc: at, expected_changed: told },
    ],
  });
  const rows = await open(await draw("plugins/levels"));
  expect(rows.map((row) => [...row.querySelectorAll(".pv-note,.pv-moved")].map((line) => line.textContent))).toEqual([["both prints", ...told], ["first cut"]]);
});

test("a refused pick says the kernel's line through onSaid", async () => {
  client.setQueryData(["read", "desk/d/indicators/pulse/versions"], { head: 2, seated: 2, versions: [{ version: 1, note: "", at_utc: at }, { version: 2, note: "", at_utc: at }] });
  answer = { status: 422, body: { error: "compile", reason: "@1 did not compile; write it again" } };
  const said: [string, boolean][] = [];
  const rows = await open(await draw("desk/d/indicators/pulse", (line, seated) => said.push([line, seated])));
  await act(async () => rows[1]!.click());
  await until(() => said.length > 0);
  expect(said).toEqual([["@1 did not compile; write it again", false]]);
});

test("seatAt posts {version} to <base>/seat: null on 200, else the refusal's line", async () => {
  expect(await seatAt("desk/d/playbooks/open", 3)).toBeNull();
  answer = { status: 404, body: { error: "version" } };
  expect(await seatAt("plugins/levels", 9)).toBe("Version");
  expect(posts).toEqual([
    { path: "desk/d/playbooks/open/seat", body: { version: 3 } },
    { path: "plugins/levels/seat", body: { version: 9 } },
  ]);
});

test("a version that did not compile draws disabled, its note followed by · did not compile, and a press seats nothing", async () => {
  client.setQueryData(["read", "desk/d/indicators/pulse/versions"], {
    head: 2,
    seated: 1,
    versions: [
      { version: 1, note: "first cut", at_utc: at, runs: true },
      { version: 2, note: "smooth it", at_utc: at, runs: false },
    ],
  });
  const rows = await open(await draw("desk/d/indicators/pulse"));
  expect(rows.map((row) => row.querySelector(".pv-note")?.textContent)).toEqual(["smooth it · did not compile", "first cut"]);
  // The reason is its own span, drawn at full secondary ink while the row dims.
  expect(rows.map((row) => row.querySelector(".pv-why")?.textContent ?? null)).toEqual([" · did not compile", null]);
  expect(rows.map((row) => row.getAttribute("aria-disabled"))).toEqual(["true", null]);
  await act(async () => rows[0]!.click());
  expect(posts).toEqual([]);
});

test("the trigger wears the key its caller names", async () => {
  const trigger = await draw("plugins/levels", undefined, { "data-tip-keys": "⌘ ⌥ V" });
  expect(trigger.getAttribute("data-tip-keys")).toBe("⌘ ⌥ V");
});

test("runsBefore is the newest version below the seated one that runs, a written plugin's (no runs) each; none below @1 or none seated", () => {
  const listed = (seated: number | null, ...runs: (boolean | undefined)[]) => ({ seated, versions: runs.map((one, k) => ({ version: k + 1, note: "", at_utc: 0, ...(one === undefined ? {} : { runs: one }) })) });
  expect(runsBefore(listed(3, undefined, undefined, undefined))).toBe(2);
  expect(runsBefore(listed(3, true, false, true))).toBe(1);
  expect(runsBefore(listed(3, false, false, false))).toBeNull();
  expect(runsBefore(listed(1, true))).toBeNull();
  expect(runsBefore(listed(null, true, true))).toBeNull();
});
