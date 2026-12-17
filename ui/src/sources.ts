// The window's source trees, for the tests that scan every source file: `ui/src`, then the kit's root, `@taji/plugin`'s
// and the plugins'.
// A file is named with forward slashes on every OS, and no `node_modules` is entered: a package's links lead back
// into the trees above; nor a `target`: a plugin's build output, which a heavy test leaves.
import { readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

/** `file` with forward slashes: a Windows path's `\` leaves no name a test compares or a rule matches. */
export const toPosix = (file: string) => file.replaceAll("\\", "/");

/** Every file under `root`/`at`, named from `root`. */
export function walk(root: string, at = ""): string[] {
  return readdirSync(join(root, at), { withFileTypes: true }).flatMap((entry) => (["node_modules", "target"].includes(entry.name) ? [] : entry.isDirectory() ? walk(root, `${at}${entry.name}/`) : [`${at}${entry.name}`]));
}

export function sources(): [root: string, file: string][] {
  const roots = [fileURLToPath(new URL(".", import.meta.url)), ...["@taji/kit", "@taji/plugin"].map((pkg) => dirname(fileURLToPath(import.meta.resolve(`${pkg}/package.json`)))), fileURLToPath(new URL("../../plugins", import.meta.url))];
  return roots.flatMap((root) =>
    walk(root)
      .sort()
      .map((file): [string, string] => [root, file]),
  );
}
