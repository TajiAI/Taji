// The Risk field with no equity to size a percent against reads "—" as text, not as an input a person can focus and type in.
import { expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import { RiskField } from "./Drawing";

const draw = (noEquity: boolean) => renderToStaticMarkup(<RiskField eid="ch.risk" unit="%" onUnit={() => {}} text="1" onText={() => {}} noEquity={noEquity} />);

test("with no equity the Risk field is the text —, never an input", () => {
  const markup = draw(true);
  expect(markup).toContain('<span data-eid="ch.risk">—</span>');
  expect(markup).not.toContain("<input");
});

test("with equity the Risk field is an editable input", () => {
  const markup = draw(false);
  expect(markup).toContain("<input");
  expect(markup).not.toContain("readOnly");
});
