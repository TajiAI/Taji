import { expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import { markNote } from "@taji/plugin";
import { MarkChip } from "@taji/kit/book/mark";
import { Pnl } from "./Trading";

test("a live mark draws no chip; a delayed one the legend's D, a stale one its !, each saying why", () => {
  expect(renderToStaticMarkup(<MarkChip note={markNote({ liveness: "live" })} />)).toBe("");
  const delayed = renderToStaticMarkup(<MarkChip note={markNote({ liveness: "delayed" })} />);
  expect(delayed).toContain('data-chip="delay"');
  expect(delayed).toContain('data-tip="Delayed mark: this P&amp;L is not real-time"');
  expect(delayed).toContain(">D<");
  const stale = renderToStaticMarkup(<MarkChip note={markNote({ liveness: "stale" })} />);
  expect(stale).toContain('data-chip="problem"');
  expect(stale).toContain(">!<");
});

test("P&L off a non-live mark is marked: its figure carries the note and the chip beside it; off a live one, neither", () => {
  const live = renderToStaticMarkup(<Pnl text="312.00" note={null} />);
  expect(live).not.toContain("data-liveness");
  expect(live).not.toContain("mk-chip");
  const stale = renderToStaticMarkup(<Pnl text="312.00" note={markNote({ liveness: "stale" })} />);
  expect(stale).toContain('data-liveness="stale"');
  expect(stale).toContain("mk-chip");
  expect(stale).toContain("312.00");
});
