import { expect, test } from "bun:test";
import { readdirSync, readFileSync } from "node:fs";
import { providers } from "./providers";

const root = `${import.meta.dir}/../../../plugins`;
const ids = readdirSync(root).filter((id) => { try { readFileSync(`${root}/${id}/taji-plugin.toml`); return true; } catch { return false; } });
const manifests = Object.fromEntries(ids.map((id) => [`${root}/${id}/taji-plugin.toml`, readFileSync(`${root}/${id}/taji-plugin.toml`, "utf8")]));
const marks = Object.fromEntries(ids.filter((id) => readdirSync(`${root}/${id}`).includes("ui") && readdirSync(`${root}/${id}/ui`).some((f) => /^mark\.(svg|png)$/.test(f))).map((id) => [id, { src: id }]));

test("a vendor with two plugins has one mark on the welcome", () => {
  const names = providers(manifests, marks).map(([name]) => name);
  expect(names.filter((name) => name.startsWith("Robinhood"))).toEqual(["Robinhood Agentic"]);
  expect(names).toContain("Alpaca");
  expect(names).toContain("Cboe");
});
