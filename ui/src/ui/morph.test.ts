import { expect, test } from "bun:test";
import { veiled } from "@taji/kit/ui/morph";

test("a frame shows until its data lands, then is hidden until the intro forms what it holds", () => {
  expect(veiled(false, true, false)).toBe(false);
  expect(veiled(true, true, false)).toBe(true);
});

test("content that draws before its data (the vault's page, Sources) is hidden from mount, so it never shows, vanishes and re-forms", () => {
  expect(veiled(false, false, false)).toBe(true);
  expect(veiled(true, false, false)).toBe(true);
});

test("under reduced motion nothing is ever hidden for the intro", () => {
  for (const readied of [false, true]) for (const framed of [false, true]) expect(veiled(readied, framed, true)).toBe(false);
});
