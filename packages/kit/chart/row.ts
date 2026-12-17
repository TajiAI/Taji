// The bar rows a chart pane holds.

/** One row of a pane's bars (`/ws/market`); `closed: false` is a bar still forming. */
export type Row = { t: number; o: number; h: number; l: number; c: number; v: number; closed?: boolean };
