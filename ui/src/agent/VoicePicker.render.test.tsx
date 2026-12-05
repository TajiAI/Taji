// The voice picker over scripted clips: what it shows, what each key and act does, and what it plays when.
import { press, registerDom } from "@taji/kit/test/dom";
import { afterEach, expect, jest, mock, spyOn, test } from "bun:test";

registerDom("http://localhost/app/");
globalThis.fetch = window.fetch = (() => new Promise<Response>(() => {})) as unknown as typeof fetch;

const CLIPS: Record<string, string[]> = { marin: ["marin_1", "marin_2", "marin_3"], cedar: ["cedar_1", "cedar_2", "cedar_3"] };
mock.module("./voiceSamples", () => ({ samples: (provider: string, id: string) => (provider === "openai" ? (CLIPS[id] ?? []) : []) }));
/** Every play and pause, in order: `play <clip> <volume>`. */
const heard: string[] = [];
class Clip {
  src = "";
  volume = 1;
  play() {
    heard.push(`play ${this.src} ${this.volume}`);
    return Promise.resolve();
  }
  pause() {
    heard.push("pause");
  }
}
Object.assign(globalThis, { Audio: Clip });
Object.assign(window, { Audio: Clip });
spyOn(Math, "random").mockReturnValue(0.5);

const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { hold } = await import("@taji/plugin/state/settings");
const { default: VoicePicker } = await import("./VoicePicker");

const OPENAI = { id: "openai", name: "OpenAI" };
const VOICES = [
  { id: "marin", name: "Marin", tone: "Recommended by OpenAI" },
  { id: "cedar", name: "Cedar", tone: null },
  { id: "sage", name: "Sage", tone: null },
];
const after = (ms: number) => act(() => new Promise((done) => setTimeout(done, ms)));
/** `ms` on fake timers: the 250 ms first-clip wait, held exactly however slow the run. */
const later = (ms: number) => act(async () => void jest.advanceTimersByTime(ms));

let unmount = async () => {};
afterEach(async () => {
  await unmount();
  jest.useRealTimers();
  heard.length = 0;
  hold("voice.volume", null);
});

async function open({ kept = null as string | null, first = false } = {}) {
  const said: string[] = [];
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () => root.render(<VoicePicker provider={OPENAI} voices={VOICES} kept={kept} first={first} onUse={(id) => said.push(`use ${id}`)} onClose={() => said.push("close")} />));
  unmount = async () => {
    await act(async () => root.unmount());
    host.remove();
    unmount = async () => {};
  };
  const find = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);
  return { said, find, picker: find("voice.picker")! };
}

test("on first start: the title, the subtitle naming the provider and that the voice is AI-generated, the first voice with its tone, the previous chevron disabled, Use focused", async () => {
  const { find, picker } = await open({ first: true });
  expect(picker.textContent).toContain("Choose Taji's voice");
  expect(find("voice.picker.sub")!.textContent).toBe("AI-generated, from OpenAI · You can change this in Connections later.");
  expect(find("voice.picker.name")!.textContent).toBe("Marin");
  expect(find("voice.picker.tone")!.textContent).toBe("Recommended by OpenAI");
  expect(find("voice.picker.dots")!.textContent).toBe("Marin, voice 1 of 3");
  expect(find("voice.picker.dots")!.querySelectorAll("[data-on]").length).toBe(1);
  expect(find("voice.picker.prev")!.hasAttribute("disabled")).toBe(true);
  expect(find("voice.picker.next")!.hasAttribute("disabled")).toBe(false);
  expect(find("voice.picker.use")!.textContent).toBe("Use Marin");
  // Base UI moves focus in after a frame.
  await after(50);
  expect(document.activeElement?.getAttribute("data-eid")).toBe("voice.picker.use");
});

test("from Connections it opens on the kept voice, with no subtitle and no tone line where the voice has none", async () => {
  const { find } = await open({ kept: "cedar" });
  expect(find("voice.picker.sub")).toBeNull();
  expect(find("voice.picker.name")!.textContent).toBe("Cedar");
  expect(find("voice.picker.tone")).toBeNull();
  expect(find("voice.picker.dots")!.textContent).toBe("Cedar, voice 2 of 3");
  expect(find("voice.picker.prev")!.hasAttribute("disabled")).toBe(false);
});

test("← and → move between voices and stop at the ends; Enter uses the voice shown", async () => {
  const { find, picker, said } = await open();
  await press(picker, "ArrowLeft");
  expect(find("voice.picker.name")!.textContent).toBe("Marin");
  await press(picker, "ArrowRight");
  await press(picker, "ArrowRight");
  await press(picker, "ArrowRight");
  expect(find("voice.picker.name")!.textContent).toBe("Sage");
  expect(find("voice.picker.next")!.hasAttribute("disabled")).toBe(true);
  await press(find("voice.picker.prev")!);
  expect(find("voice.picker.use")!.textContent).toBe("Use Cedar");
  await press(picker, "Enter");
  expect(said).toEqual(["use cedar"]);
});

test("Esc closes and uses nothing; a click outside leaves it open", async () => {
  const { picker, said } = await open();
  for (const type of ["pointerdown", "mousedown", "pointerup", "mouseup", "click"]) await act(async () => void document.body.dispatchEvent(new MouseEvent(type, { bubbles: true })));
  expect(said).toEqual([]);
  await press(picker, "Escape");
  expect(said).toEqual(["close"]);
});

test("the first clip plays 250 ms after opening at the kept volume, from a random start; each move stops the last and plays the new voice's next clip; Use stops it", async () => {
  hold("voice.volume", 40);
  jest.useFakeTimers();
  const { find, picker, said } = await open({ kept: "cedar" });
  await later(249);
  expect(heard).toEqual([]);
  await later(1);
  // Math.random is 0.5: of three clips, the second.
  expect(heard).toEqual(["play cedar_2 0.4"]);
  await press(picker, "ArrowLeft");
  expect(heard.slice(1)).toEqual(["pause", "play marin_2 0.4"]);
  await press(picker, "ArrowRight");
  expect(heard.slice(3)).toEqual(["pause", "play cedar_3 0.4"]);
  // Sage has no clips: the last stops and nothing plays.
  await press(picker, "ArrowRight");
  expect(heard.slice(5)).toEqual(["pause"]);
  await press(picker, "ArrowLeft");
  expect(heard.slice(6)).toEqual(["pause", "play cedar_1 0.4"]);
  await press(find("voice.picker.use")!);
  expect(heard.at(-1)).toBe("pause");
  expect(said).toEqual(["use cedar"]);
});

test("Close stops the clip; closed before 250 ms, nothing plays", async () => {
  jest.useFakeTimers();
  const first = await open();
  await later(250);
  await press(first.find("voice.picker.close")!);
  expect(heard).toEqual(["play marin_2 1", "pause"]);
  expect(first.said).toEqual(["close"]);
  await unmount();
  heard.length = 0;
  const second = await open();
  await press(second.find("voice.picker.close")!);
  await later(300);
  expect(heard.filter((one) => one.startsWith("play"))).toEqual([]);
});
