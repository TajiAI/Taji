// The mock's plugins, packed once per process for `serveProd` wherever scenes are shot (`reach.ts`) or filmed (`film.ts`),
// into a temporary directory dropped on exit: each builder a scene's tree carries already packed (`plugin/<id>/ui/<name>.js`,
// which the in-page kernel answers but a layer's frame loads over HTTP) written out.
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { SCENES } from "./scenes";

const root = mkdtempSync(join(tmpdir(), "taji-mock-plugins-"));
process.on("exit", () => rmSync(root, { recursive: true, force: true }));

/** Packed builder directories by plugin id, `ServeOptions["plugins"]`. */
export const PACKED: Record<string, string> = {};

for (const scene of SCENES) {
  for (const [path, body] of Object.entries(scene.tree)) {
    const [, id, name] = /^plugin\/([^/]+)\/ui\/([\w-]+\.js)$/.exec(path) ?? [];
    if (!id || !name || typeof body !== "string") continue;
    const file = join((PACKED[id] ??= join(root, id)), name);
    // One server answers every scene: two scenes giving one builder two bodies would serve one of them to both.
    if (existsSync(file) && readFileSync(file, "utf8") !== body) throw new Error(`${scene.id}: ${path} differs from another scene's`);
    mkdirSync(PACKED[id]!, { recursive: true });
    writeFileSync(file, body);
  }
}
