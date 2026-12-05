// The pane's Strategy builder: the home ("Create your own strategy"), the presets, and the draft
// editor. The strategy is the kernel draft of the book's option account: a preset stages its legs with
// `draft/stage`, the editor edits them with `draft/edit`, Cancel clears them. Nothing here places an order and nothing
// is saved: Create strategy, Rename and the snapshot are disabled, saying so. Every draft write waits on the stage (null
// stage: disabled, saying so) and on an option account.
import { useEffect, useState } from "react";
import { textOf } from "@taji/kit/state/item";
import { useNode } from "@taji/plugin";
import type { DraftNode } from "@taji/kit/trade/ticket";
import BuilderEditor from "./BuilderEditor";
import BuilderPresets, { INTRO, type PresetsAnswer } from "./BuilderPresets";
import { DESCRIPTIONS, useDraftDoor } from "./door";
import { draftLegs } from "./legs";
import "./strategy.css";
import Act from "@taji/kit/ui/Act";

type Page = "home" | "presets" | "editor";

/** The presets' read on `underlying`, an item: none on no underlying, which the route refuses. */
export const presetsPath = (underlying: string) => (underlying ? `options/presets?symbols=${encodeURIComponent(underlying)}` : null);

export default function Builder({ chart, underlying: item, onUnderlying }: { chart: string | null; underlying: string; onUnderlying: (item: string) => void }) {
  const underlying = textOf(item);
  const door = useDraftDoor();
  const draft = useNode<DraftNode | null>(door.account ? `trading/${door.account}/draft` : null).data;
  const legs = draftLegs(draft, underlying);
  const [page, setPage] = useState<Page>(() => (legs.length ? "editor" : "home"));
  // The draft read lands after the first render: a held spread opens the editor.
  const held = legs.length > 0;
  useEffect(() => {
    if (held && page === "home") setPage("editor");
  }, [held]);
  const [from, setFrom] = useState<Page>("home");
  const [named, setNamed] = useState<{ id: string; name: string } | null>(null);
  const presets = useNode<PresetsAnswer>(page === "presets" ? presetsPath(item) : null);

  const open = (to: Page, came: Page) => {
    setFrom(came);
    setPage(to);
  };

  return (
    <div className="ob" data-eid="options.builder">
      {page === "home" && (
        <div className="ob-home" data-eid="options.builder.home">
          <h3 className="ob-home-t">Create your own strategy</h3>
          <p className="ob-home-l">{INTRO}</p>
          <Act variant="safe" eid="options.builder.create" onClick={() => open("presets", "home")}>
            Create strategy
          </Act>
        </div>
      )}
      {page === "presets" && (
        <BuilderPresets
          chart={chart}
          underlying={item}
          read={presets}
          door={door}
          onBack={() => open("home", "home")}
          onUnderlying={onUnderlying}
          onScratch={() => (setNamed({ id: "scratch", name: `${underlying} strategy` }), open("editor", "presets"))}
          onStaged={(id, name) => (setNamed({ id, name }), open("editor", "presets"))}
        />
      )}
      {page === "editor" && (
        <BuilderEditor
          underlying={item}
          legs={legs}
          draft={draft ?? null}
          door={door}
          name={named?.name ?? `${underlying} strategy`}
          description={DESCRIPTIONS[named?.id ?? (legs.length ? "" : "scratch")] ?? null}
          onBack={() => open(from === "presets" ? "presets" : "home", "home")}
          onCancelled={() => (setNamed(null), open("home", "home"))}
        />
      )}
    </div>
  );
}
