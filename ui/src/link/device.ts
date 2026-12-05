// The device that seals and opens the vault, by name, and what its unbound slot guards against: words the page and the
// sheet both show. Its acts are the sheet's (`ui/src/sheet/vault.ts`).
import type { LinkNode } from "@taji/plugin";
import { onPhone } from "@taji/plugin/host";

const NAMES: Record<string, string> = { touchid: "Touch ID", hello: "Windows Hello" };

/** The device that can seal and open the vault here, by name; null where none can, and on a phone, where nobody is at it. */
export const deviceName = (link: LinkNode | undefined): string | null => {
  if (onPhone()) return null;
  const kind = link?.vault?.device?.kind;
  return kind ? (NAMES[kind] ?? null) : null;
};

/** What an unbound device slot guards against, shown wherever the device is offered to seal or turn on. */
export const deviceNote = (link: LinkNode | undefined): string | null => {
  const device = deviceName(link);
  return device && link?.vault?.device?.bound === false
    ? `On this build, ${device} guards against someone else using this device or a copied disk, not against other software running as you.`
    : null;
};
