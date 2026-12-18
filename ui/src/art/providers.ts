// The welcome's providers, off the plugin manifests: one per vendor that serves data (`[[sources]]`) and declares a mark.
export type Provider = [name: string, mark: { src: string; optical?: number }, group: "data" | "broker"];

/** The mark a manifest declares (`mark = { file = …, optical = … }`, or a `[mark]` table): its file under the plugin's directory and its scale. */
export function declaredMark(toml: string): { file: string; optical?: number } | null {
  const body = /^mark = \{(.*)\}$/m.exec(toml)?.[1] ?? /^\[mark\]\n((?:\w+ = .*\n?)*)/m.exec(toml)?.[1];
  const file = body && /\bfile = "(ui\/[a-z0-9_-]+\.(?:svg|png))"/.exec(body)?.[1];
  if (!file) return null;
  const optical = body && /\boptical = ([\d.]+)/.exec(body)?.[1];
  return optical ? { file, optical: Number(optical) } : { file };
}

/**
 * `manifests` is each `plugins/<id>/taji-plugin.toml` by path, `files` each file's URL by its path beside them. A vendor
 * with two plugins (`robinhood-agentic`, `robinhood-web`) is one mark: the first, by id.
 */
export function providers(manifests: Record<string, string>, files: Record<string, string>): Provider[] {
  const vendors = new Set<string>();
  return Object.entries(manifests).sort(([a], [b]) => a.localeCompare(b)).flatMap(([path, toml]): Provider[] => {
    const id = path.split("/").at(-2)!, vendor = id.split("-")[0]!, mark = declaredMark(toml), name = /^name = "(.*)"$/m.exec(toml)?.[1];
    const src = mark && files[path.replace(/taji-plugin\.toml$/, mark.file)];
    if (!mark || !src || !name || !/^\[\[sources\]\]$/m.test(toml) || vendors.has(vendor)) return [];
    vendors.add(vendor);
    return [[name, mark.optical ? { src, optical: mark.optical } : { src }, /^group = "Brokerages"$/m.test(toml) ? "broker" : "data"]];
  });
}
