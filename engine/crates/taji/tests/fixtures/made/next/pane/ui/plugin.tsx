import {
  Act, asOfIn, ask, ChevronDown, classOf, clockIn, compactNumber, decimalNumber, definePlugin, DelayedChip, draft, IconAct, INDICATIVE, itemOf, keep, keepPane, Logo, paneSetting,
  pickSymbol, providerName, read, RefreshCw, refusalLine, Refused, rereadChain, say, setChartSymbol, setting, SourceMark, STAGE_LOADING, TAJI, textOf, trackTerms, Unserved, Updown,
  useBars, useChain, useChainEach, useDisplayTz, useNode, usePaneShown, usePaneState, usePickedAccount, usePin, usePinnedNode, useProduct, useQuote, useQuotes, useRows, useScrollRegion,
  useStage, useTicksEach,
} from "@taji/plugin";
import type {
  Ask, BarRow, BarsQuery, ChainBody, ChainQuery, ChainRow, DayQuote, DraftVerb, Expiry, Pane, PaneProps, Picked, Plugin, Quote, RowsBody, Stage, Ticks, TickWords,
} from "@taji/plugin";
import { useState } from "react";
import { Parts } from "./parts";

const ITEM = itemOf("equity", "SIMA");
const BARS: BarsQuery = { item: ITEM, timeframe: "D", from: 1700000000, to: 1700086400 };
const NEAR: ChainQuery = { dte_to: 7, strikes: 5 };
const WORDS: TickWords = { ticks: 1 };
const SIZE = new URLSearchParams({ calc: "size = floor(usd(50000) * 1% / (price(450) - price(440)))" }).toString();
const WHY: Ask = { text: "Why is it moving?" };
const STAGED: DraftVerb = "stage";

function Reads({ place }: { place: string }) {
  const zone = useDisplayTz();
  const stage: Stage | null = useStage();
  const account: Picked = usePickedAccount("equity");
  const [day]: (DayQuote | undefined)[] = useQuotes([ITEM]);
  const quote: Quote = useQuote(ITEM, usePaneShown());
  const bars: BarRow[] | undefined = useBars(BARS).data;
  const rows: RowsBody | undefined = useRows("bars", `symbols=${ITEM}&timeframe=D`).data;
  const size: RowsBody | undefined = useRows("calc", SIZE).data;
  const product = useProduct<RowsBody>("quotes", `symbols=${ITEM}`);
  const node = useNode<{ display_tz?: string }, string | undefined>("ui", (ui) => ui.display_tz);
  const pin = usePin("quotes");
  const pinned = usePinnedNode<RowsBody>("quotes", pin(null));
  const chain: ChainBody | undefined = useChain(ITEM, NEAR).data;
  const first: ChainRow | undefined = useChainEach(ITEM, [NEAR])[0]?.data?.rows[0];
  const expiry: Expiry | undefined = chain?.expiries[0];
  const [ticks]: Ticks[] = useTicksEach("chains", ITEM, [WORDS]);
  const [n, setN] = usePaneState("n", 0);
  const [failed, setFailed] = useState<string | null>(null);
  const scroll = useScrollRegion("Reads");
  const caught = (error: unknown) => setFailed(error instanceof Refused ? refusalLine(error.status, error.body) : String(error));
  const at = asOfIn(zone)(BARS.from);
  return (
    <div {...scroll}>
      <Logo symbol={textOf(ITEM)} cls={classOf(ITEM)} size={16} />
      <p>{day?.last ?? "none"} {compactNumber(quote.bid)} {decimalNumber("1.50")} {at} {clockIn(zone)(BARS.to * 1000)}</p>
      <p>{bars?.length} {rows?.rows.length} {size?.rows.length} {product.data?.rows.length} {node.data} {pinned.pending} {first?.contract} {expiry?.dte} {ticks?.rows.length}</p>
      <p>{stage ?? STAGE_LOADING} {account?.alias} {n} {setting("made", 1)} {paneSetting("made", place, 1)} {trackTerms().track} {providerName("acme")} {INDICATIVE}</p>
      <Updown /><ChevronDown size={12} />
      <DelayedChip eid="made.delay" delay={{ provider: "acme", delay_s: 900 }} />
      <SourceMark eid="made.source" product="quotes" item={ITEM} by={[TAJI, "acme"]} />
      <Unserved label="Quotes" product="quotes" cls="equity" error={product.error} />
      <IconAct label="Read again" eid="made.again" icon={RefreshCw} onClick={() => void rereadChain(ITEM).then(() => read("ui")).catch(caught)} />
      <Act eid="made.keep" onClick={() => (setN(n + 1), keep("made", n), keepPane("made", place, n))}>Keep</Act>
      <Act eid="made.pick" onClick={() => void pickSymbol().then((item) => (item ? setChartSymbol(item) : say("Nothing picked")))}>Pick</Act>
      <Act eid="made.ask" onClick={() => void ask(WHY).then(say)}>Ask</Act>
      <Act eid="made.stage" onClick={() => account && void draft(account.id, STAGED, { symbol: ITEM, side: "buy", qty: "1" }).catch(caught)}>Stage</Act>
      {failed && <p>{failed}</p>}
    </div>
  );
}

const Body = ({ place }: PaneProps) => (
  <>
    <Reads place={place} />
    <Parts />
  </>
);
const BOARD: Pane = { kind: "madepane.board", label: "Made", Body };
const MADE: Plugin = { id: "madepane", panes: [BOARD] };

export default definePlugin(MADE);
