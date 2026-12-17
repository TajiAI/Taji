import { expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ComponentType } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { Toolbar } from "@base-ui/react/toolbar";
import { Refused, type LinkNode, type ToolbarProps } from "@taji/plugin";
import { mockModule } from "@taji/kit/test/mockModule";

// A server render asks every store for its server snapshot; the window's stores have one value, the client's.
await mockModule<typeof import("react")>("react", (react) => ({
  useSyncExternalStore: <T,>(subscribe: (wake: () => void) => () => void, snapshot: () => T, server?: () => T) => react.useSyncExternalStore(subscribe, snapshot, server ?? snapshot),
}));
const { default: plugin } = await import("./plugin");

const Tools = plugin.fills!.find((fill) => fill.slot === "toolbar.trade@1")!.Body as ComponentType<ToolbarProps>;

/** The Trade group's fill over a kernel whose `ui` answered `stage` and whose `link` read is `link` (an Error: refused; absent: pending). */
function shown(link?: LinkNode | Error) {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "ui"], { stage: "paper" });
  const refused = link instanceof Error ? link : null;
  if (link && !refused) client.setQueryData(["read", "link"], link);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Toolbar.Root>
        <Tools deskId="d" chart={null} enabled link={refused ? undefined : (link as LinkNode | undefined)} linkRefused={refused} onView={() => {}} />
      </Toolbar.Root>
    </QueryClientProvider>,
  );
}

test("the book plugin fills the Trade group with the book chip alone, and offers the book as a pane", () => {
  expect(plugin.fills?.map((fill) => [fill.slot, fill.order])).toEqual([["toolbar.trade@1", 10]]);
  expect(plugin.panes?.map((pane) => [pane.kind, pane.label])).toEqual([["book", "Positions and orders"]]);
  const markup = shown();
  expect(markup).toContain('data-eid="toolbar.book"');
  expect(markup).not.toContain('data-eid="toolbar.panel"');
});

test("the stage known and link still pending, the toolbar's book chip says nothing rather than No paper account", () => {
  const markup = shown();
  expect(markup).toContain('data-eid="toolbar.book"');
  expect(markup).not.toContain("No paper account");
  // Once link answers with no paper row, it does.
  expect(shown({ accounts: [], venues: {} } as unknown as LinkNode)).toContain("No paper account");
});

test("a refused link read says so on the toolbar's book chip, never an empty face forever", () => {
  const markup = shown(new Refused("link", 500, null));
  expect(markup).toContain('data-eid="toolbar.book.refused"');
  expect(markup).toContain("Could not read accounts");
  expect(markup).not.toContain("No paper account");
  // Pending, it says nothing yet.
  expect(shown()).not.toContain("toolbar.book.refused");
});
