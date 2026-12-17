// The film layer's one declarative state (`index.tsx` renders it). Each part's props are shaped like the wire data it
// becomes once a real Taji feature; when a part appears is the driver's call (`window.__film`), never the part's.
/** Where a part points. A pane (or a spot at a fraction of its box) is a product concept; an element by data-eid anywhere on the page is film-only. */
export type Anchor = { pane: number; at?: [number, number] } | { eid: string; at?: [number, number] };
/** The ask being typed: what is typed so far, and the screens attached. */
export type Composer = { text: string; shots?: { name: string; src: string }[] };
export type FilmState = {
  composer?: Composer | null;
};

/** `patch` over `state`, per top-level key: a key present replaces, `null` clears. */
export const merge = (state: FilmState, patch: FilmState): FilmState => ({ ...state, ...patch });
