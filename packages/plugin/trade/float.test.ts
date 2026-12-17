import { expect, test } from "bun:test";
import { chainShown, legTicketDrawn, markDomDraft, opensTicket } from "./float";

test("a staged draft opens the ticket, but never one the DOM is placing; the mark ends with the act", () => {
  expect(opensTicket("AAPL|")).toBe(true);
  const done = markDomDraft("AAPL|");
  expect(opensTicket("AAPL|")).toBe(false);
  expect(opensTicket("MSFT|")).toBe(true);
  done();
  expect(opensTicket("AAPL|")).toBe(true);
});

test("the order ticket yields while any LegTicket is drawn: one of two chain panes closing keeps it yielding", () => {
  expect(chainShown()).toBe(false);
  const a = legTicketDrawn();
  const b = legTicketDrawn();
  b();
  expect(chainShown()).toBe(true);
  a();
  expect(chainShown()).toBe(false);
});
