import { queryClient } from "@taji/plugin/window";
import { expect, test } from "bun:test";
import { withPending } from "@taji/plugin/test";
import { composerShut, editNote, editedWord, grouped, metaLine, removeNote, type SymbolNote } from "./SymbolNotes";

const note = (id: string, symbol: string | null): SymbolNote => ({ id, symbol, text: id, created_utc: 0, edited_utc: 0 });

test("All notes groups by symbol in the notes' order, the notes on no symbol last", () => {
  const notes = [note("a", "SPY"), note("b", null), note("c", "AAPL"), note("d", "SPY")];
  expect(grouped(notes).map(([symbol, held]) => [symbol, held.map((one) => one.id)])).toEqual([
    ["SPY", ["a", "d"]],
    ["AAPL", ["c"]],
    [null, ["b"]],
  ]);
  expect(grouped([])).toEqual([]);
});

test("Last edited reads Today, Yesterday, else the date, by the viewer's own days", () => {
  const now = new Date(2026, 9, 15, 0, 30).getTime();
  const at = (date: Date) => date.getTime() / 1000;
  expect(editedWord(at(new Date(2026, 9, 15, 0, 5)), now)).toBe("Today");
  expect(editedWord(at(new Date(2026, 9, 14, 23, 50)), now)).toBe("Yesterday");
  expect(editedWord(at(new Date(2026, 9, 14, 0, 0)), now)).toBe("Yesterday");
  expect(editedWord(at(new Date(2026, 9, 13, 23, 59)), now)).toBe("Oct 13, 2026");
});

test("A card's meta line is the day and time, Last edited once the note was edited", () => {
  const now = new Date(2026, 9, 15, 22, 0).getTime();
  const at = new Date(2026, 9, 15, 21, 52).getTime() / 1000;
  expect(metaLine({ ...note("a", "KO"), created_utc: at, edited_utc: at }, now)).toBe("Today, 21:52");
  expect(metaLine({ ...note("a", "KO"), created_utc: at - 86_400, edited_utc: at }, now)).toBe("Last edited Today, 21:52");
});

test("the composer is open on a symbol with no notes, and Cancel collapses it there as on one with notes", () => {
  expect(composerShut(false, false, false)).toBe(false);
  expect(composerShut(false, false, true)).toBe(true);
  expect(composerShut(true, false, false)).toBe(true);
  expect(composerShut(false, true, true)).toBe(false);
});

test("a note's remove and edit show in the list before the kernel answers, and a refusal restores it", async () => {
  const node = "desk/d/symbol_notes";
  const texts = () => (queryClient.getQueryData(["read", node]) as SymbolNote[]).map((one) => one.text);
  const cases: [() => Promise<unknown>, string[], string[]][] = [
    [() => removeNote(node, "a"), ["b"], ["a", "b"]],
    [() => editNote(node, "b", "new"), ["a", "new"], ["a", "b"]],
  ];
  for (const [post, shown, back] of cases)
    await withPending(async (answer) => {
      for (const status of [200, 409]) {
        queryClient.setQueryData(["read", node], [note("a", "SPY"), note("b", "SPY")]);
        const sent = post();
        expect(texts()).toEqual(shown);
        await answer(status);
        await sent;
        expect(texts()).toEqual(status === 200 ? shown : back);
      }
    });
});
