import { expect, test } from "bun:test";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { declaredMark, providers } from "./providers";

const root = `${import.meta.dir}/../../../plugins`;
const ids = readdirSync(root).filter((id) => existsSync(`${root}/${id}/taji-plugin.toml`));
const manifests = Object.fromEntries(ids.map((id) => [`${root}/${id}/taji-plugin.toml`, readFileSync(`${root}/${id}/taji-plugin.toml`, "utf8")]));
const files = Object.fromEntries(ids.flatMap((id) => (existsSync(`${root}/${id}/ui`) ? readdirSync(`${root}/${id}/ui`) : []).map((f) => [`${root}/${id}/ui/${f}`, `${id}/${f}`])));

test("a vendor with two plugins has one mark on the welcome", () => {
  const names = providers(manifests, files).map(([name]) => name);
  expect(names.filter((name) => name.startsWith("Robinhood"))).toEqual(["Robinhood Agentic"]);
  expect(names).toContain("Alpaca");
  expect(names).toContain("Cboe");
});

test("the welcome draws the file a manifest declares, at its scale", () => {
  expect(declaredMark('mark = { file = "ui/acme.svg", optical = 1.1 }\n')).toEqual({ file: "ui/acme.svg", optical: 1.1 });
  expect(declaredMark('id = "acme"\n\n[mark]\nfile = "ui/acme.png"\n\n[card]\n')).toEqual({ file: "ui/acme.png" });
  expect(declaredMark('id = "acme"\n')).toBeNull();
  const toml = 'name = "Acme"\nmark = { file = "ui/logo.svg", optical = 1.2 }\n\n[[sources]]\nid = "acme"\n';
  expect(providers({ "p/acme/taji-plugin.toml": toml }, { "p/acme/ui/mark.svg": "wrong", "p/acme/ui/logo.svg": "logo" })).toEqual([["Acme", { src: "logo", optical: 1.2 }, "data"]]);
});
