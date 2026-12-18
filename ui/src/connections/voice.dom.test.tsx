// Settings' Voice mode: its rows in order, the Provider select and its confirms, and what each control keeps.
import { afterEach, expect, mock, test } from "bun:test";
import { press, registerDom, until } from "@taji/kit/test/dom";
import forms from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";

registerDom();
const kept: { key: string; value: unknown }[] = [];
const unlinked: string[] = [];
globalThis.fetch = ((url: string, init?: RequestInit) => {
  if (String(url).endsWith("/verb/ui/settings/set")) {
    kept.push(JSON.parse(String(init!.body)));
    return Promise.resolve(Response.json({}));
  }
  if (String(url).endsWith("/verb/voice/unlink")) {
    unlinked.push(JSON.parse(String(init!.body)).provider);
    return Promise.resolve(Response.json({}));
  }
  return new Promise<Response>(() => {});
}) as unknown as typeof fetch;
mock.module("../agent/voiceSamples", () => ({ samples: () => [] }));
// Chimes need an audio device.
mock.module("../agent/chimes", () => ({ chime: () => {} }));

type Device = { deviceId: string; kind: string; label: string };
const INPUTS: Device[] = [
  // Chrome's own entry for the system's pick: "System default" is it.
  { deviceId: "default", kind: "audioinput", label: "Default - MacBook Pro Microphone" },
  { deviceId: "mic-built-in", kind: "audioinput", label: "MacBook Pro Microphone" },
  { deviceId: "mic-usb-a", kind: "audioinput", label: "USB Microphone" },
  { deviceId: "mic-usb-b", kind: "audioinput", label: "USB Microphone" },
  { deviceId: "speakers", kind: "audiooutput", label: "MacBook Pro Speakers" },
];
const media = { devices: INPUTS, asked: 0, stopped: 0 };
Object.defineProperty(navigator, "mediaDevices", {
  configurable: true,
  value: {
    enumerateDevices: async () => media.devices,
    getUserMedia: async () => {
      media.asked++;
      media.devices = INPUTS;
      return { getTracks: () => [{ stop: () => void media.stopped++ }] };
    },
  },
});

const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { hold } = await import("@taji/plugin/state/settings");
const { default: Voice } = await import("./Voice");
const { seat } = await import("../agent/voiceState");
const { useVoice, VoiceLayer } = await import("../agent/VoiceLayer");
const { VoiceBar } = await import("../agent/VoiceBar");
const { closeLink, useLinkOpen } = await import("../link/Sheet");

const OPENAI = {
  id: "openai",
  name: "OpenAI",
  fields: ["key"],
  state: "linked",
  error: null,
  voices: [
    { id: "marin", name: "Marin", tone: "Recommended by OpenAI" },
    { id: "cedar", name: "Cedar", tone: "Recommended by OpenAI" },
  ],
};
const GEMINI = { ...OPENAI, id: "gemini", name: "Gemini", state: "unlinked", voices: [{ id: "Kore", name: "Kore", tone: "Firm" }] };
const KEYS = ["voice.openai.voice", "voice.microphone", "voice.volume", "voice.speed", "voice.provider"];

let unmount = async () => {};
afterEach(async () => {
  await unmount();
  for (const key of KEYS) hold(key, null);
  kept.length = 0;
  unlinked.length = 0;
  closeLink();
  Object.assign(media, { devices: INPUTS, asked: 0, stopped: 0 });
});

const find = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);

/** A button that turns the call on, standing for the composer's toggle; the layer is the composer's, so `Voice` sits beside it, as in Frame. */
function Call() {
  return <button data-eid="call" onClick={useVoice().toggle} />;
}

/** Stands for the link sheet: drawn while a form is open. */
function Sheet() {
  return useLinkOpen() ? <i data-eid="sheet.open" /> : null;
}

async function shown(rows: object[], settings: Record<string, unknown> = {}) {
  for (const [key, value] of Object.entries(settings)) hold(key, value);
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", "voice"], rows);
  client.setQueryData(["read", "link/forms"], forms);
  const host = document.body.appendChild(document.createElement("div"));
  host.className = "settings";
  const root = createRoot(host);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <VoiceLayer desk="d1">
          <Call />
          <VoiceBar />
        </VoiceLayer>
        <Voice />
        <Sheet />
      </QueryClientProvider>,
    ),
  );
  unmount = async () => {
    await act(async () => root.unmount());
    host.remove();
    unmount = async () => {};
  };
  return host;
}

const options = () => [...document.querySelectorAll<HTMLElement>('[role="option"]')];
const listed = async (eid: string) => {
  await press(find(eid)!);
  await until(() => options().length > 1);
  return options();
};

test("with no provider linked the section is the one Provider row saying so, its Link listing each provider", async () => {
  await shown([{ ...OPENAI, state: "unlinked" }, GEMINI]);
  const rows = [...document.querySelectorAll(".vc-row")].map((one) => one.getAttribute("data-eid"));
  expect(rows).toEqual(["voice.set.provider"]);
  expect(find("voice.set.provider")!.textContent).toContain("No voice provider is linked.");
  expect(find("voice.set.provider.link")!.textContent).toBe("Link");
  expect((await listed("voice.set.provider.link")).map((one) => one.textContent)).toEqual(["OpenAI", "Gemini"]);
});

test("with the vault locked the one Provider row asks to unlock it", async () => {
  await shown([{ ...OPENAI, state: "locked" }, GEMINI]);
  expect(find("voice.set.provider")!.textContent).toContain("Unlock your vault");
  expect(find("voice.set.provider.unlock")!.textContent).toBe("Unlock");
});

test("once a provider is linked: Voice, Provider, Speed, Microphone and Volume, each over its line; Voice reads the kept voice, Microphone the kept device, Volume its percentage", async () => {
  await shown([OPENAI, GEMINI], { "voice.openai.voice": "cedar", "voice.volume": 40, "voice.microphone": { id: "mic-usb-b", label: "USB Microphone 2" } });
  await until(() => find("voice.set.microphone.pick")!.textContent!.includes("USB"));
  const lines = [...document.querySelectorAll(".vc-row")].map((one) => [one.querySelector(".prov-name")!.textContent, one.querySelector(".prov-cap")!.textContent]);
  expect(lines).toEqual([
    ["Voice", "The voice Taji speaks in. AI-generated, powered by OpenAI."],
    ["Provider", "Hears you and answers while voice is on."],
    ["Speed", "How fast Taji speaks."],
    ["Microphone", "Input device for voice mode."],
    ["Volume", "How loud Taji's voice is."],
  ]);
  expect(find("voice.set.voice.name")!.textContent).toBe("Cedar");
  expect(find("voice.set.voice.change")!.textContent).toBe("Change");
  expect(find("voice.set.microphone.pick")!.textContent).toBe("USB Microphone 2");
  const range = find("voice.set.volume.range") as HTMLInputElement;
  expect([range.type, range.min, range.max, range.value]).toEqual(["range", "0", "100", "40"]);
  expect(find("voice.set.volume")!.textContent).toContain("40%");
});

test("with no voice kept the Voice row reads the provider's default, its first; with nothing else kept Speed is Normal, Microphone System default and Volume 100%", async () => {
  await shown([OPENAI]);
  expect(find("voice.set.voice.name")!.textContent).toBe("Marin");
  expect(find("voice.set.speed.pick")!.querySelector('[aria-checked="true"]')!.textContent).toBe("Normal");
  expect(find("voice.set.microphone.pick")!.textContent).toBe("System default");
  expect(find("voice.set.volume")!.textContent).toContain("100%");
});

test("a kept device is found by its id, else by its label, else the system default stands", async () => {
  await shown([OPENAI], { "voice.microphone": { id: "gone", label: "MacBook Pro Microphone" } });
  await until(() => find("voice.set.microphone.pick")!.textContent !== "System default");
  expect(find("voice.set.microphone.pick")!.textContent).toBe("MacBook Pro Microphone");
  await unmount();
  await shown([OPENAI], { "voice.microphone": { id: "gone", label: "Gone Microphone" } });
  await until(() => true);
  expect(find("voice.set.microphone.pick")!.textContent).toBe("System default");
});

test("the Microphone list is System default then each input, a repeated label numbered; a pick keeps it, System default clears it", async () => {
  await shown([OPENAI]);
  await press(find("voice.set.microphone.pick")!);
  await until(() => options().length > 1);
  expect(options().map((one) => one.textContent)).toEqual(["System default", "MacBook Pro Microphone", "USB Microphone 1", "USB Microphone 2"]);
  expect(media.asked).toBe(0);
  await press(options()[3]!);
  expect(kept.at(-1)).toEqual({ key: "voice.microphone", value: { id: "mic-usb-b", label: "USB Microphone 2" } });
  await press(find("voice.set.microphone.pick")!);
  await until(() => options().length > 1);
  await press(options()[0]!);
  expect(kept.at(-1)).toEqual({ key: "voice.microphone", value: null });
});

test("unlabelled on the first open, the list asks for the microphone once, stops its tracks and lists again", async () => {
  media.devices = [{ deviceId: "", kind: "audioinput", label: "" }];
  await shown([OPENAI]);
  await press(find("voice.set.microphone.pick")!);
  await until(() => document.querySelectorAll('[role="option"]').length === 4);
  expect([media.asked, media.stopped]).toEqual([1, 1]);
  expect([...document.querySelectorAll('[role="option"]')].map((one) => one.textContent)).toContain("USB Microphone 2");
});

test("the volume keeps each move", async () => {
  await shown([OPENAI]);
  const range = find("voice.set.volume.range") as HTMLInputElement;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(range, "25");
    range.dispatchEvent(new Event("input", { bubbles: true }));
  });
  expect(kept.at(-1)).toEqual({ key: "voice.volume", value: 25 });
  expect(find("voice.set.volume")!.textContent).toContain("25%");
});

test("Speed keeps Slower, Normal and Faster as 0.75, 1 and 1.25", async () => {
  await shown([OPENAI]);
  const pick = (word: string) => press([...find("voice.set.speed.pick")!.querySelectorAll<HTMLElement>("button")].find((one) => one.textContent === word)!);
  await pick("Faster");
  expect(kept.at(-1)).toEqual({ key: "voice.speed", value: 1.25 });
  await pick("Slower");
  expect(kept.at(-1)).toEqual({ key: "voice.speed", value: 0.75 });
  await pick("Normal");
  expect(kept.at(-1)).toEqual({ key: "voice.speed", value: 1 });
  expect(find("voice.set.speed.pick")!.querySelector('[aria-checked="true"]')!.textContent).toBe("Normal");
});

test("the call bar's speed and Settings' Speed are one kept setting, with the same three stops: a pick in either shows in the other and reaches playback", async () => {
  let hears: import("../agent/voiceState").Hears | null = null;
  const played: number[] = [];
  seat((_desk, heard) => {
    hears = heard;
    return { rebind() {}, mute() {}, muteVoice() {}, speed: (speed) => void played.push(speed), close() {} };
  });
  try {
    await shown([OPENAI], { "voice.openai.voice": "marin", "voice.speed": 0.75 });
    await press(find("call")!);
    await act(async () => hears!.ready({ provider: "openai", name: "OpenAI", voice: "marin", desk: "d1", session: "v1" }));
    const pill = () => find("agent.voice.speed")!.textContent;
    const picked = () => find("voice.set.speed.pick")!.querySelector('[aria-checked="true"]')?.textContent;
    expect(pill()).toContain("0.75x");
    expect(played.at(-1)).toBe(0.75);
    await press(find("agent.voice.speed")!);
    const range = find("agent.voice.speed.range") as HTMLInputElement;
    expect([range.min, range.max, range.value]).toEqual(["0", "2", "0"]);
    expect(find("agent.voice.speed.pop")!.querySelector(".vb-stops")!.textContent).toBe("0.75x1x1.25x");
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(range, "2");
      range.dispatchEvent(new Event("input", { bubbles: true }));
    });
    expect(kept.at(-1)).toEqual({ key: "voice.speed", value: 1.25 });
    expect(picked()).toBe("Faster");
    expect(played.at(-1)).toBe(1.25);
    await press([...find("voice.set.speed.pick")!.querySelectorAll<HTMLElement>("button")].find((one) => one.textContent === "Normal")!);
    expect(pill()).toContain("1x");
    expect(range.value).toBe("1");
    expect(played.at(-1)).toBe(1);
  } finally {
    seat(null);
  }
});

test("Provider lists Off, then each provider, an unlinked one disabled; the one in use is picked", async () => {
  await shown([OPENAI, GEMINI]);
  expect(find("voice.set.provider.pick")!.textContent).toBe("OpenAI");
  const list = await listed("voice.set.provider.pick");
  expect(list.map((one) => [one.textContent, one.hasAttribute("data-disabled")])).toEqual([
    ["Off", false],
    ["OpenAI", false],
    ["Gemini · Not linked", true],
  ]);
});

test("Off keeps voice.provider off and unlinks nothing; the Voice row stays the first linked provider's", async () => {
  await shown([OPENAI, GEMINI]);
  await press((await listed("voice.set.provider.pick"))[0]!);
  expect(kept.at(-1)).toEqual({ key: "voice.provider", value: "off" });
  await until(() => find("voice.set.provider.pick")!.textContent === "Off");
  expect(find("voice.unlink.confirm")).toBeNull();
  expect(unlinked).toEqual([]);
  expect(find("voice.set.voice")!.textContent).toContain("powered by OpenAI.");
});

test("with two linked, picking the second keeps its id and unlinks nothing; the Voice row follows it", async () => {
  await shown([OPENAI, { ...GEMINI, state: "linked" }]);
  await press((await listed("voice.set.provider.pick"))[2]!);
  expect(kept.at(-1)).toEqual({ key: "voice.provider", value: "gemini" });
  await until(() => find("voice.set.provider.pick")!.textContent === "Gemini");
  expect(unlinked).toEqual([]);
  expect(find("voice.set.voice.name")!.textContent).toBe("Kore");
  expect(find("voice.set.voice")!.textContent).toContain("powered by Gemini.");
});

test("Manage lists Unlink for each linked provider and Link for each unlinked one", async () => {
  await shown([OPENAI, GEMINI]);
  expect(find("voice.set.provider.manage")!.textContent).toBe("Manage");
  expect((await listed("voice.set.provider.manage")).map((one) => one.textContent)).toEqual(["Unlink OpenAI…", "Link Gemini"]);
});

test("Unlink asks first, saying the key leaves the vault; Keep unlinks nothing, Unlink posts voice/unlink and leaves voice.provider", async () => {
  await shown([OPENAI, { ...GEMINI, state: "linked" }], { "voice.provider": "openai" });
  await press((await listed("voice.set.provider.manage"))[0]!);
  await until(() => find("voice.unlink.confirm") !== null);
  expect(find("voice.unlink.confirm")!.textContent).toContain("Unlink OpenAI?");
  expect(find("voice.unlink.confirm")!.textContent).toContain("Its key leaves your vault.");
  expect(unlinked).toEqual([]);
  await press([...find("voice.unlink.confirm")!.querySelectorAll<HTMLElement>("button")].find((one) => one.textContent === "Keep")!);
  await until(() => find("voice.unlink.confirm") === null);
  expect(unlinked).toEqual([]);
  await press((await listed("voice.set.provider.manage"))[0]!);
  await until(() => find("voice.unlink.go") !== null);
  await press(find("voice.unlink.go")!);
  await until(() => unlinked.length > 0);
  expect(unlinked).toEqual(["openai"]);
  expect(kept.some((one) => one.key === "voice.provider")).toBe(false);
});

test("Link <Name> opens its link sheet in place and unlinks nothing", async () => {
  await shown([OPENAI, GEMINI]);
  expect(find("sheet.open")).toBeNull();
  await press((await listed("voice.set.provider.manage"))[1]!);
  await until(() => find("sheet.open") !== null);
  expect(find("voice.unlink.confirm")).toBeNull();
  expect(unlinked).toEqual([]);
});

test("Provider Off with no provider linked is still the one Link row", async () => {
  await shown([{ ...OPENAI, state: "unlinked" }, GEMINI], { "voice.provider": "off" });
  expect([...document.querySelectorAll(".vc-row")].map((one) => one.getAttribute("data-eid"))).toEqual(["voice.set.provider"]);
});

test("Change opens the picker on the kept voice; Use keeps the voice and closes it", async () => {
  await shown([OPENAI], { "voice.openai.voice": "marin" });
  await press(find("voice.set.voice.change")!);
  expect(find("voice.picker.name")!.textContent).toBe("Marin");
  await press(find("voice.picker.next")!);
  await press(find("voice.picker.use")!);
  expect(kept.at(-1)).toEqual({ key: "voice.openai.voice", value: "cedar" });
  await until(() => find("voice.picker") === null);
  expect(find("voice.set.voice.name")!.textContent).toBe("Cedar");
});

test("during a call the Voice row reads Applies to the next call., and after it the usual line", async () => {
  seat(() => ({ rebind() {}, mute() {}, muteVoice() {}, speed() {}, close() {} }));
  try {
    await shown([OPENAI], { "voice.openai.voice": "marin" });
    expect(find("voice.set.voice")!.textContent).toContain("The voice Taji speaks in.");
    await press(find("call")!);
    expect(find("voice.set.voice")!.textContent).toContain("Applies to the next call.");
    expect(find("voice.set.voice")!.textContent).not.toContain("The voice Taji speaks in.");
    await press(find("call")!);
    expect(find("voice.set.voice")!.textContent).toContain("The voice Taji speaks in.");
  } finally {
    seat(null);
  }
});
