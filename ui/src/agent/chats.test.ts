import { expect, test } from "bun:test";
import type { Hand } from "../link/flows";
import { joined, type Chat } from "./chats";

const chat = (session: string): Chat => ({ session, agent: "claude", title: session, at: null, pinned: false });
const hand = (session: string, state: Hand["state"]): Hand => ({ session, agent: "claude", name: "Claude Code", state, why: null, last: null, flow: null });

test("a chat takes the hand of its session; one no running agent holds has none", () => {
  const rows = joined([chat("a"), chat("b")], [hand("b", "asking"), hand("z", "working")]);
  expect(rows.map((row) => [row.session, row.hand?.state ?? null])).toEqual([
    ["a", null],
    ["b", "asking"],
  ]);
});

test("the kernel's order is kept", () => {
  expect(joined([chat("new"), chat("old")], []).map((row) => row.session)).toEqual(["new", "old"]);
});
