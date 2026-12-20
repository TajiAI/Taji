import { expect, mock, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";

registerDom();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { Toolbar: Bar } = await import("@base-ui/react/toolbar");
const acted: string[] = [];
const shell = await import("@taji/plugin/window");
mock.module("@taji/plugin/window", () => ({ ...shell, unlockAgain: () => acted.push("unlock") }));
const { UpdateLine, VaultLock } = await import("./Toolbar");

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

test("a locked vault draws the lock that unlocks; an unlocked one draws none", async () => {
  const draw = async (state: string | null) => {
    document.body.innerHTML = "";
    const host = document.body.appendChild(document.createElement("div"));
    const root = createRoot(host);
    const link = (state ? { vault: { state } } : undefined) as never;
    await act(async () => root.render(<Bar.Root><VaultLock link={link} /></Bar.Root>));
    return { btn: host.querySelector<HTMLElement>('[data-eid="toolbar.vault.locked"]'), cleanup: () => act(async () => root.unmount()) };
  };
  const locked = await draw("locked");
  expect(locked.btn!.getAttribute("data-tip")).toBe("Vault locked — unlock");
  await act(async () => locked.btn!.click());
  expect(acted).toEqual(["unlock"]);
  await locked.cleanup();
  for (const state of ["unlocked", null]) {
    const one = await draw(state);
    expect(one.btn).toBeNull();
    await one.cleanup();
  }
});
