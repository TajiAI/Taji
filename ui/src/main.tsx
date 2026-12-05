import "./sheets";
import "@taji/kit/fonts-ext.css";
import { cueBridge } from "@taji/kit/shell/cues";
import { holdSounds, playFile, playSound } from "@taji/kit/trade/sounds";
import { ownUrl } from "@taji/kit/trade/sounds/names";

const gate = new URLSearchParams(location.search).get("gate");
// In Taji's window its process decides each cue and this page plays it, whatever it shows; `?gate=sound` is the
// page that never shows, which plays them while the window is closed (`window/src/main.ts`), so it loads nothing else.
const bridge = cueBridge();
if (bridge) {
  holdSounds();
  bridge.on(({ sound, volume, file }) => void (file ? playFile(ownUrl(file), volume) : playSound(sound, volume)));
}
if (gate !== "sound") {
  const [, app] = await Promise.all([import("./agent/seat"), import("./app")]);
  await app.open(gate);
}
