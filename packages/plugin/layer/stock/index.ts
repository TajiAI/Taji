// The stock builders by the `renderer` a manifest names. A new stock renderer is one file here and one line.
import type { Builder } from "../index";
import { bubbles } from "./bubbles";
import { footprint } from "./footprint";
import { heatmap } from "./heatmap";
import { levels } from "./levels";
import { profile } from "./profile";

export const STOCK: Record<string, Builder> = {
  "taji.levels": levels,
  "taji.profile": profile,
  "taji.heatmap": heatmap,
  "taji.bubbles": bubbles,
  "taji.footprint": footprint,
};
export { entry, lut, type Ramp, type Scale } from "./ramp";
