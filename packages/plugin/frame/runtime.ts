// The frame runtime's boot (`boot.js`, `ui/vite.config.ts` `runtimeBuild`): a written pane's module document names the
// pane's module on `#root`'s `data-module`; `frame` connects the port, then imports it.
import { frame } from "./boot";

void frame(() => import(/* @vite-ignore */ document.getElementById("root")!.dataset.module!));
