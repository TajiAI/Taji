// The island: the agent's composer as one glass shape floating just above the orb; the turn's progress, answer and
// proposal are the product's working card, takeaway and proposal card (`src/agent/takeaway/`).
import { useLayoutEffect, useRef, useState } from "react";
import type * as Film from "./state";
import "./island.css";

export type Mode = "input" | "none";

export function modeOf(state: Film.FilmState): Mode {
  return state.composer ? "input" : "none";
}

function Input({ composer }: { composer: Film.Composer }) {
  return (
    <>
      {composer.shots && (
        <div className="isl-thumbs">
          {composer.shots.map((shot) => (
            <img key={shot.name} src={shot.src} alt={shot.name} />
          ))}
        </div>
      )}
      <div className="isl-field">
        {composer.text ? (
          <span>
            {composer.text}
            <i className="isl-caret" />
          </span>
        ) : (
          <span className="isl-ph">Message Claude…</span>
        )}
        <span className="isl-send" data-eid="film.send">
          <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
            <path d="M8 13V3M3.5 7.5L8 3l4.5 4.5" />
          </svg>
        </span>
      </div>
    </>
  );
}

export default function Island({ state }: { state: Film.FilmState }) {
  const mode = modeOf(state);
  const layer = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState<[number, number] | null>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new `mode` mounts a new layer, which `layer` then holds
  useLayoutEffect(() => {
    const el = layer.current;
    if (!el) return setSize(null);
    const observer = new ResizeObserver(() => setSize([el.offsetWidth, el.offsetHeight]));
    observer.observe(el);
    return () => observer.disconnect();
  }, [mode]);
  return (
    <div className="isl-at">
      <section
        className="film-island"
        aria-label="Composer"
        data-eid="film.island"
        data-mode={mode}
        aria-hidden={mode === "none" || undefined}
        style={size ? { width: size[0], height: size[1], borderRadius: Math.min(26, size[1] / 2) } : undefined}
      >
        {mode !== "none" && (
          <div key={mode} ref={layer} className={`isl-layer isl-${mode}`}>
            <Input composer={state.composer!} />
          </div>
        )}
      </section>
    </div>
  );
}
