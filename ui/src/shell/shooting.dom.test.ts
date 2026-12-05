// A capture photographs the window, so the floats lying over a pane are hidden for the shot and put back after it.
import { expect, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";

registerDom();
const { shooting } = await import("./capture");

const mount = () => {
  document.body.innerHTML = `
    <div class="float" id="agent"></div>
    <div class="float" id="ticket" style="visibility: hidden"></div>
    <div class="float" id="slotted" data-place="pane"></div>
    <div id="pane"></div>`;
  return (id: string) => document.getElementById(id)!.style.visibility;
};

test("floats are hidden while the shot is taken and restored after; a pane and a conversation in a pane's slot stay", async () => {
  const seen = mount();
  const during: string[] = [];
  const out = await shooting(async () => {
    during.push(seen("agent"), seen("ticket"), seen("slotted"), seen("pane"));
    return "png";
  });
  expect(out).toBe("png");
  expect(during).toEqual(["hidden", "hidden", "", ""]);
  expect([seen("agent"), seen("ticket"), seen("slotted"), seen("pane")]).toEqual(["", "hidden", "", ""]);
});

test("a shot that throws still puts the floats back", async () => {
  const seen = mount();
  await expect(shooting(() => Promise.reject(new Error("no shot")))).rejects.toThrow("no shot");
  expect(seen("agent")).toBe("");
});
