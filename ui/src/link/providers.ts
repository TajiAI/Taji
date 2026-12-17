import { read } from "@taji/plugin";
import { queryClient } from "@taji/plugin/window";
import { setProviders, type Provider } from "@taji/kit/link/forms";

/** Fills the provider names and free flags from the `plugins` node when it arrives and whenever it is reread; resolves on the first read. */
export async function followPlugins(): Promise<void> {
  queryClient.getQueryCache().subscribe(({ type, query }) => {
    if (type === "updated" && query.queryKey[0] === "read" && query.queryKey[1] === "plugins" && Array.isArray(query.state.data)) setProviders(query.state.data as Provider[]);
  });
  await queryClient.prefetchQuery({ queryKey: ["read", "plugins"], queryFn: ({ signal }) => read("plugins", signal) });
}
