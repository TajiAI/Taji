import { TRADING } from "@taji/plugin/window";
import { expect, test } from "bun:test";
import { BURST_MS, burst, ECHO_MS, EXECUTION, exitFailed, heldExecution, heldSounds, SOUNDED, soundOf, whoOf } from "@taji/kit/shell/cues";

test("cues are on by default: a fill, a partial, a cancel, a refusal and an exit; placing and modifying are quiet", () => {
  const sounds = heldSounds(null);
  expect(sounds).toEqual(SOUNDED);
  expect(soundOf("filled", "seat", sounds, TRADING)).toEqual({ sound: "3 Notes Reverb", volume: 0.5 });
  for (const cue of ["partial", "cancelled", "rejected", "exit_fired", "exit_failed"] as const) expect(soundOf(cue, "agent", sounds, TRADING)).not.toBeNull();
  for (const cue of ["placed", "modified"] as const) expect(soundOf(cue, "you", sounds, TRADING)).toBeNull();
});

test("Execution sound is the Filled cue's switch, sound and volume; the master switch silences every cue", () => {
  const sounds = heldSounds(null);
  expect(soundOf("filled", "you", sounds, { ...TRADING, sound: false })).toBeNull();
  expect(soundOf("filled", "you", sounds, { ...TRADING, sound_name: "Chirpy", sound_volume: 80 })).toEqual({ sound: "Chirpy", volume: 0.8 });
  const off = heldSounds({ on: false });
  expect(soundOf("filled", "you", off, TRADING)).toBeNull();
  expect(soundOf("rejected", "you", off, TRADING)).toBeNull();
});

test("who acted filters a cue; a source unread always plays", () => {
  const sounds = heldSounds({ who: { seat: false } });
  expect(soundOf("filled", "seat", sounds, TRADING)).toBeNull();
  expect(soundOf("filled", "agent", sounds, TRADING)).not.toBeNull();
  expect(soundOf("filled", null, sounds, TRADING)).not.toBeNull();
  expect([whoOf("Human"), whoOf({ Agent: {} }), whoOf({ Seat: "orb" }), whoOf({ Exit: {} }), whoOf("EodFlatten"), whoOf("Reconciler")]).toEqual(["you", "agent", "seat", "exit", "exit", null]);
});

test("a saved setting is taken field by field; a field of another type or a sound that is none is the default's", () => {
  const sounds = heldSounds({ volume: 80, who: { agent: "no" }, cues: { cancelled: { on: false }, partial: { sound: "Siren" }, placed: { on: true, sound: "Chirpy" } } });
  expect(sounds.volume).toBe(80);
  expect(sounds.who.agent).toBe(true);
  expect(sounds.cues.cancelled).toEqual({ on: false, sound: "Beep-beep" });
  expect(sounds.cues.partial).toEqual({ on: true, sound: "Thin" });
  expect(soundOf("placed", "you", sounds, TRADING)).toEqual({ sound: "Chirpy", volume: 0.8 });
  expect(heldSounds({ volume: 500 }).volume).toBe(100);
  expect(heldSounds("loud")).toEqual(SOUNDED);
});

test("a burst of one kind plays once; another kind plays beside it; a refusal and a failed exit play each time, but for one event's echo", () => {
  const gate = burst();
  expect([gate("filled", 0), gate("filled", 200), gate("filled", BURST_MS - 1), gate("filled", BURST_MS)]).toEqual([true, false, false, true]);
  expect(gate("partial", 300)).toBe(true);
  expect([gate("rejected", 0), gate("rejected", 10), gate("rejected", ECHO_MS), gate("exit_failed", 10), gate("exit_failed", ECHO_MS + 10)]).toEqual([true, false, true, true, true]);
});

test("an exit's failure cues; its feed lapsing and reopening does not", () => {
  expect(exitFailed("exit for AAPL did not fire: the venue refused the order")).toBe(true);
  expect(exitFailed("feed for AAPL lapsed: socket closed; reopening")).toBe(false);
  expect(exitFailed(null)).toBe(false);
});

test("the window's process reads Execution sound off taji.trading as the page does, field by field", () => {
  expect(heldExecution(null)).toEqual(EXECUTION);
  expect(heldExecution({ sound: false, sound_volume: 20, sound_name: "Chirpy", one_click: true })).toEqual({ sound: false, sound_volume: 20, sound_name: "Chirpy" });
  expect(heldExecution({ sound: "no", sound_name: "Siren" })).toEqual(EXECUTION);
  expect({ sound: TRADING.sound, sound_volume: TRADING.sound_volume, sound_name: TRADING.sound_name }).toEqual(EXECUTION);
});

test("a cue may name one of the user's own sounds; one they removed is the default's again", () => {
  const own = [{ name: "Desk bell", file: "desk-bell.wav" }];
  const saved = { cues: { rejected: { sound: "Desk bell" } } };
  expect(heldSounds(saved, own).cues.rejected.sound).toBe("Desk bell");
  expect(heldSounds(saved, []).cues.rejected.sound).toBe(SOUNDED.cues.rejected.sound);
  expect(heldExecution({ sound_name: "Desk bell" }, own).sound_name).toBe("Desk bell");
});
