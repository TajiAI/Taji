// The welcome's providers, off the plugin manifests: one per vendor that serves data (`[[sources]]`) and has a mark.
export type Provider = [name: string, mark: { src: string }, group: "data" | "broker"];

/** `manifests` is each `plugins/<id>/taji-plugin.toml` by path. A vendor with two plugins (`robinhood-agentic`, `robinhood-web`) is one mark: the first, by id. */
export function providers(manifests: Record<string, string>, marks: Record<string, { src: string }>): Provider[] {
  const vendors = new Set<string>();
  return Object.entries(manifests).sort(([a], [b]) => a.localeCompare(b)).flatMap(([path, toml]): Provider[] => {
    const id = path.split("/").at(-2)!, vendor = id.split("-")[0]!, src = marks[id]?.src, name = /^name = "(.*)"$/m.exec(toml)?.[1];
    if (!src || !name || !/^\[\[sources\]\]$/m.test(toml) || vendors.has(vendor)) return [];
    vendors.add(vendor);
    return [[name, { src }, /^group = "Brokerages"$/m.test(toml) ? "broker" : "data"]];
  });
}
