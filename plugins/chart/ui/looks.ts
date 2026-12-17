// An indicator's look as the kernel streams it (`indicators.ts`): the legend's name and inputs, each plot's title and
// colour, the levels and the fills. The window computes none of it. A colour is "accent", "up", "down", "" (the palette
// slot) or a hex; the first three read the theme's tokens.
import type { CatalogRow } from "./Catalog";
import type { Dash, Fill, Indicator, Meta } from "./marks";

type Params = Record<string, unknown>;
export type Level = { title?: string; value: number; color: string; line?: Dash; visible: boolean };
/** What a binding's outputs share: its levels, its fills (each between two levels or two outputs, by index), and each output's title. */
export type Study = {
  levels?: Level[];
  fills: { between: Fill["between"]; title: string; colors: string[]; alpha: number; visible: boolean }[];
  outputs: string[];
};

/** A level whose colour names no token or hex: the default grey. */
const GREY = "#808080";

/** A binding as `chart/<pane>/indicators` lists it. */
export type Binding = { id: string; definition: { source: string; params?: Params | null } };

/** The legend's name and its inputs, the kernel's ("RSI", ["14", "close"]); `fallback` names a binding that sent none. */
export const titleOf = (meta: Pick<Meta, "name" | "legend"> | undefined, fallback = ""): { name: string; inputs: string[] } => ({
  name: meta?.name || fallback,
  inputs: (meta?.legend ?? []).map((part) => part.text),
});

/** What names each of `titleOf`'s inputs, for its legend tooltip: its param's key, null for fixed text. */
export const inputKeys = (meta: Pick<Meta, "legend"> | undefined): (string | null)[] => (meta?.legend ?? []).map((part) => part.key ?? null);

/** The panel words for an indicator: `RSI (14, close)`. */
export const panelTitle = ({ name, inputs }: { name: string; inputs: string[] }) => (inputs.length > 0 ? `${name} (${inputs.join(", ")})` : name);

/** The legend name of the catalog row `definition` names, else `fallback`. */
export const shortOf = (catalog: CatalogRow[], definition: string, fallback = definition) => catalog.find((row) => row.id === definition)?.indicator.short ?? fallback;

type Tokens = { accent: string; up: string; down: string };

/** A served colour word with "accent", "up" and "down" read off `tokens`; null for "" (the palette slot). */
export const tokenOf = (word: string | null | undefined, tokens: Tokens): string | null => (word === "accent" || word === "up" || word === "down" ? tokens[word] : word || null);

/** An output's look: its study, its place among the binding's outputs, and its colour, resolved. */
export type Look = { study: Study | undefined; output: number; color: string | null };

/**
 * Each entry of `indicators` (one per output) with its binding's study; `color` is the output's served one with "accent", "up"
 * and "down" read off `tokens`, else null (the palette slot).
 */
export function looksOf(indicators: Indicator[], tokens: Tokens): Look[] {
  const token = (one: string | null | undefined) => tokenOf(one, tokens);
  const seen = new Map<string, number>();
  const byId = new Map<string, Study>();
  return indicators.map((one) => {
    const output = seen.get(one.id) ?? 0;
    seen.set(one.id, output + 1);
    const { meta } = one;
    if (meta && !byId.has(one.id)) {
      byId.set(one.id, {
        ...(meta.levels.length > 0 && { levels: meta.levels.map(({ title, value, color, line, visible }) => ({ ...(title ? { title } : {}), value, color: token(color) ?? GREY, ...(line ? { line } : {}), visible: visible !== false })) }),
        fills: meta.fills.map(({ between, title, colors, alpha, visible }) => ({ between, title, colors: colors.map((color) => token(color) ?? GREY), alpha, visible: visible !== false })),
        outputs: indicators.filter((other) => other.id === one.id).map((other) => other.plot?.title ?? other.name),
      });
    }
    return { study: byId.get(one.id), output, color: token(one.plot?.color ?? one.color) };
  });
}
