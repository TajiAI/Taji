// The Screener as a framed plugin, on the frame-safe entry alone (the frame build leaves `window` and `host` unresolvable).
import "@taji/kit/fonts.css";
import "@taji/kit/tokens.css";
import "@taji/kit/base.css";
import "@taji/kit/warm.css";
import "@taji/kit/frame.css";
import { definePlugin } from "@taji/plugin";
import { frame } from "@taji/plugin/frame/boot";
import Screener from "../../../plugins/screener/ui/Screener";

frame(definePlugin({ id: "screener", panes: [{ kind: "screener", label: "Screener", Icon: () => <i />, Body: Screener }] }));
