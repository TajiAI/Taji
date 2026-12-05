// What the window's shell lets a plugin do from its own components: show a pane of a kind, switch the window's view, the
// link sheet, the vault unlock, and the two services any realm reaches (`ui/host.ts`'s `pickSymbol` and `say`, whose slots are held there).
// `Frame` binds `openPane` and `openView`, `Shell` the rest (`host.ts`'s `bindShell`); unbound, each does nothing.
import type { Form } from "@taji/kit/link/forms";
import type { View } from "../plugin";
import { bound, type Shell } from "./host";

/** Binds the acts it names; the returned function unbinds those alone. */
export function bindShell(shell: Partial<Shell>): () => void {
  Object.assign(bound, shell);
  return () => {
    for (const name of Object.keys(shell) as (keyof Shell)[]) delete bound[name];
  };
}

/** A pane of `kind` in view: a placed one focused, else opened as the popup (`ui/src/shell/layout.ts` `showKind`). */
export const openPane = (kind: string): void => bound.openPane?.(kind);
/** The window's view: Connections, a page. */
export const openView = (view: View): void => bound.openView?.(view);
export const openLink = (form: Form, target?: string): void => bound.openLink?.(form, target);
export const unlockAgain = (): void => bound.unlockAgain?.();
