import { expect, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";

registerDom();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { UpdateLine } = await import("./Toolbar");

async function mounted(update: unknown) {
  document.body.innerHTML = "";
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", "update"], update);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <UpdateLine />
      </QueryClientProvider>,
    ),
  );
  return { line: host.querySelector('[data-eid="toolbar.update"]'), cleanup: () => act(async () => root.unmount()) };
}

test("the kernel's update node draws the version, with no link", async () => {
  const { line, cleanup } = await mounted({ version: "9.9.9" });
  expect(line!.textContent).toBe("Taji 9.9.9 is out.");
  expect(line!.querySelector("a, button")).toBeNull();
  await cleanup();
});

test("a null update node draws nothing", async () => {
  const { line, cleanup } = await mounted(null);
  expect(line).toBeNull();
  await cleanup();
});
