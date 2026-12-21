// A tool row in the chat says the work a call does, as it stands, and a running command shows its last lines.
import { holdWire, mountIn, registerDom } from "@taji/kit/test/dom";
import { expect, mock, test } from "bun:test";
import { EMPTY, fold, messages, type Transcript } from "./transcript";

registerDom("http://localhost/app/");
holdWire();
const real = await import("@assistant-ui/react");
mock.module("@assistant-ui/react", () => ({
  ...real,
  useAuiState: (pick: (s: unknown) => unknown) => pick({ thread: { capabilities: { answerToolCall: true }, voice: undefined }, optional: {} }),
}));
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { ToolCall } = await import("./Agent");

const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
type Part = Parameters<typeof ToolCall>[0];
/** The row of the call `updates` frame, its part's status as the kit gives it. */
async function row(status: object, ...updates: object[]) {
  const at = updates.reduce<Transcript>((was, update, n) => fold(was, "update", { update: { sessionUpdate: n ? "tool_call_update" : "tool_call", toolCallId: "t1", ...update } }), { ...EMPTY, busy: true });
  const part = messages(at, "claude").at(-1)!.content.at(-1) as unknown as Part;
  return mountIn(
    <QueryClientProvider client={client}>
      <ToolCall {...part} status={status as never} deskId="d1" agent="claude" name="Claude Code" />
    </QueryClientProvider>,
  );
}
const trigger = (mount: HTMLElement) => mount.querySelector('[data-slot="tool-fallback-trigger"]')!.textContent;
const WRITE = { title: "mcp__taji__call", status: "in_progress", rawInput: { route: "verb/plugins/gap-scanner/write", body: { files: {} } } };

test("a row says its work from its route as it runs, waits, ends or stops, and never the tool it went by", async () => {
  expect(trigger(await row({ type: "running" }, WRITE))).toBe("Building Gap scanner");
  expect(trigger(await row({ type: "complete" }, WRITE, { status: "completed" }))).toBe("Built Gap scanner");
  expect(trigger(await row({ type: "requires-action", reason: "interrupt" }, WRITE))).toBe("Waiting for you: Building Gap scanner");
  expect(trigger(await row({ type: "incomplete", reason: "error" }, WRITE, { status: "failed" }))).toBe("Failed: Building Gap scanner");
  expect(trigger(await row({ type: "incomplete", reason: "cancelled" }, WRITE))).toBe("Stopped: Building Gap scanner");
});

test("a tool that is not Taji's keeps its own name", async () => {
  expect(trigger(await row({ type: "complete" }, { title: "Grep", status: "completed" }))).toContain("Grep");
});

test("a running command shows its last lines, and all of them behind Show all once it ends", async () => {
  const shell = { title: "Bash", status: "in_progress", rawInput: { command: "make" } };
  const lines = Array.from({ length: 12 }, (_, n) => `line ${n}`);
  const output = { _meta: { terminal_output_delta: { data: `${lines.join("\n")}\n` } } };
  const running = await row({ type: "running" }, shell, output);
  const block = running.querySelector('[data-eid="agent.tool.console"]')!;
  expect(block.getAttribute("data-state")).toBe("running");
  expect(lines.filter((line) => block.textContent!.includes(line))).toEqual(["line 1", ...lines.slice(4)]);
  const ended = await row({ type: "complete" }, shell, output, { status: "completed" });
  expect(ended.querySelector('[data-eid="agent.tool.console"]')!.textContent).toContain("Show all 12 lines");
});
