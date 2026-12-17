import { expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import Sash, { stepSash } from "./Sash";

test("stepSash steps 16px on arrows, 64px with Shift, clamps to bounds, and resets on Enter or Space", () => {
  const base = { orientation: "vertical" as const, edge: "start" as const, value: 480, min: 360, max: 700, defaultValue: 520 };
  expect(stepSash({ ...base, key: "ArrowLeft" })).toBe(496);
  expect(stepSash({ ...base, key: "ArrowRight" })).toBe(464);
  expect(stepSash({ ...base, key: "ArrowLeft", shift: true })).toBe(544);
  expect(stepSash({ ...base, key: "ArrowRight", shift: true })).toBe(416);

  // Clamps to min and max.
  expect(stepSash({ ...base, value: 370, key: "ArrowRight" })).toBe(360);
  expect(stepSash({ ...base, value: 690, key: "ArrowLeft" })).toBe(700);
  expect(stepSash({ ...base, value: 680, key: "ArrowLeft", shift: true })).toBe(700);
  expect(stepSash({ ...base, value: 380, key: "ArrowRight", shift: true })).toBe(360);

  // Enter and Space reset to the default (clamped to bounds).
  expect(stepSash({ ...base, key: "Enter" })).toBe(520);
  expect(stepSash({ ...base, key: " " })).toBe(520);
  expect(stepSash({ ...base, max: 450, key: "Enter" })).toBe(450);

  // An end-edge vertical sash grows to the right; a horizontal sash listens to Up/Down alone.
  expect(stepSash({ ...base, edge: "end", key: "ArrowRight" })).toBe(496);
  expect(stepSash({ ...base, edge: "end", key: "ArrowLeft" })).toBe(464);
  expect(stepSash({ ...base, key: "ArrowUp" })).toBeNull();
  expect(stepSash({ ...base, orientation: "horizontal", edge: "end", key: "ArrowDown" })).toBe(496);
  expect(stepSash({ ...base, orientation: "horizontal", edge: "end", key: "ArrowUp" })).toBe(464);
  expect(stepSash({ ...base, orientation: "horizontal", edge: "end", key: "ArrowLeft" })).toBeNull();
  expect(stepSash({ ...base, key: "Tab" })).toBeNull();

  // `step` replaces both sizes.
  expect(stepSash({ ...base, step: 30, key: "ArrowLeft" })).toBe(510);
  expect(stepSash({ ...base, step: 30, key: "ArrowLeft", shift: true })).toBe(510);
});

test("Sash renders separator semantics, aria-controls, name and value bounds", () => {
  const markup = renderToStaticMarkup(
    <Sash
      className="frame-sash"
      eid="frame.side.sash"
      size={480}
      min={360}
      max={700}
      defaultSize={520}
      controls="side-pane"
      name="Watchlist width"
      onSize={() => {}}
    />,
  );
  expect(markup).toContain('role="separator"');
  expect(markup).toContain('aria-orientation="vertical"');
  expect(markup).toContain('aria-controls="side-pane"');
  expect(markup).toContain('aria-label="Watchlist width"');
  expect(markup).toContain('aria-valuemin="360"');
  expect(markup).toContain('aria-valuemax="700"');
  expect(markup).toContain('aria-valuenow="480"');
  expect(markup).toContain('tabindex="0"');
  expect(markup).toContain('class="frame-sash"');
  expect(markup).toContain('data-eid="frame.side.sash"');
});
