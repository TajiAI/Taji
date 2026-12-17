// A playbook picked with no agent linked: the ask box's line reads the run as the kernel frames each symbol read, clears
// once its answer opens, and says why a failed run stopped, or why a finished one opened no view.
import { registerDom, until } from "@taji/kit/test/dom";
import { expect, mock, test } from "bun:test";

registerDom("http://localhost/app/");

const host = await import("@taji/plugin/host");
mock.module("@taji/plugin/host", () => ({ ...host, agentFrames: () => {} }));
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { heard, queryClient: client } = await import("@taji/plugin/test");
const { default: Chat, useChat } = await import("./Chat");
const { ComposerOver } = await import("./composer");

const study = (done: number, state = "running") => ({ id: "s1", done, of: 30, state, card: null, elapsed_ms: null, kept_utc: null, reason: null, refused: null, spec: null });
const run = (id: string, more: Record<string, unknown>) => ({ id, assumed: [], card: null, gaps: [], read: {}, reason: null, studies: [study(0)], table: null, tables: [], text: null, view: null, ...more });

type Harness = {
  /** The runs the kernel serves at `playbooks/runs/<id>`, as they stand. */
  runs: Map<string, unknown>;
  /** The run the next `playbooks/<id>/run` answers with. */
  answer: (id: string) => void;
  latest: () => ReturnType<typeof useChat>;
  said: () => string | null;
  shown: () => string | null;
  framed: (path: string) => Promise<void>;
};

const offer = { id: "breakout-swing", question: "What is breaking out tonight?", on: "AAPL", params: {} };

async function withChat(ids: string[], body: (at: Harness) => Promise<void>) {
  const runs = new Map<string, unknown>(ids.map((id) => [id, run(id, {})]));
  let next = ids[0]!;
  const fake = (async (url: string) => {
    const reading = String(url).split("/read/desk/d/playbooks/runs/")[1];
    if (reading !== undefined) return new Response(JSON.stringify(runs.get(reading)), { status: 200 });
    if (String(url).includes("/verb/desk/d/playbooks/")) return new Response(JSON.stringify(runs.get(next)), { status: 200 });
    return new Promise<Response>(() => {});
  }) as unknown as typeof fetch;
  const prev = [globalThis.fetch, window.fetch] as const;
  globalThis.fetch = fake;
  window.fetch = fake;
  client.setQueryData(["read", "agent/adapters"], [{ id: "claude", name: "Claude Code", installed: false, why: "Install Claude Code", last: false }]);
  let latest!: ReturnType<typeof useChat>;
  const Probe = () => ((latest = useChat()), null);
  const mount = document.body.appendChild(document.createElement("div"));
  const root = createRoot(mount);
  let seq = 100;
  try {
    await act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <Chat deskId="d">
            <Probe />
            <ComposerOver />
          </Chat>
        </QueryClientProvider>,
      ),
    );
    await body({
      runs,
      answer: (id) => (next = id),
      latest: () => latest,
      said: () => latest.said?.text ?? null,
      shown: () => mount.querySelector('[data-eid="agent.reading"]')?.textContent ?? null,
      framed: (path) => act(async () => heard("changed", { type: "changed", seq: ++seq, paths: [{ path }] })),
    });
  } finally {
    [globalThis.fetch, window.fetch] = prev;
    await act(async () => root.unmount());
    mount.remove();
  }
}

test("a picked playbook's line reads 0 of 30, then 18 of 30 as its study is framed, and clears once its answer opens; a failed run says why", () =>
  withChat(["r1", "r2"], async ({ runs, answer, latest, said, shown, framed }) => {
    await act(async () => latest().runOffer(offer));
    await until(() => said() === "Reading 0 of 30 symbols…");
    expect(shown()).toBe("Reading 0 of 30 symbols…");

    runs.set("r1", run("r1", { studies: [study(18)] }));
    await framed("desk/d/studies/s1");
    await until(() => said() === "Reading 18 of 30 symbols…");
    expect(shown()).toBe("Reading 18 of 30 symbols…");

    runs.set("r1", run("r1", { studies: [study(30, "done")], text: "Breakouts", view: { pane: 9 } }));
    await framed("desk/d/layout");
    await until(() => said() === null);
    expect(shown()).toBeNull();

    answer("r2");
    await act(async () => latest().runOffer(offer));
    await until(() => said() === "Reading 0 of 30 symbols…");
    runs.set("r2", run("r2", { studies: [study(4, "failed")], reason: "step 1: no bars for equity:ZZZ" }));
    await framed("desk/d/studies/s1");
    await until(() => said() === "step 1: no bars for equity:ZZZ");
    expect(shown()).toBeNull();
    expect(latest().refusal).toBe("step 1: no bars for equity:ZZZ");
  }));

test("a playbook whose steps end but whose view the desk refused says the gap's no view sentence instead of clearing", () =>
  withChat(["r3"], async ({ runs, latest, said, shown, framed }) => {
    await act(async () => latest().runOffer(offer));
    await until(() => said() === "Reading 0 of 30 symbols…");
    const gap = { symbol: null, why: "no view: no window", tried: [], need: { product: "taji.card", span: "live" }, would: [] };
    runs.set("r3", run("r3", { studies: [study(30, "done")], text: "Breakouts", gaps: [gap] }));
    await framed("desk/d/studies/s1");
    await until(() => said() !== "Reading 0 of 30 symbols…");
    expect(said()).toBe("no view: no window");
    expect(shown()).toBeNull();
    expect(latest().refusal).toBe("no view: no window");
  }));
