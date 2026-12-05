import { expect, test } from "bun:test";
import { generatePassword } from "./vault";

test("a generated password is four groups of five unambiguous symbols", () => {
  const seen = new Set<string>();
  for (let i = 0; i < 200; i++) {
    const password = generatePassword();
    expect(password).toMatch(/^([A-HJ-NP-Z2-9]{5}-){3}[A-HJ-NP-Z2-9]{5}$/);
    expect(password.replaceAll("-", "")).toHaveLength(20);
    seen.add(password);
  }
  expect(seen.size).toBe(200);
});
