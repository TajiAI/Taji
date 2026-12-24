import { Chart, stepped, treemap } from "@taji/plugin/chart";
import type { PlotTokens, Units } from "@taji/plugin/chart";
import {
  ArrowDown, ArrowUp, AskAgent, axisTicks, Calendar, Camera, Candles, Card, Check, ChevronLeft, ChevronRight, Choice, CircleHelp, Dialog, Do, DraftOrder, Dropdown, Each, enter, Eye, EyeOff,
  Figure, Float, Grid, Histogram, Info, Levels, LevelTable, Lines, Listing, Live, Maximize2, Menu, Minus, NOT_YET, NumberInput, occOption, Payoff, Pencil, percent, Plus, Popover, printed,
  Profile, RotateCcw, runs, Said, Section, Segmented, Settings, Show, Slider, SlidersHorizontal, Smile, sortLine, spell, Stack, Stat, surfacePath, Switch, SymbolInput, TabBar, Table, Tabs,
  TakeawayRow, Tick, Trash2, useSaid, useScoped, Words, X,
} from "@taji/plugin/kit";
import type {
  Atm, Binding, CardProps, Column, Columns, DraftNode, Format, GridProps, KernelInstrument, Meta, Net, NumberInputProps, Option, SaidValue, SectionProps, SegmentedOption, SliderProps,
  Sort, Source, SpreadLeg, StackProps, StatProps, SurfaceAnswer, TabItem, TakeawayRowProps, Tone, VolumeRow,
} from "@taji/plugin/kit";
import { useState } from "react";

type Row = { name: string; size: number; move: number };

const SIMA = { symbols: "equity:SIMA" };
const QUOTES: Source = { product: "quotes", words: SIMA };
const BARS: Source = { product: "bars", words: { ...SIMA, timeframe: "D" } };
const LAST: Binding = { ...QUOTES, column: "last" };
const CLOSE: Column = { column: "close", label: "Close", format: "price" };
const PERCENT: Format = "percent";
const UP: Tone = "up";
const WORDS: Option<string>[] = [{ value: "a", label: "A" }, { value: "b", label: "B" }];
const SIDES: SegmentedOption[] = [{ value: "a", label: "A" }, { value: "b", label: "B" }];
const TABS: TabItem[] = [{ value: "a", name: "A", eid: "made.a" }];
const RIGHT: Meta = { n: true };
const COLUMNS: Columns<Row> = [
  { id: "name", header: "Name", cell: ({ row }) => row.original.name },
  { id: "size", header: "Size", cell: ({ row }) => row.original.size, accessorFn: (row) => row.size, meta: RIGHT },
];
const ROWS: Row[] = [{ name: "One", size: 2, move: 1 }, { name: "Two", size: 1, move: -1 }];
const UNITS: Units<Row> = { size: "shares", move: { unit: "percent", signed: true } };
const PLOTTED = { length: 2, name: ["One", "Two"], size: Float64Array.of(2, 1), move: Float64Array.of(1, -1) };

const STACK: StackProps = { row: true, gap: "s" };
const GRID: GridProps = { min: 120, columns: 3 };
const CARD: CardProps = { title: "Made", aside: "aside" };
const SECTION: SectionProps = { title: "Parts" };
const STAT: StatProps = { label: "Size", value: "2", unit: "sh", delta: "-1", source: "acme", asOf: "10:00" };
const DAYS: SliderProps = { label: "Days", min: 0, max: 90, unit: "days", eid: "made.days" };
const SHARES: NumberInputProps = { label: "Shares", value: 5, min: 1, eid: "made.shares" };
const ROW: TakeawayRowProps = { row: "made" };

const OPTION: KernelInstrument = { Option: { root: "SIMA", expiry: "2027-01-15", strike: "100", right: "Call" } };
const LEG: SpreadLeg = { instrument: "option:SIMA270115C00100000", side: "Buy", ratio: 1 };
const NET: Net = { Debit: "1.50" };
const DRAFT: DraftNode = {
  symbol: "equity:SIMA", rev: "1", price: "1.50", spot: "100", qty: "1", side: "buy", order_type: "limit", trail: null, pairs: [], risk_budget: null, notional: null, tif: "day",
  session: "regular", legs: [LEG], net: NET,
};
const ATM: Atm = { expiry: "2027-01-15", root: "SIMA", dte: 30, iv: "0.32" };
const VOLUME: VolumeRow = { expiry: "2027-01-15", root: "SIMA", strike: "100", calls: 3, puts: null };
const SURFACE: SurfaceAnswer = { underlying: "equity:SIMA", provider: "acme", feed: null, spot: "100", smiles: [], atm: [ATM], tenors: [], volume: [VOLUME] };

function Drawn() {
  const colour = (v: number, tokens: PlotTokens) => stepped(v, 1, tokens);
  return (
    <>
      <Chart<Row>
        label="Bars" rows={PLOTTED} units={UNITS} tip={["name", "size"]}
        shapes={({ w, h }, tokens) => ({
          rects: { x0: Float64Array.of(0, w / 2), x1: Float64Array.of(w / 2, w), y0: Float64Array.of(0, 0), y1: Float64Array.of(h, h), rgba: Uint32Array.of(colour(1, tokens), colour(-1, tokens)), row: Uint32Array.of(0, 1) },
          note: "made",
        })}
      />
      <Chart<Row> label="Map" rows={PLOTTED} shapes={(size, tokens) => treemap<Row>(PLOTTED, { size: "size", colour: "move", step: 1 }, size, tokens)} />
    </>
  );
}

function Controls() {
  const [word, setWord] = useState("a");
  const [on, setOn] = useState(true);
  const [days, setDays] = useScoped("made", 30);
  const [said, note]: readonly [SaidValue | null, (text: string | null) => void] = useSaid("Ready");
  const [open, setOpen] = useState(false);
  return (
    <Stack {...STACK}>
      <Dropdown label="Word" value={word} options={WORDS} onValueChange={setWord} />
      <Segmented aria-label="Side" options={SIDES} value={word} onValueChange={setWord} />
      <Choice label="Word" options={[{ value: "a", label: "A" }]} value={word} onChange={setWord} />
      <Switch label="On" eid="made.on" on={on} onValueChange={setOn} />
      <Slider {...DAYS} value={days} onCommit={setDays} />
      <NumberInput {...SHARES} onCommit={(n) => note(String(n))} />
      <SymbolInput label="Symbol" value="equity:SIMA" onValueChange={note} eid="made.symbol" />
      <Said said={said} role="status" />
      <input aria-label="Made" onKeyDown={(event) => enter(event) && note("Entered")} />
      <Do eid="made.do" note="Opens" onClick={() => setOpen(true)}>Open</Do>
      <Show symbol="equity:SIMA" />
      <AskAgent text="Why is it moving?" row={{ last: "100" }} />
      <DraftOrder symbol="equity:SIMA" side="buy" qty="1" price="1.50" />
      <Tabs.Root value="a"><TabBar tabs={TABS} value="a" label="Made" eid="made.tabs" /></Tabs.Root>
      <Dialog.Root open={open} onOpenChange={setOpen}>
        <Dialog.Portal><Dialog.Popup render={(props) => <Float {...props} />}><Dialog.Title>Made</Dialog.Title><Dialog.Close>Close</Dialog.Close></Dialog.Popup></Dialog.Portal>
      </Dialog.Root>
      <Menu.Root>
        <Menu.Trigger>Menu</Menu.Trigger>
        <Menu.Portal><Menu.Positioner><Menu.Popup><Menu.Item onClick={() => note("Picked")}>Pick</Menu.Item></Menu.Popup></Menu.Positioner></Menu.Portal>
      </Menu.Root>
      <Popover.Root>
        <Popover.Trigger>More</Popover.Trigger>
        <Popover.Portal><Popover.Positioner><Popover.Popup>Made</Popover.Popup></Popover.Positioner></Popover.Portal>
      </Popover.Root>
    </Stack>
  );
}

export function Parts() {
  const [sort, setSort] = useState<Sort | null>({ id: "size", dir: -1 });
  return (
    <Section {...SECTION}>
      <Grid {...GRID}>
        <Card {...CARD}><Stat {...STAT} /><Tick value={2}>2</Tick></Card>
        <Figure label="Last" value={LAST} format="price" delta={{ ...QUOTES, column: "change_pct" }} deltaFormat={PERCENT} />
        <Live value={LAST} format="price" />
      </Grid>
      <Controls />
      <Each of={QUOTES}>{(row) => <Live value={{ row, column: "last" }} />}</Each>
      <Listing of={BARS} columns={[CLOSE]} />
      <Lines of={BARS} columns={[CLOSE]} />
      <Histogram of={BARS} column="volume" />
      <Candles of={BARS} levels={[{ label: "Last", tone: UP, value: LAST }]} />
      <Words text="SIMA last traded at {last}." figures={{ last: { value: LAST, format: "price" } }} />
      <Profile of={{ product: "made.strikes", words: SIMA }} columns={["puts", "calls"]} />
      <Levels price={LAST} levels={[{ label: "Wall", tone: UP, value: { product: "made.walls", words: SIMA, column: "wall" } }]} />
      <LevelTable last={100} item="equity:SIMA" rows={[{ label: "Wall", tone: UP, price: 110 }]} />
      <Payoff of={{ product: "options/payoff", words: SIMA }} />
      <Smile of={{ product: "options/surface", words: SIMA }} />
      <Table columns={COLUMNS} rows={ROWS} rowKey={(row) => row.name} empty="None" label="Made" sort={sort} onSort={setSort} />
      <TakeawayRow {...ROW}>{sortLine("Size", "descending")}</TakeawayRow>
      <p>
        {NOT_YET} {percent(1.5)} {printed("1.5", "price", "UTC", { item: "equity:SIMA" })} {axisTicks(0, 10, 5).join()} {spell(OPTION)} {occOption("SIMA270115C00100000")?.short}
        {surfacePath(SURFACE.underlying)} {runs([1, null, 2]).length} {DRAFT.legs?.length}
      </p>
      <Drawn />
      <ArrowDown /><ArrowUp /><Calendar /><Camera /><Check /><ChevronLeft /><ChevronRight /><CircleHelp /><Eye /><EyeOff /><Info /><Maximize2 /><Minus /><Pencil /><Plus /><RotateCcw />
      <Settings /><SlidersHorizontal /><Trash2 /><X />
    </Section>
  );
}
