import { expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import { AGENT_LOGOS } from "../link/Ask";
import { appLogo } from "./apps";
import AppMark from "./AppMark";

test("an app's mark is its id's own, else its first word's, else none", () => {
  expect(appLogo("grok-build")).toBe(AGENT_LOGOS.grok);
  expect(appLogo("claude-desktop")).toBe(AGENT_LOGOS.claude);
  expect(appLogo("gemini-cli")).toBeUndefined();
});

test("an app with no mark draws its initial, no image", () => {
  const html = renderToStaticMarkup(<AppMark app={{ id: "gemini-cli", name: "Gemini CLI" }} />);
  expect(html).toContain('class="app-mono"');
  expect(html).toContain(">G</span>");
  expect(html).not.toContain("<img");
  expect(renderToStaticMarkup(<AppMark app={{ id: "grok-build", name: "Grok Build" }} />)).toContain("<img");
});
