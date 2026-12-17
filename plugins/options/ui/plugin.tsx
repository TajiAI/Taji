// The Option chain pane, and its head's act asking your agent to fork it (a fork is written by the agent, which edits it).
import { ChartNoAxesCombined, GitFork } from "lucide-react";
import { lazy } from "react";
import { ask, definePlugin, say } from "@taji/plugin";
import { useCompact } from "@taji/kit/shell/compact";
import { lucide } from "@taji/kit/ui/lucide";
import IconAct from "@taji/kit/ui/IconAct";

// Loaded when first shown: the window's first load stays without them.
const Options = lazy(() => import("./Options"));
const Preview = lazy(() => import("./Preview"));

/** "Fork with your agent": drafts the request in the composer; not on the phone, where no written pane is served. */
function Tools() {
  if (useCompact() !== null) return null;
  const fork = async () => {
    if ((await ask({ text: "Fork the option chain into a pane of my own and " })) === "none") say("Open the Agent panel to ask.");
  };
  return <IconAct label="Fork with your agent" eid="options.fork" icon={GitFork} onClick={() => void fork()} />;
}

export default definePlugin({ id: "options", panes: [{ kind: "chain", label: "Option chain", Icon: lucide(ChartNoAxesCombined), Preview, size: { min: { w: 480, h: 200 } }, link: true, Body: Options, Tools }] });
