import { expect, test } from "bun:test";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { encode } from "./clipEncode";

// Pillow runs through `uv`, as `clip.ts` does.
const python = (code: string, ...args: string[]) => {
  const run = Bun.spawnSync(["uv", "run", "--with", "pillow", "python", "-I", "-c", code, ...args], { stderr: "inherit" });
  expect(run.exitCode).toBe(0);
  return run.stdout.toString().trim();
};

test("a cut to a dark page leaves none of the page before it on screen", () => {
  const dir = mkdtempSync(join(tmpdir(), "taji-clip-test-"));
  try {
    // Dim grey text and borders on near-black differ from it by under 90 summed: the page before the cut, then the bare page.
    python(
      `
import sys
from PIL import Image, ImageDraw
dir = sys.argv[1]
before = Image.new("RGB", (1440, 900), (12, 12, 14))
for y in range(0, 900, 60):
    ImageDraw.Draw(before).rectangle((40, y, 1400, y + 30), fill=(40, 40, 44))
before.save(f"{dir}/f0.png")
Image.new("RGB", (1440, 900), (12, 12, 14)).save(f"{dir}/f1.png")
`,
      dir,
    );
    writeFileSync(
      join(dir, "shots.json"),
      JSON.stringify([
        { file: "f0.png", ms: 100, key: true },
        { file: "f1.png", ms: 100, key: true },
      ]),
    );
    expect(encode(dir, join(dir, "out.gif"), "#2a2a2e")).toBe(0);
    const worst = python(
      `
import sys
from PIL import Image, ImageChops, ImageSequence
last = [f.convert("RGB") for f in ImageSequence.Iterator(Image.open(sys.argv[1] + "/out.gif"))][-1]
print(max(hi for _, hi in ImageChops.difference(last, Image.new("RGB", last.size, (12, 12, 14))).getextrema()))
`,
      dir,
    );
    expect(Number(worst)).toBeLessThanOrEqual(4);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
