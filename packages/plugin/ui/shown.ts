import { createContext, useContext } from "react";

/** False while a page draws over the stage: a `keep` pane stays mounted there, hidden and inert. */
export const PaneShown = createContext(true);

/** Whether this pane is on screen; a `keep` pane draws nothing while it is not. */
export const usePaneShown = (): boolean => useContext(PaneShown);
