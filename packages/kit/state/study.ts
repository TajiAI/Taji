// A study as `GET /read/desk/<id>/studies/<sid>` serves it, and a table as `GET /read/desk/<id>/tables/<tid>` does, typed
// for the panes that draw them.
import type { components } from "@taji/wire";

type Schemas = components["schemas"];
export type StudyRun = Schemas["StudyRun"];
export type StudyCard = Schemas["Card"];
export type StudyRow = Schemas["Row"];
export type Paths = Schemas["Paths"];
export type Period = Schemas["Period"];
export type Gap = Schemas["Gap"];
export type Assumed = Schemas["Assumed"];
export type StoredTable = Schemas["Table"] & {
  /** How far a running table has read. */
  reading?: { done: number; of: number } | null;
};
export type Distribution = Schemas["Distribution"];
export type Near = Schemas["Near"];
export type SplitCard = Schemas["SplitCard"];
export type SplitRow = Schemas["SplitRow"];
export type Tally = Schemas["Tally"];
export type Edge = Schemas["Edge"];
export type Net = Schemas["Net"];
export type Spec = Schemas["Spec"];

/** The read a `taji.card` pane's props name for a study, `desk/<id>/studies/<sid>`; null for a card on none. */
export function studyNode(deskId: string | null | undefined, props: unknown): string | null {
  return deskId && props !== null && typeof props === "object" && "study" in props && typeof props.study === "string" ? `desk/${deskId}/studies/${props.study}` : null;
}

/** The read a `taji.table` pane's props name for a stored table, `desk/<id>/tables/<tid>`; null for a product's rows or none. */
export function storedTableNode(deskId: string | null | undefined, props: unknown): string | null {
  const source = props !== null && typeof props === "object" && "source" in props ? props.source : null;
  return deskId && source !== null && typeof source === "object" && "table" in source && typeof source.table === "string" ? `desk/${deskId}/tables/${source.table}` : null;
}
