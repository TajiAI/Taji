// The voice toggle, notice, call bar and dock over a scripted opener: what each act asks of the session, and what each answer draws.
import { registerDom, until } from "@taji/kit/test/dom";
import { afterEach, expect, jest, mock, spyOn, test } from "bun:test";

registerDom("http://localhost/app/");
// Chimes need an audio device: each one played is recorded instead.
const chimed: string[] = [];
mock.module("./chimes", () => ({ chime: (which: string) => void chimed.push(which) }));
// The picker's opening clip is Vite's `import.meta.glob`, which Bun lacks: a picker left open past it would throw.
mock.module("./voiceSamples", () => ({ samples: () => [] }));
// A read no test seeds waits forever rather than reaching for a kernel.
globalThis.fetch = window.fetch = (() => new Promise<Response>(() => {})) as unknown as typeof fetch;

const acted: string[] = [];
const shell = await import("@taji/plugin/window");
mock.module("@taji/plugin/window", () => ({ ...shell, openView: (view: string) => acted.push(`view ${view}`), unlockAgain: () => acted.push("unlock") }));
const place = await import("./place");
mock.module("./place", () => ({ ...place, showAgent: (at: string) => acted.push(`agent ${at}`) }));
// The bar's clock: `performance.now()`, moved by `later` with the fake timers.
let clock = 1_000;
spyOn(performance, "now").mockImplementation(() => clock);
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { toggleVoice, VoiceLayer, VoiceNotice, VoiceToggle } = await import("./VoiceLayer");
const { default: VoiceCard } = await import("./VoiceCard");
const { ComposerDrawn, litOf, VoiceBar, VoiceDock } = await import("./VoiceBar");
const { seat, statusOf } = await import("./voiceState");
const { hold, setting } = await import("@taji/plugin/state/settings");
type Hears = import("./voiceState").Hears;
type Ended = import("./voiceState").Ended;

const OPENAI = { id: "openai", name: "OpenAI", fields: ["key"], state: "linked", error: null, voices: [] };
const VOICES = [
  { id: "marin", name: "Marin", tone: null },
  { id: "cedar", name: "Cedar", tone: null },
];

/** A seated opener that records every call; `hears` is the last open's. */
function scripted() {
  const calls: unknown[][] = [];
  const script = { calls, hears: null as Hears | null };
  seat((...args) => {
    calls.push(["open", ...args.filter((one) => typeof one !== "object")]);
    script.hears = args[1];
    return { rebind: (desk) => void calls.push(["rebind", desk]), mute: (on) => void calls.push(["mute", on]), muteVoice: () => {}, speed: () => {}, close: () => void calls.push(["close"]) };
  });
  return script;
}

let unmount = async () => {};
afterEach(async () => {
  await unmount();
  seat(null);
  acted.length = 0;
  chimed.length = 0;
  hold("voice.openai.voice", null);
  hold("voice.gemini.voice", null);
  hold("voice.provider", null);
  hold("voice.speed", null);
});

/** `bar`: a composer's call bar is mounted, as every composer mounts one; `drawn`, its composer is on screen. */
async function mount({ desk = "d1" as string | null, rows = [OPENAI] as unknown[], hand = null as string | null, bar = true, drawn = true } = {}) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", "voice"], rows);
  client.setQueryData(["read", "agent/chats/d1"], [{ session: "s1", agent: "claude", title: null, at: null, pinned: false }]);
  client.setQueryData(["read", "agent"], { hands: hand ? [{ session: "s1", agent: "claude", name: "Claude Code", state: hand, why: null, last: null, flow: null }] : [] });
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  const draw = (next: { desk?: string | null } = {}) => {
    desk = next.desk === undefined ? desk : next.desk;
    return act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <VoiceLayer desk={desk}>
            <form>
              <ComposerDrawn.Provider value={drawn}>{bar && <VoiceBar />}</ComposerDrawn.Provider>
              <VoiceNotice />
              <VoiceCard />
              <VoiceToggle />
            </form>
            <VoiceDock />
          </VoiceLayer>
        </QueryClientProvider>,
      ),
    );
  };
  await draw();
  unmount = async () => {
    await act(async () => root.unmount());
    host.remove();
    unmount = async () => {};
  };
  return { draw, root };
}

const $ = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);
const run = (fn: () => void) => act(async () => fn());
const click = (eid: string) => run(() => $(eid)!.click());
const toggle = () => $("agent.voice")!;
const said = () => document.querySelector(".said-unseen")!.textContent;
const READY = { provider: "openai", name: "OpenAI", voice: "marin", desk: "d1", session: "v1" };

async function on(script: ReturnType<typeof scripted>) {
  await click("agent.voice");
  await run(() => script.hears!.ready(READY));
}

/** `quiet` is below the hearing threshold once scaled (1/64 * 6 < .15); `loud` is above it (1/32 * 6 = .1875). */
const quiet = 1 / 64;
const loud = 1 / 32;

test("no control is drawn without a voice row, a desk or a seated opener", async () => {
  for (const setup of [{ rows: [] }, { desk: null }]) {
    scripted();
    await mount(setup);
    expect($("agent.voice")).toBeNull();
    await unmount();
  }
  seat(null);
  await mount();
  expect($("agent.voice")).toBeNull();
  await unmount();
  scripted();
  await mount();
  expect(toggle().getAttribute("aria-pressed")).toBe("false");
  expect($("agent.voice.said")).toBeNull();
});

test("a click opens once with the desk and the linked provider; the toggle's attributes follow each state", async () => {
  const script = scripted();
  await mount();
  expect(toggle().getAttribute("aria-pressed")).toBe("false");
  for (const name of ["data-at", "aria-busy", "data-speaking", "data-hearing"]) expect(toggle().hasAttribute(name), name).toBe(false);
  expect(toggle().dataset.tip).toBe("Voice");

  await click("agent.voice");
  expect(script.calls).toEqual([["open", "d1", "openai"]]);
  expect(toggle().getAttribute("aria-pressed")).toBe("true");
  expect(toggle().dataset.at).toBe("opening");
  expect(toggle().getAttribute("aria-busy")).toBe("true");
  expect(toggle().dataset.tip).toBe("Voice: connecting");

  await run(() => script.hears!.ready(READY));
  expect(toggle().getAttribute("aria-pressed")).toBe("true");
  expect(toggle().dataset.at).toBe("on");
  expect(toggle().hasAttribute("aria-busy")).toBe(false);
  expect(toggle().hasAttribute("data-speaking")).toBe(false);
  expect(toggle().dataset.tip).toBe("Voice on: OpenAI is listening");
  expect(toggle().getAttribute("aria-label")).toBe("Voice");

  await run(() => script.hears!.speaking(true));
  expect(toggle().hasAttribute("data-speaking")).toBe(true);
  await run(() => script.hears!.speaking(false));
  expect(toggle().hasAttribute("data-speaking")).toBe(false);
  expect(script.calls).toEqual([["open", "d1", "openai"]]);
});

test("the icon is six paths the bars' CSS weighs", async () => {
  const script = scripted();
  await mount();
  await on(script);
  expect(toggle().querySelectorAll("svg path").length).toBe(6);
});

test("voice on is announced when it opens, voice off when the user turns it off, and an end only by the notice's alert", async () => {
  const script = scripted();
  await mount();
  expect(said()).toBe("");
  await click("agent.voice");
  expect(said()).toBe("");
  await run(() => script.hears!.ready(READY));
  expect(said()).toBe("Voice on. OpenAI is listening.");
  await click("agent.voice");
  expect(said()).toBe("Voice off.");

  await on(script);
  expect(said()).toBe("Voice on. OpenAI is listening.");
  await run(() => script.hears!.ended({ reason: "provider", say: "OpenAI ended the conversation." }));
  expect(said()).toBe("Voice on. OpenAI is listening.");
  expect(document.querySelector('[role="alert"]')!.textContent).toBe("OpenAI ended the conversation.");

  await click("agent.voice.dismiss");
  await click("agent.voice");
  await click("agent.voice");
  expect(said()).toBe("Voice off.");
});

test("level writes --in and --out as min(1, rms * 6), and data-hearing comes on at .15 and goes after ten quiet chunks", async () => {
  const script = scripted();
  await mount();
  await on(script);
  const level = (input: number, output = 0) => run(() => script.hears!.level(input, output));
  const style = (name: string) => toggle().style.getPropertyValue(name);

  await level(0.125, 0.0625);
  expect(style("--in")).toBe("0.75");
  expect(style("--out")).toBe("0.375");
  await level(0.5, 0.5);
  expect(style("--in")).toBe("1");
  expect(style("--out")).toBe("1");

  expect(toggle().hasAttribute("data-hearing")).toBe(true);
  for (let chunk = 0; chunk < 10; chunk++) await level(quiet);
  expect(toggle().hasAttribute("data-hearing")).toBe(false);
  await level(quiet);
  expect(toggle().hasAttribute("data-hearing")).toBe(false);
  await level(loud);
  expect(toggle().hasAttribute("data-hearing")).toBe(true);
  for (let chunk = 1; chunk < 10; chunk++) {
    await level(quiet);
    expect(toggle().hasAttribute("data-hearing"), `${chunk} quiet`).toBe(true);
  }
  await level(quiet);
  expect(toggle().hasAttribute("data-hearing")).toBe(false);

  await level(loud);
  for (let chunk = 0; chunk < 9; chunk++) await level(quiet);
  await level(loud);
  for (let chunk = 0; chunk < 9; chunk++) await level(quiet);
  expect(toggle().hasAttribute("data-hearing")).toBe(true);
});

test("speaking and hearing are both set at once, and an end or off clears the meter", async () => {
  const script = scripted();
  await mount();
  await on(script);
  await run(() => script.hears!.level(loud, 0.125));
  await run(() => script.hears!.speaking(true));
  expect(toggle().hasAttribute("data-hearing")).toBe(true);
  expect(toggle().hasAttribute("data-speaking")).toBe(true);
  const hears = script.hears!;
  await run(() => hears.ended({ reason: "closed", say: "Voice lost its connection to Taji." }));
  expect(toggle().hasAttribute("data-hearing")).toBe(false);
  expect(toggle().style.getPropertyValue("--in")).toBe("");
  expect(toggle().style.getPropertyValue("--out")).toBe("");
  await run(() => hears.level(0.125, 0.125));
  expect(toggle().style.getPropertyValue("--in")).toBe("");
});

test("off closes the session, and the closed session's end and levels raise nothing", async () => {
  const script = scripted();
  await mount();
  await on(script);
  const hears = script.hears!;
  await click("agent.voice");
  expect(script.calls.at(-1)).toEqual(["close"]);
  await run(() => hears.ended({ reason: "closed", say: "Voice lost its connection to Taji." }));
  await run(() => hears.level(0.125, 0.125));
  expect($("agent.voice.said")).toBeNull();
  expect(document.querySelector('[role="alert"]')).toBeNull();
  expect(toggle().getAttribute("aria-pressed")).toBe("false");
  expect(toggle().style.getPropertyValue("--in")).toBe("");
});

test("toggleVoice turns the mounted layer's voice on and off, and does nothing unmounted or with no toggle shown", async () => {
  toggleVoice();
  const script = scripted();
  await mount({ rows: [] });
  await run(() => toggleVoice());
  expect(script.calls).toEqual([]);
  await unmount();

  await mount();
  await run(() => toggleVoice());
  expect(script.calls).toEqual([["open", "d1", "openai"]]);
  await run(() => script.hears!.ready(READY));
  await run(() => toggleVoice());
  expect(script.calls).toEqual([["open", "d1", "openai"], ["close"]]);
  expect(toggle().getAttribute("aria-pressed")).toBe("false");
  await unmount();

  await run(() => toggleVoice());
  expect(script.calls).toEqual([["open", "d1", "openai"], ["close"]]);
});

test("with no kept voice the toggle opens the picker and starts nothing; Close starts nothing, Use keeps the voice and opens a session", async () => {
  const script = scripted();
  await mount({ rows: [{ ...OPENAI, voices: VOICES }] });
  await click("agent.voice");
  expect($("voice.picker")).not.toBeNull();
  expect($("voice.picker.sub")!.textContent).toContain("OpenAI");
  expect(script.calls).toEqual([]);
  expect(toggle().dataset.at).toBeUndefined();

  await click("voice.picker.close");
  expect($("voice.picker")).toBeNull();
  expect(script.calls).toEqual([]);

  await click("agent.voice");
  await click("voice.picker.use");
  expect($("voice.picker")).toBeNull();
  expect(setting<string | null>("voice.openai.voice", null)).toBe("marin");
  expect(script.calls).toEqual([["open", "d1", "openai"]]);
  expect(toggle().dataset.at).toBe("opening");
});

test("with a kept voice the toggle opens a session at once, given the linked provider's id", async () => {
  hold("voice.openai.voice", "cedar");
  const script = scripted();
  const gemini = { id: "gemini", name: "Gemini", fields: ["key"], state: "unlinked", error: null, voices: VOICES };
  await mount({ rows: [gemini, { ...OPENAI, voices: VOICES }] });
  await click("agent.voice");
  expect($("voice.picker")).toBeNull();
  expect(script.calls).toEqual([["open", "d1", "openai"]]);
});

test("the session opens on Provider's pick over the first linked; an unlinked pick falls back to the first linked", async () => {
  hold("voice.openai.voice", "cedar");
  hold("voice.gemini.voice", "cedar");
  const script = scripted();
  const gemini = { ...OPENAI, id: "gemini", name: "Gemini", voices: VOICES };
  hold("voice.provider", "gemini");
  await mount({ rows: [{ ...OPENAI, voices: VOICES }, gemini] });
  await click("agent.voice");
  expect(script.calls).toEqual([["open", "d1", "gemini"]]);
  await click("agent.voice");
  await run(() => hold("voice.provider", "claude"));
  await click("agent.voice");
  expect(script.calls.filter(([call]) => call === "open")).toEqual([["open", "d1", "gemini"], ["open", "d1", "openai"]]);
});

test("with Provider Off the toggle opens nothing and says voice is off, its act Open Settings", async () => {
  hold("voice.openai.voice", "cedar");
  hold("voice.provider", "off");
  const script = scripted();
  await mount({ rows: [{ ...OPENAI, voices: VOICES }] });
  await click("agent.voice");
  expect(script.calls).toEqual([]);
  expect($("voice.picker")).toBeNull();
  expect(toggle().getAttribute("aria-pressed")).toBe("false");
  expect($("agent.voice.said")!.textContent).toContain("Voice is off: its provider is set to Off in Settings.");
  expect($("agent.voice.act")!.textContent).toBe("Open Settings");
  await run(() => toggleVoice());
  expect(script.calls).toEqual([]);
});

test("during a call ⌥M from the composer's field toggles the mic mute and ⌥⇧M the voice mute; with no call it dispatches nothing", async () => {
  const script = scripted();
  await mount();
  const field = document.body.appendChild(document.createElement("textarea"));
  const press = (shiftKey: boolean) => {
    const event = new window.KeyboardEvent("keydown", { key: "µ", code: "KeyM", altKey: true, shiftKey, bubbles: true, cancelable: true });
    field.dispatchEvent(event);
    return event.defaultPrevented;
  };
  expect(await act(async () => press(false))).toBe(false);
  await on(script);
  const state = () => [$("agent.voice.mic")!.getAttribute("aria-pressed"), $("agent.voice.sound")!.getAttribute("aria-pressed")];
  expect(state()).toEqual(["false", "false"]);
  expect(await act(async () => press(false))).toBe(true);
  expect(state()).toEqual(["true", "false"]);
  expect(script.calls.slice(1)).toEqual([["mute", true]]);
  await act(async () => press(true));
  expect(state()).toEqual(["true", "true"]);
  await act(async () => press(false));
  expect(state()).toEqual(["false", "true"]);
  await click("agent.voice");
  expect(await act(async () => press(false))).toBe(false);
  field.remove();
});

test("a voice end's act reads Choose a voice and opens the picker; Use keeps the voice and starts a call", async () => {
  hold("voice.openai.voice", "cedar");
  const script = scripted();
  await mount({ rows: [{ ...OPENAI, voices: VOICES }] });
  await on(script);
  await run(() => script.hears!.ended({ reason: "voice", say: "OpenAI has no such voice." }));
  expect($("agent.voice.act")!.textContent).toBe("Choose a voice");
  await click("agent.voice.act");
  expect($("voice.picker")).not.toBeNull();
  await click("voice.picker.use");
  expect(script.calls.filter(([call]) => call === "open")).toEqual([["open", "d1", "openai"], ["open", "d1", "openai"]]);
  expect(toggle().dataset.at).toBe("opening");
});

test("the chimes: ready on the first ready, end when a ready call ends, error on a failed end, none for a cancelled start", async () => {
  const script = scripted();
  await mount();
  await click("agent.voice");
  await click("agent.voice");
  expect(chimed).toEqual([]);
  await on(script);
  await run(() => script.hears!.ready(READY));
  expect(chimed).toEqual(["ready"]);
  await run(() => script.hears!.ended({ reason: "hung_up", say: "Call ended." }));
  expect(chimed).toEqual(["ready", "end"]);
  await click("agent.voice");
  await run(() => script.hears!.ended({ reason: "provider", say: "OpenAI ended the conversation." }));
  expect(chimed).toEqual(["ready", "end", "error"]);
  await click("agent.voice.dismiss");
  await on(script);
  await click("agent.voice");
  expect(chimed).toEqual(["ready", "end", "error", "ready", "end"]);
});

test("the ring sounds every 2 s from the first second while connecting, and stops once ready", async () => {
  jest.useFakeTimers();
  try {
    const script = scripted();
    await mount();
    await click("agent.voice");
    await later(999);
    expect(chimed).toEqual([]);
    await later(1);
    await later(2_000);
    expect(chimed).toEqual(["ring", "ring"]);
    await run(() => script.hears!.ready(READY));
    expect(chimed).toEqual(["ring", "ring", "ready"]);
    await later(10_000);
    expect(chimed).toEqual(["ring", "ring", "ready"]);
  } finally {
    jest.useRealTimers();
  }
});

test("each end draws its sentence and its act, and Dismiss clears it", async () => {
  const ends: [Ended, string, string][] = [
    [{ reason: "not_linked", say: "Link a voice provider in Settings." }, "Open Settings", "view settings"],
    [{ reason: "vault_locked", say: "The vault is locked: unlock it in Taji's window." }, "Unlock", "unlock"],
    [{ reason: "no_agent", say: "Taji could not open the conversation." }, "Turn voice on", "open"],
    [{ reason: "replaced", say: "Voice moved to another Taji window." }, "Turn voice on", "open"],
    [{ reason: "provider", say: "OpenAI ended the conversation." }, "Turn voice on", "open"],
    [{ reason: "microphone", say: "Taji can't use the microphone. Allow it for Taji in your system or browser settings, then turn voice on." }, "Turn voice on", "open"],
    [{ reason: "closed", say: "Voice lost its connection to Taji." }, "Turn voice on", "open"],
  ];
  for (const [ended, word, does] of ends) {
    const script = scripted();
    await mount();
    await on(script);
    await run(() => script.hears!.ended(ended));
    expect(document.querySelector('[role="alert"]')!.textContent).toBe(ended.say);
    expect(toggle().getAttribute("aria-pressed")).toBe("false");
    expect($("agent.voice.act")!.textContent).toBe(word);
    await click("agent.voice.act");
    if (does === "open") {
      expect(script.calls.filter(([call]) => call === "open").length).toBe(2);
      expect($("agent.voice.said")).toBeNull();
      expect(toggle().dataset.at).toBe("opening");
    } else {
      expect(acted).toEqual([does]);
      await click("agent.voice.dismiss");
      expect($("agent.voice.said")).toBeNull();
    }
    acted.length = 0;
    await unmount();
  }
});

test("a desk change before ready re-binds once ready lands", async () => {
  const script = scripted();
  const { draw } = await mount();
  await click("agent.voice");
  await draw({ desk: "d2" });
  expect(script.calls).toEqual([["open", "d1", "openai"]]);
  await run(() => script.hears!.ready(READY));
  expect(script.calls.slice(1)).toEqual([["rebind", "d2"]]);
});

test("a desk changed back before the re-bind's ready re-binds to it again", async () => {
  const script = scripted();
  const { draw } = await mount();
  await on(script);
  await draw({ desk: "d2" });
  await draw({ desk: "d1" });
  expect(script.calls.slice(1)).toEqual([["rebind", "d2"], ["rebind", "d1"]]);
});

test("the voice's own open_desk, ready then the desk moving to it, re-binds at most once", async () => {
  const script = scripted();
  const { draw } = await mount();
  await on(script);
  await run(() => script.hears!.ready({ ...READY, desk: "d3" }));
  await draw({ desk: "d3" });
  await draw({ desk: "d3" });
  expect(script.calls.slice(1).length).toBeLessThanOrEqual(1);
  expect(script.calls.slice(1).every(([call, desk]) => call === "rebind" && desk === "d3")).toBe(true);
});


test("while voice is on, a run's start leaves the focus where it is, so the chart keeps its keys; off, the composer takes it", async () => {
  const { useState } = await import("react");
  const { AssistantRuntimeProvider, useExternalStoreRuntime } = await import("@assistant-ui/react");
  const { Composer } = await import("../components/assistant-ui/elements/thread.aui");
  let running!: (on: boolean) => void;
  const Runtime = ({ children }: { children: React.ReactNode }) => {
    const [isRunning, set] = useState(false);
    running = set;
    const runtime = useExternalStoreRuntime({ messages: [] as import("@assistant-ui/react").ThreadMessage[], isRunning, onNew: async () => {} });
    return <AssistantRuntimeProvider runtime={runtime}>{children}</AssistantRuntimeProvider>;
  };
  for (const voicing of [false, true]) {
    const script = scripted();
    const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
    client.setQueryData(["read", "voice"], [OPENAI]);
    const host = document.body.appendChild(document.createElement("div"));
    const root = createRoot(host);
    await act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <VoiceLayer desk="d1">
            <VoiceToggle />
            <Runtime>
              <Composer autoFocus />
            </Runtime>
          </VoiceLayer>
        </QueryClientProvider>,
      ),
    );
    if (voicing) await on(script);
    await run(() => (document.activeElement as HTMLElement | null)?.blur());
    await run(() => running(true));
    // The run start's focus is the thread.runStart event: off, wait for it; on, one turn past it.
    await until(() => voicing || document.activeElement?.tagName === "TEXTAREA");
    expect(document.activeElement?.tagName, voicing ? "voice on" : "voice off").toBe(voicing ? "BODY" : "TEXTAREA");
    await act(async () => root.unmount());
    host.remove();
  }
});

test("a hung_up or idle end shows no notice, since the user heard the goodbye; a closed end still does", async () => {
  for (const [reason, shown] of [["hung_up", false], ["idle", false], ["closed", true]] as const) {
    const script = scripted();
    await mount();
    await on(script);
    await run(() => script.hears!.ended({ reason, say: "x" }));
    expect(toggle().getAttribute("aria-pressed"), reason).toBe("false");
    expect($("agent.voice.said") !== null, reason).toBe(shown);
    await unmount();
  }
});

const bar = () => $("agent.voice.bar");
const area = () => $("agent.voice.reply")!;
const named = (label: string) => document.querySelector<HTMLElement>(`[aria-label="${label}"]`);
/** `ms` on the bar's clock and the fake timers both. */
const later = (ms: number) =>
  run(() => {
    clock += ms;
    jest.advanceTimersByTime(ms);
  });
const lit = () => [...area().querySelectorAll("[data-lit]")].map((word) => word.textContent).join(" ");
type On = import("./voiceState").On;

test("the status line reads Connecting…, Still connecting… from 5 s, the microphone's ask, and Reconnecting… 5 s after a drop or 150 ms after one that cut a reply", () => {
  const opening = { at: "opening", since: 0, asking: false } as const;
  expect(statusOf(opening, 4_999)).toBe("Connecting…");
  expect(statusOf(opening, 5_000)).toBe("Still connecting…");
  expect(statusOf({ ...opening, asking: true }, 0)).toBe("Allow microphone access to start voice");
  const on = { at: "on", status: { state: "listening" } } as On;
  expect(statusOf(on, 9_000)).toBeNull();
  const drop = (cut: boolean) => ({ ...on, status: { state: "reconnecting", since: 1_000, cut } }) as On;
  expect(statusOf(drop(false), 5_999)).toBeNull();
  expect(statusOf(drop(false), 6_000)).toBe("Reconnecting…");
  expect(statusOf(drop(true), 1_149)).toBeNull();
  expect(statusOf(drop(true), 1_150)).toBe("Reconnecting…");
  expect(statusOf({ at: "off", said: null }, 0)).toBeNull();
});

test("a line's lit words are its played share of its received audio, every word with the voice muted, and a cut line stays where it stopped", () => {
  const line = { id: "v1", text: "", received: 4_000, played: 1_800, cut: false };
  expect(litOf(line, 20, false)).toBe(9);
  expect(litOf({ ...line, received: 0, played: 0 }, 20, false)).toBe(0);
  expect(litOf({ ...line, played: 4_000 }, 20, false)).toBe(20);
  expect(litOf(line, 20, true)).toBe(20);
  expect(litOf({ ...line, cut: true }, 20, true)).toBe(9);
});

test("the bar shows while opening and on, and not off: spinner and status, then the chip and the timer from ready", async () => {
  jest.useFakeTimers();
  try {
    const script = scripted();
    await mount();
    expect(bar()).toBeNull();
    await click("agent.voice");
    expect(bar()!.textContent).toContain("Connecting…");
    expect(bar()!.querySelector(".spin")).not.toBeNull();
    await later(5_000);
    expect(bar()!.textContent).toContain("Still connecting…");
    await run(() => script.hears!.ready(READY));
    expect(bar()!.querySelector(".spin")).toBeNull();
    expect($("agent.voice.chip")!.textContent).toBe("Taji");
    await later(7_000);
    expect($("agent.voice.timer")!.textContent).toBe("0:07");
    expect($("agent.voice.timer")!.getAttribute("aria-label")).toBe("Voice, 0:07");
    await later(60_000);
    expect($("agent.voice.timer")!.textContent).toBe("1:07");
    expect(area().getAttribute("aria-live")).toBe("polite");
    await run(() => script.hears!.status("reconnecting", true));
    expect(bar()!.textContent).not.toContain("Reconnecting…");
    await later(150);
    expect(bar()!.textContent).toContain("Reconnecting…");
    expect($("agent.voice.timer")).toBeNull();
    await run(() => script.hears!.status("listening", false));
    expect(bar()!.textContent).not.toContain("Reconnecting…");
    await click("agent.voice");
    expect(bar()).toBeNull();
  } finally {
    jest.useRealTimers();
  }
});

test("each act is a labelled kit part with its tip: the mutes press and dispatch, Minimize folds the reply area, End turns the call off", async () => {
  const script = scripted();
  await mount();
  await on(script);
  const mic = named("Mute mic")!;
  const sound = named("Mute voice")!;
  expect(mic.dataset.tip).toBe("Mute mic");
  expect(mic.getAttribute("aria-keyshortcuts")).toBe("Alt+M");
  expect(sound.getAttribute("aria-keyshortcuts")).toBe("Alt+Shift+M");
  expect(mic.getAttribute("aria-pressed")).toBe("false");
  await run(() => mic.click());
  expect(mic.getAttribute("aria-pressed")).toBe("true");
  await run(() => sound.click());
  expect(sound.getAttribute("aria-pressed")).toBe("true");
  expect(document.querySelector<HTMLElement>('[data-eid="agent.voice.speed"]')!.textContent).toContain("1x");
  expect(named("Minimize")!.dataset.tip).toBe("Minimize");
  await run(() => named("Minimize")!.click());
  expect($("agent.voice.reply")).toBeNull();
  await run(() => named("Expand")!.click());
  expect($("agent.voice.reply")).not.toBeNull();
  const end = $("agent.voice.end")!;
  expect(end.getAttribute("aria-label")).toBe("End");
  expect(end.className).toContain("act--danger");
  await run(() => end.click());
  expect(script.calls.at(-1)).toEqual(["close"]);
  expect(bar()).toBeNull();
});

test("Mute mic mutes the session's microphone, and pressing it again unmutes", async () => {
  const script = scripted();
  await mount();
  await on(script);
  await run(() => named("Mute mic")!.click());
  await run(() => named("Mute mic")!.click());
  expect(script.calls.slice(1)).toEqual([["mute", true], ["mute", false]]);
});

test("the reply area shows your line, then the voice's lines lit as played with the first sentence the lead, then Working, then Listening", async () => {
  jest.useFakeTimers();
  try {
    const script = scripted();
    await mount();
    await on(script);
    expect(area().textContent).toBe("Listening. Ask anything.");
    await run(() => script.hears!.caption("you", "u1", "What's the trend on", false));
    expect($("agent.voice.chip")!.textContent).toBe("You");
    expect(area().textContent).toBe("What's the trend on");
    await run(() => script.hears!.caption("you", "u1", "What's the trend on SPY?", true));
    await run(() => script.hears!.caption("voice", "v1", "SPY is up. Volume is light today.", true));
    await later(699);
    expect(area().textContent).toBe("What's the trend on SPY?");
    expect(area().querySelector("[data-fading]")).toBeNull();
    await later(1);
    expect(area().querySelector("[data-fading]")).not.toBeNull();
    await later(700);
    expect($("agent.voice.chip")!.textContent).toBe("Taji");
    expect(area().querySelector(".vb-lead")!.textContent).toBe("SPY is up.");
    expect(area().querySelector(".vb-body")!.textContent).toBe("Volume is light today.");
    expect(lit()).toBe("");
    await run(() => script.hears!.audio("v1", 4_000));
    await run(() => script.hears!.played("v1", 2_000));
    expect(lit()).toBe("SPY is up. Volume");
    await run(() => named("Mute voice")!.click());
    expect(lit()).toBe("SPY is up. Volume is light today.");
    await run(() => named("Mute voice")!.click());
    await run(() => script.hears!.cut());
    await run(() => named("Mute voice")!.click());
    expect(lit()).toBe("SPY is up. Volume");
  } finally {
    jest.useRealTimers();
  }
  await unmount();
  const working = scripted();
  await mount({ hand: "working" });
  await on(working);
  expect(area().textContent).toBe("Working");
});

test("the reply area follows the live word until a wheel or a touch, and again once scrolled within 16px of the bottom", async () => {
  const script = scripted();
  await mount();
  await on(script);
  await run(() => script.hears!.caption("voice", "v1", "One. Two three four.", true));
  const box = area();
  Object.defineProperties(box, { scrollHeight: { value: 400, configurable: true }, clientHeight: { value: 168, configurable: true } });
  expect(box.hasAttribute("data-following")).toBe(true);
  for (const pause of [new WheelEvent("wheel", { bubbles: true }), new Event("touchstart", { bubbles: true })]) {
    await run(() => box.dispatchEvent(pause));
    expect(box.hasAttribute("data-following")).toBe(false);
    box.scrollTop = 100;
    await run(() => box.dispatchEvent(new Event("scroll")));
    expect(box.hasAttribute("data-following")).toBe(false);
    box.scrollTop = 216;
    await run(() => box.dispatchEvent(new Event("scroll")));
    expect(box.hasAttribute("data-following")).toBe(true);
  }
});

test("the speed pill opens Voice speed: three stops, a pick read out and kept as voice.speed", async () => {
  const script = scripted();
  await mount();
  await on(script);
  await run(() => document.querySelector<HTMLElement>('[data-eid="agent.voice.speed"]')!.click());
  const range = document.querySelector<HTMLInputElement>('[data-eid="agent.voice.speed.range"]')!;
  expect(document.querySelector('[data-eid="agent.voice.speed.pop"]')!.textContent).toContain("Voice speed");
  expect([range.min, range.max, range.step, range.value]).toEqual(["0", "2", "1", "1"]);
  expect(range.getAttribute("aria-valuetext")).toBe("1x");
  await run(() => {
    const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
    set.call(range, "2");
    range.dispatchEvent(new Event("input", { bubbles: true }));
  });
  expect(range.getAttribute("aria-valuetext")).toBe("1.25x");
  expect($("agent.voice.speed.readout")!.textContent).toBe("1.25x");
  expect(document.querySelector<HTMLElement>('[data-eid="agent.voice.speed"]')!.textContent).toContain("1.25x");
  expect(setting("voice.speed", 1)).toBe(1.25);
});

test("with a call on and no composer drawn, the dock stands in: Back to the conversation, Mute mic, End", async () => {
  const script = scripted();
  await mount({ bar: false });
  await click("agent.voice");
  expect($("agent.voice.dock")).toBeNull();
  await run(() => script.hears!.ready(READY));
  const dock = $("agent.voice.dock")!;
  expect(dock).not.toBeNull();
  await run(() => named("Back to the conversation")!.click());
  expect(acted).toEqual(["agent float"]);
  const mic = dock.querySelector<HTMLElement>('[aria-label="Mute mic"]')!;
  await run(() => mic.click());
  expect(mic.getAttribute("aria-pressed")).toBe("true");
  await run(() => dock.querySelector<HTMLElement>('[data-eid="agent.voice.dock.end"]')!.click());
  expect(script.calls.at(-1)).toEqual(["close"]);
  expect($("agent.voice.dock")).toBeNull();
  await unmount();

  const other = scripted();
  await mount();
  await on(other);
  expect($("agent.voice.dock")).toBeNull();
  await unmount();

  // A hidden conversation's composer stays mounted: its bar does not count.
  const hidden = scripted();
  await mount({ drawn: false });
  await on(hidden);
  expect($("agent.voice.dock")).not.toBeNull();
});

test("the dock drags after 4px, a drag's release presses nothing, and a double-click puts it back", async () => {
  const script = scripted();
  await mount({ bar: false });
  await on(script);
  const dock = $("agent.voice.dock")!;
  const orb = named("Back to the conversation")!;
  const pointer = (type: string, x: number, y: number, at: EventTarget = window) =>
    run(() => at.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, clientX: x, clientY: y })));
  await pointer("pointerdown", 100, 100, orb);
  await pointer("pointermove", 103, 100);
  expect(dock.style.translate).toBe("");
  await pointer("pointermove", 110, 120);
  expect(dock.style.translate).toBe("10px 20px");
  await pointer("pointerup", 110, 120, orb);
  await run(() => orb.click());
  expect(acted).toEqual([]);
  await run(() => dock.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })));
  expect(dock.style.translate).toBe("");
  await run(() => orb.click());
  expect(acted).toEqual(["agent float"]);
});

const wrote: string[] = [];
Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: async (text: string) => void wrote.push(text) } });

/** A ready call on which `lines` are said, 3 s apart from 4 s in, then a hang-up 20 s after ready. */
async function call(script: ReturnType<typeof scripted>, lines: [role: "you" | "voice", text: string, cut?: boolean][], end = true) {
  clock = 1_000;
  await on(script);
  let n = 0;
  for (const [role, text, cut] of lines) {
    clock += n++ === 0 ? 4_000 : 3_000;
    await run(() => script.hears!.caption(role, `${role}${n}`, text, true));
    if (cut) {
      await run(() => script.hears!.audio(`${role}${n}`, 3_000));
      await run(() => script.hears!.played(`${role}${n}`, 1_000));
      await run(() => script.hears!.cut());
    }
  }
  clock = 21_000;
  if (end) await run(() => script.hears!.ended({ reason: "hung_up", say: "Call ended." }));
}
const rows = () => [...document.querySelectorAll('[data-eid="agent.voice.transcript.lines"] li')].map((one) => one.textContent);

test("the transcript card shows after a call in which something was said, titled with the time and duration over your first line, and not after a silent one", async () => {
  const script = scripted();
  await mount();
  await call(script, []);
  expect($("agent.voice.transcript")).toBeNull();
  clock = 1_000;
  await click("agent.voice");
  await run(() => script.hears!.ready(READY));
  await run(() => script.hears!.caption("you", "u1", "How is SPY?", true));
  expect($("agent.voice.transcript")).toBeNull();
  clock = 21_000;
  await run(() => script.hears!.ended({ reason: "hung_up", say: "Call ended." }));
  const card = $("agent.voice.transcript")!;
  expect(card.querySelector(".vtc-title")!.textContent).toBe("Voice transcript");
  expect(card.querySelector(".vtc-meta")!.textContent).toMatch(/^\d\d:\d\d · 20s$/);
  expect(card.querySelector(".vtc-first")!.textContent).toBe("How is SPY?");
  expect([...card.querySelectorAll("button")].map((one) => one.textContent)).toEqual(["Open", "Dismiss"]);
});

test("the card keeps a call you turned off, and a failed end still shows its notice beside it", async () => {
  const script = scripted();
  await mount();
  await on(script);
  await run(() => script.hears!.caption("you", "u1", "Hello", true));
  await click("agent.voice");
  expect($("agent.voice.transcript")).not.toBeNull();
  await click("agent.voice");
  await run(() => script.hears!.ready(READY));
  await run(() => script.hears!.caption("you", "u2", "Again", true));
  await run(() => script.hears!.ended({ reason: "provider", say: "OpenAI ended the conversation." }));
  expect($("agent.voice.said")).not.toBeNull();
  expect($("agent.voice.transcript")!.querySelector(".vtc-first")!.textContent).toBe("Again");
});

test("the first line is cut to 110 characters, and a shorter one is whole", async () => {
  const script = scripted();
  await mount();
  const long = "word ".repeat(40).trim();
  await call(script, [["you", long]]);
  const first = $("agent.voice.transcript")!.querySelector(".vtc-first")!.textContent!;
  expect(first).toBe(`${long.slice(0, 109)}…`);
  expect(first).toHaveLength(110);
  await click("agent.voice.transcript.dismiss");
  await call(script, [["you", "x".repeat(110)]]);
  expect($("agent.voice.transcript")!.querySelector(".vtc-first")!.textContent).toBe("x".repeat(110));
});

test("Open lists each line with its time since ready, You and Voice, and a cut reply ends in a hyphen", async () => {
  const script = scripted();
  await mount();
  await call(script, [
    ["you", "How is SPY?"],
    ["voice", "SPY is up", true],
    ["you", "Thanks."],
  ]);
  expect($("agent.voice.transcript.dialog")).toBeNull();
  await click("agent.voice.transcript.open");
  expect(rows()).toEqual(["[0:04] You: How is SPY?", "[0:07] Voice: SPY is up-", "[0:10] You: Thanks."]);
  expect($("agent.voice.transcript.dialog")!.getAttribute("aria-labelledby")).not.toBeNull();
});

test("Copy transcript writes the lines and reads Copied", async () => {
  const script = scripted();
  wrote.length = 0;
  await mount();
  await call(script, [
    ["you", "How is SPY?"],
    ["voice", "Up 0.8%."],
  ]);
  await click("agent.voice.transcript.open");
  expect($("agent.voice.transcript.copy")!.textContent).toBe("Copy transcript");
  await click("agent.voice.transcript.copy");
  expect(wrote).toEqual(["[0:04] You: How is SPY?\n[0:07] Voice: Up 0.8%."]);
  expect($("agent.voice.transcript.copy")!.textContent).toBe("Copied");
});

test("Dismiss removes the card, and so does the next call", async () => {
  const script = scripted();
  await mount();
  await call(script, [["you", "One"]]);
  await click("agent.voice.transcript.dismiss");
  expect($("agent.voice.transcript")).toBeNull();
  await call(script, [["you", "Two"]]);
  expect($("agent.voice.transcript")).not.toBeNull();
  await click("agent.voice");
  expect($("agent.voice.transcript")).toBeNull();
});
