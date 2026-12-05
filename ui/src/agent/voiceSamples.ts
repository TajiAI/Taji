// Each voice's sample clips, `voices/<provider>/<voice id>_<n>.mp3`, known at build time: no route, wire field or probe.

/** `voiceId`'s clips under `provider`, by `n`; none for a voice with no clips. */
export function samples(provider: string, voiceId: string): string[] {
  // Globbed where asked, not at import: Bun's tests have no `import.meta.glob`, and every Connections test imports this.
  const files = import.meta.glob<string>("./voices/*/*.mp3", { eager: true, query: "?url", import: "default" });
  return Object.entries(files)
    .map(([path, url]) => ({ url, name: /^\.\/voices\/([^/]+)\/(.+)_(\d+)\.mp3$/.exec(path) }))
    .filter(({ name }) => name?.[1] === provider && name[2] === voiceId)
    .sort((a, b) => Number(a.name![3]) - Number(b.name![3]))
    .map(({ url }) => url);
}
