// The frame's bars are styled by bare class (`frame.css`): a bar's class on anything else takes their glass and rim.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { sources } from "../sources";

/** Each bar's class and the one file that draws it. */
const OWNERS: Record<string, string> = { side: "shell/LeftBar.tsx", "fr-top": "shell/Toolbar.tsx", "tl-dock": "chart/ui/Tools.tsx", agent: "agent/Agent.tsx" };

const frame = readFileSync(new URL("./frame.css", import.meta.url), "utf8");
const bars = [...frame.matchAll(/^:is\((.*?)\)\{position:relative/gm)].flatMap((m) => m[1].split(",").map((s) => /^\.([\w-]+)/.exec(s)?.[1]).filter(Boolean)) as string[];

test("a bar's class is worn only by its owner", () => {
  expect(bars.toSorted()).toEqual(Object.keys(OWNERS).toSorted());
  const worn = sources()
    .filter(([, file]) => /\.tsx$/.test(file) && !/\.test\.tsx$/.test(file))
    .flatMap(([root, file]) =>
      [...readFileSync(join(root, file), "utf8").matchAll(/className=(?:"([^"]*)"|\{`([^`]*)`\})/g)]
        .flatMap((m) => (m[1] ?? m[2]).split(/\s+/))
        .filter((name) => bars.includes(name) && !file.endsWith(OWNERS[name]))
        .map((name) => `${file}: ${name}`),
    );
  expect(worn).toEqual([]);
});
