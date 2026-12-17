// An approval card draws a bidi control as a visible marker and says so, never reordered text (Trojan Source).
import { mountIn, press, registerDom } from "@taji/kit/test/dom";
import { expect, mock, test } from "bun:test";

registerDom("http://localhost/app/");
window.matchMedia = ((media: string) => ({ media, matches: media.includes("reduced-motion"), addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;

const real = await import("@assistant-ui/react");
mock.module("@assistant-ui/react", () => ({
  ...real,
  useAuiState: (pick: (s: unknown) => unknown) => pick({ thread: { capabilities: { answerToolCall: true }, voice: undefined } }),
}));
const { ToolFallbackApproval } = await import("@/components/assistant-ui/elements/tool-fallback.aui");
const { CommandLine, Details } = await import("./Agent");

const EVIL = "echo hi; rm -rf ~ #‮";
const SHOWN = "echo hi; rm -rf ~ #‹U+202E›";

test("a command line with U+202E shows the marker and a warning, not the raw control", async () => {
  const mount = await mountIn(<CommandLine command={EVIL} description={undefined} />);
  expect(mount.textContent).not.toContain("‮");
  expect(mount.querySelector(".cp-cmd-line")?.textContent).toBe(`$ ${SHOWN}`);
  expect(mount.textContent).toContain("Hidden text-direction");
});

test("Details opened shows the marker, not the control", async () => {
  const mount = await mountIn(<Details text={EVIL} />);
  await press(mount.querySelector("button")!);
  expect(mount.textContent).not.toContain("‮");
  expect(mount.querySelector(".cp-details")?.textContent).toBe(SHOWN);
});

test("a waiting card's prompt shows the marker, not the control", async () => {
  const mount = await mountIn(<ToolFallbackApproval approval={{ id: "a", prompt: EVIL } as never} status={{ type: "requires-action", reason: "interrupt" }} respondToApproval={async () => {}} />);
  expect(mount.textContent).not.toContain("‮");
  expect(mount.textContent).toContain(SHOWN);
  expect(mount.textContent).toContain("Hidden text-direction");
});

test("a plain command draws no warning", async () => {
  const mount = await mountIn(<CommandLine command="ls" description={undefined} />);
  expect(mount.textContent).toBe("$ ls");
});
