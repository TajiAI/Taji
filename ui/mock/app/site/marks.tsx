// The marks of providers with no plugin yet, film-only until each moves to `plugins/<id>/ui/mark.*` with its plugin (P10).
import { setBrokerageMarks } from "@taji/kit/book/AccountFace";
import { MARKS } from "../../../src/marks";
import unusualWhales from "./marks/unusual-whales.png";

/** By wire key. */
const OWN: Record<string, { src: string; height: number }> = { "unusual-whales": { src: unusualWhales, height: 20 } };

/** Every provider's mark, these among them, for the stock parts (the link sheet, Flow's Link provider, the reads sheet's From). */
export const markProviders = () => setBrokerageMarks({ ...MARKS, ...OWN });
