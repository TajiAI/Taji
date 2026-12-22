// The seal, one flow for the first run's step and the sheet: the backup password is made and shown here, and only "I saved
// it" seals the vault under it, so a view gone before then leaves the vault unsealed and its step standing.
import { useState } from "react";
import type { LinkNode } from "@taji/plugin";
import { useSaid } from "@taji/kit/ui/Said";
import { deviceName } from "../link/device";
import { vaultCopy } from "../link/forms";
import { generatePassword, seal } from "./vault";

export function useSeal(link: LinkNode | undefined) {
  const [password, setPassword] = useState<string | null>(null);
  const [phase, setPhase] = useState<"shown" | "posting" | "taken">("shown");
  const [said, say] = useSaid();
  // The device could not ask: the next seal goes by the password alone.
  const [bare, setBare] = useState(false);
  const device = bare ? null : deviceName(link);
  return {
    /** The device the seal asks first, null for the password alone. */
    device,
    /** The password shown, null before `show`. */
    password,
    show: () => setPassword(generatePassword()),
    hide: () => {
      setPassword(null);
      setPhase("shown");
    },
    /** "I saved it": whether the vault is sealed, by this press or already under another password the last one said. */
    save: async (): Promise<boolean> => {
      if (phase === "taken") return true;
      setPhase("posting");
      say(null);
      const got = await seal(password!, device);
      if (got === "ok") return true;
      if (got.bare) setBare(true);
      setPhase(got.taken ? "taken" : "shown");
      say(got.said);
      return false;
    },
    /** What `Saved` draws of it. */
    shown: { busy: phase === "posting", said, act: phase === "posting" ? vaultCopy(link).mint.busy : phase === "taken" ? "Continue" : undefined },
  };
}
