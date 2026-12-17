// Connections' Voice card once a provider is linked: the Voice, Microphone and Volume rows, and what each keeps.
import { afterEach, expect, mock, test } from "bun:test";
import { press, registerDom, until } from "@taji/kit/test/dom";
import forms from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";

registerDom();
const kept: { key: string; value: unknown }[] = [];
globalThis.fetch = ((url: string, init?: RequestInit) => {
  if (String(url).endsWith("/verb/ui/settings/set")) {
    kept.push(JSON.parse(String(init!.body)));
    return Promise.resolve(Response.json({}));
  }
  return new Promise<Response>(() => {});
}) as unknown as typeof fetch;
mock.module("../agent/voiceSamples", () => ({ samples: () => [] }));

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
const KEYS = ["voice.openai.voice", "voice.microphone", "voice.volume"];

let unmount = async () => {};
afterEach(async () => {
  await unmount();
  for (const key of KEYS) hold(key, null);
  kept.length = 0;
  Object.assign(media, { devices: INPUTS, asked: 0, stopped: 0 });
});

const find = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);

/** A button that turns the call on, standing for the composer's toggle; the layer is the composer's, so `Voice` sits beside it, as in Frame. */
function Call() {
  return <button data-eid="call" onClick={useVoice().toggle} />;
}

async function shown(rows: object[], settings: Record<string, unknown> = {}) {
  for (const [key, value] of Object.entries(settings)) hold(key, value);
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", "voice"], rows);
  client.setQueryData(["read", "link/forms"], forms);
  const host = document.body.appendChild(document.createElement("div"));
  host.className = "connections";
  const root = createRoot(host);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <VoiceLayer desk="d1">
          <Call />
        </VoiceLayer>
        <Voice board={false} />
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

test("with no provider linked there are no Voice, Microphone or Volume rows", async () => {
  await shown([{ ...OPENAI, state: "unlinked" }, GEMINI]);
  expect(find("voice.list")).not.toBeNull();
  for (const eid of ["voice.set.voice", "voice.set.microphone", "voice.set.volume"]) expect(find(eid)).toBeNull();
});

test("once a provider is linked: Voice reads the kept voice with Change and help naming the provider, Microphone the kept device, Volume its percentage", async () => {
  await shown([OPENAI, GEMINI], { "voice.openai.voice": "cedar", "voice.volume": 40, "voice.microphone": { id: "mic-usb-b", label: "USB Microphone 2" } });
  await until(() => find("voice.set.microphone.pick")!.textContent!.includes("USB"));
  const voice = find("voice.set.voice")!;
  expect(find("voice.set.voice.name")!.textContent).toBe("Cedar");
  expect(voice.textContent).toContain("The voice Taji speaks in. AI-generated, from OpenAI.");
  expect(find("voice.set.voice.change")!.textContent).toBe("Change");
  expect(find("voice.set.microphone.pick")!.textContent).toBe("USB Microphone 2");
  const range = find("voice.set.volume.range") as HTMLInputElement;
  expect([range.type, range.min, range.max, range.value]).toEqual(["range", "0", "100", "40"]);
  expect(find("voice.set.volume")!.textContent).toContain("40%");
});

test("with no voice kept the Voice row reads Not set, and with no device kept Microphone reads System default and Volume 100%", async () => {
  await shown([OPENAI]);
  expect(find("voice.set.voice.name")!.textContent).toBe("Not set");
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
  await until(() => document.querySelectorAll('[role="option"]').length > 1);
  const options = () => [...document.querySelectorAll<HTMLElement>('[role="option"]')];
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

test("Change opens the picker on the kept voice, no subtitle; Use keeps the voice and closes it", async () => {
  await shown([OPENAI], { "voice.openai.voice": "marin" });
  await press(find("voice.set.voice.change")!);
  expect(find("voice.picker.name")!.textContent).toBe("Marin");
  expect(find("voice.picker.sub")).toBeNull();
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
