// The device that seals and opens the vault, by name, and what its unbound slot guards against: words the page and the
// sheet both show. Its acts are the sheet's (`ui/src/sheet/vault.ts`).
import type { LinkNode } from "@taji/plugin";
import { onPhone } from "@taji/plugin/host";
import { Fingerprint, ScanFace, type LucideIcon } from "lucide-react";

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

/** The device's mark: Windows Hello's face, else Touch ID's finger. */
export const deviceIcon = (link: LinkNode | undefined): LucideIcon => (link?.vault?.device?.kind === "hello" ? ScanFace : Fingerprint);

/** The machine the vault lives on, as its owner calls it: the device's kind says it, else the platform. */
export const devicePlace = (link: LinkNode | undefined): string => {
  if (onPhone()) return "your device";
  const kind = link?.vault?.device?.kind;
  const platform = (navigator as { userAgentData?: { platform: string } }).userAgentData?.platform ?? navigator.platform;
  if (kind === "touchid" || (!kind && /Mac/i.test(platform))) return "this Mac";
  return kind === "hello" || /Win/i.test(platform) ? "this PC" : "this computer";
};
