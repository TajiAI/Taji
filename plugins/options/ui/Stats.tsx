// The built-in's strip for the underlying (`strip.tsx`): one `statistics` read, unranged, each stat from the best-ranked
// linked provider holding it; it is asked only while the catalog's `statistics` row is ready on the underlying's class,
// else the strip is the kernel's sentence for it with its Link to the link sheet.
import { classOf } from "@taji/kit/state/item";
import { linkForm, readyOn, turnedOff, type Readiness, type SourceCoverage } from "@taji/kit/connections/readiness";
import { refusalLine } from "@taji/kit/trade/refusal";
import { Refused, useDisplayTz, useNode, useProduct, type LinkNode } from "@taji/plugin";
import { openLink, openView } from "@taji/plugin/window";
import { Strip, type StatRead } from "./strip";

/** The strip for `underlying`, an item: the kernel's read, the catalog's readiness for it and the coverage its tips name. */
export default function Stats({ underlying }: { underlying: string }) {
  const cls = classOf(underlying);
  const coverage = useNode<{ data: SourceCoverage[] }>("data/coverage").data;
  const link = useNode<LinkNode>("link").data;
  const forms = useNode<{ forms: { plugin: string; form: string }[] }>("link/forms").data?.forms;
  const zone = useDisplayTz();
  const off = turnedOff(link);
  const sources = (coverage?.data ?? []).filter((row) => row.class === cls).map((row) => ({ provider: row.provider, fills: row.fills?.statistics ?? [] }));
  const row = useNode<{ readiness: Readiness }>("catalog/product/statistics").data;
  const ready = readyOn(row?.readiness, cls);
  const served = ready?.state === "ready";
  const read = useProduct<StatRead>("statistics", served ? `symbols=${encodeURIComponent(underlying)}` : null);
  if (read.error)
    return (
      <p className="oxs oxs-need" data-eid="options.stats.refused">
        {read.error instanceof Refused ? refusalLine(read.error.status, read.error.body) : read.error.message}
      </p>
    );
  const onLink = (provider: string) => {
    const form = linkForm(provider, off, forms);
    if (form) openLink(form);
    else openView("connections");
  };
  return <Strip read={served ? (read.data ?? null) : null} ready={ready} sources={sources} zone={zone} now={Date.now()} onLink={onLink} />;
}
