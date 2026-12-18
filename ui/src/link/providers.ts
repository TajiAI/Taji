import { read } from "@taji/plugin";
import { pluginUrl } from "@taji/plugin/host";
import { queryClient } from "@taji/plugin/window";
import { setProviders, type Provider } from "@taji/kit/link/forms";

/** A row's mark as this page loads it: on a phone, under its frame key. */
const keyed = (row: Provider): Provider => (row.mark ? { ...row, mark: { ...row.mark, src: pluginUrl(row.mark.src) } } : row);

/** Fills the provider names, free flags and marks from the `plugins` node when it arrives and whenever it is reread; resolves on the first read. */
export async function followPlugins(): Promise<void> {
  queryClient.getQueryCache().subscribe(({ type, query }) => {
    if (type === "updated" && query.queryKey[0] === "read" && query.queryKey[1] === "plugins" && Array.isArray(query.state.data)) setProviders((query.state.data as Provider[]).map(keyed));
  });
  await queryClient.prefetchQuery({ queryKey: ["read", "plugins"], queryFn: ({ signal }) => read("plugins", signal) });
}
