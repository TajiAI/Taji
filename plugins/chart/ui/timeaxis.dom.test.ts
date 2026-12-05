// The time axis sits at the foot of `.chart`, which the frame stops above the bottom bar. A pane plugin bundled into the
// window brings its sheets into the same document, after the chart's; one that styled `.chart` too gave the box the pane's
// whole height, so the axis fell under the bottom bar.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { registerDom } from "@taji/kit/test/dom";

registerDom();

const sheet = (path: string) => readFileSync(Bun.resolveSync(path, import.meta.dir), "utf8");

test("the chart box keeps its insets under a pane plugin's Chart sheet, so the time axis shows above the bottom bar", () => {
  for (const path of ["./chart.css", "../../../ui/src/shell/shell.css", "../../../ui/src/shell/frame.css", "../../../packages/plugin/chart/chart.css"]) {
    const style = document.createElement("style");
    style.textContent = sheet(path);
    document.head.append(style);
  }
  document.body.innerHTML = `<section class="pane" data-kind="chart"><div class="pane-head"></div><div class="chart"><div class="axis-t"></div></div><div class="fr-bottom"></div></section>`;
  const box = getComputedStyle(document.querySelector(".chart")!);
  expect(box.position).toBe("absolute");
  expect(box.height).not.toBe("100%");
});
