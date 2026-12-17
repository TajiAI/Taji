// The watchlist: its panes (the Watchlist, Details and news on its picked row, the Notes).
import { Info, NotebookPen } from "lucide-react";
import { definePlugin } from "@taji/plugin";
import * as G from "@taji/kit/shell/tbglyphs";
import { lucide } from "@taji/kit/ui/lucide";
import Notes from "./Notes";
import { DetailsPane } from "./Details";
import Preview, { DetailsPreview, NotesPreview } from "./Preview";
import { openNotes } from "./SymbolNotes";
import Watchlist from "./Watchlist";

export default definePlugin({
  id: "watchlist",
  panes: [
    { kind: "watchlist", label: "Watchlist", Icon: G.Watchlist, Preview, link: true, Body: Watchlist },
    { kind: "details", label: "Details and news", Icon: lucide(Info), Preview: DetailsPreview, link: true, Body: DetailsPane },
    { kind: "notes", label: "Notes", Icon: lucide(NotebookPen), Preview: NotesPreview, Body: Notes },
  ],
  commands: { "watchlist.openNotes@1": openNotes },
});
