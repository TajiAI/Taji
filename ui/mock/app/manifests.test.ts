import { expect, test } from "bun:test";
import rows from "../../../engine/crates/taji/tests/fixtures/wire/plugin-rows.json";
import { SCENES } from "./scenes";

type Row = { id: string; layers?: { id: string; readiness?: unknown }[]; products?: { product: string }[] };
const FIXTURE = rows as Record<string, Row>;
// The scenes' `outsider` stands in for `ui/walk/frame/outsider/`, not `plugins/outsider`.
const STAND_INS = new Set(["outsider"]);
const decl = ({ readiness: _, ...rest }: { readiness?: unknown }) => rest;

test("every in-tree plugin row a scene serves equals its manifest's, layer by layer and product by product", () => {
  const drift = new Set<string>();
  for (const scene of SCENES) {
    for (const row of (scene.tree.plugins ?? []) as Row[]) {
      const kernel = FIXTURE[row.id];
      if (!kernel || STAND_INS.has(row.id)) continue;
      for (const layer of row.layers ?? []) {
        const want = kernel.layers?.find((one) => one.id === layer.id);
        if (!want || !Bun.deepEquals(decl(layer), want)) drift.add(layer.id);
      }
      for (const product of row.products ?? []) {
        const want = kernel.products?.find((one) => one.product === product.product);
        if (!want || !Bun.deepEquals(product, want)) drift.add(product.product);
      }
    }
  }
  expect([...drift].sort()).toEqual([]);
});
