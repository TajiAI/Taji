// The landing film's layer over the stock window (`main.ts` mounts it on every `site-*` scene): the quiet
// skin, and the parts one `FilmState` draws. `window.__film(patch)` merges a patch and re-renders; the scene's `film` is
// the first call. The hand, the working card and its spotlight follow the scene's agent chat, as the product's do.
import { createRoot } from "react-dom/client";
import Island from "./Island";
import { type FilmState, merge } from "./state";
import "../site.css";
import "./film.css";

type Mock = { __film: (patch: FilmState) => void };

function Film({ state }: { state: FilmState }) {
  return <Island state={state} />;
}

/** The layer drawn from `film`. */
export function mount(film: FilmState) {
  document.documentElement.dataset.film = "";
  const host = document.createElement("div");
  host.className = "film-layer";
  document.body.append(host);
  const root = createRoot(host);
  let state: FilmState = {};
  const mock = window as unknown as Mock;
  mock.__film = (patch) => {
    state = merge(state, patch);
    root.render(<Film state={state} />);
  };
  mock.__film(film);
}
