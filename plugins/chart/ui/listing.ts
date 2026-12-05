// A symbol's description and exchange as the legend titles it, off the serving provider's exact `get/search` row.
import { named } from "@taji/kit/link/forms";
import { textOf } from "@taji/kit/state/item";
import { useProduct, searchQuery } from "@taji/plugin";

/** The exchange words where a provider's code differs: NYSE Arca lists as AMEX, Cboe BZX as CBOE. */
const EXCHANGES: Record<string, string> = { ARCA: "AMEX", NYSEARCA: "AMEX", BATS: "CBOE" };

export type Listing = { description: string | null; exchange: string | null };

/** A bars `source` naming a provider, else null (the store's, a parquet load's or Taji's synthetic bars). */
export const served = (source: string | null | undefined): string | null => (source && source !== "store" && named(source) !== source ? source : null);

type Found = { rows?: { item?: string | null; name?: string | null; exchange?: string | null }[] };

/** `item` is the pane's, matched to the row's `item`. `provider` is the one serving the bars: its own row wins, since an unscoped search leads with the store's, named off the corpus. */
export function useListing(item: string | null, cls: string, provider: string | null = null): Listing {
  const text = item === null ? null : textOf(item);
  const own = useProduct<Found>("search", text && provider ? `${searchQuery(text, cls)}&provider=${provider}` : null).data?.rows?.find((one) => one.item === item);
  const any = useProduct<Found>("search", text ? searchQuery(text, cls) : null).data?.rows?.find((one) => one.item === item);
  const row = own ?? any;
  const exchange = row?.exchange?.toUpperCase() ?? null;
  return { description: row?.name || null, exchange: exchange && (EXCHANGES[exchange] ?? exchange) };
}
