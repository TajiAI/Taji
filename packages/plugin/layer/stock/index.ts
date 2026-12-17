// The stock builders by the `renderer` a manifest names. A new stock renderer is one file here and one line.
import type { Builder } from "../index";
import { bubbles } from "./bubbles";
import { columns } from "./columns";
import { footprint } from "./footprint";
import { heatmap } from "./heatmap";
import { levels } from "./levels";
import { marks } from "./marks";
import { profile } from "./profile";
import { stats } from "./stats";
import { volumeProfile } from "./volume_profile";

export const STOCK: Record<string, Builder> = {
  "taji.levels": levels,
  "taji.columns": columns,
  "taji.profile": profile,
  "taji.heatmap": heatmap,
  "taji.bubbles": bubbles,
  "taji.footprint": footprint,
  "taji.volume_profile": volumeProfile,
  "taji.stats": stats,
  "taji.marks": marks,
};
export { entry, gradient, HATCH_ALPHA, lut, type Ramp, type Scale } from "./ramp";
