// Holds plugin.d.ts, chart.d.ts and kit.d.ts to the real exports: tsc fails here when a declared name is gone from the real module or the real export is not assignable to the declared one.
import type * as R from "../index";
import type * as RC from "../chart";
import type * as D from "./plugin.d.ts";
import type * as DC from "./chart.d.ts";
import type * as RK from "../kit";
import type * as DK from "./kit.d.ts";

type Is<Real extends Declared, Declared> = Real;
type None<K extends never> = K;
type Every<T extends Record<keyof T, true>> = T;
/** Per declared value: whether the real export of that name is assignable to it, so a value added to a declaration is checked without a line here. */
type Assignable<Real, Declared, Skip extends PropertyKey = never> = { [K in Exclude<keyof Declared, Skip>]: K extends keyof Real ? (Real[K] extends Declared[K] ? true : false) : false };

// Every declared value is a real export, the five held by name included.
type Named = [None<Exclude<keyof typeof D, keyof typeof R>>, None<Exclude<keyof typeof DC, keyof typeof RC>>, None<Exclude<keyof typeof DK, keyof typeof RK>>];

// Every value `@taji/plugin/kit` exports is declared, so `Values` holds each new one with no line here.
type Whole = None<Exclude<keyof typeof RK, keyof typeof DK>>;

/** A real prop the declaration leaves out: `Assignable` passes it, and a pane that takes it from the guide does not compile. */
type PropsOf<F> = F extends (p: infer P) => unknown ? P : never;
type Undeclared<K extends keyof typeof RK & keyof typeof DK> = Exclude<keyof PropsOf<(typeof RK)[K]>, keyof PropsOf<(typeof DK)[K]>>;
// `deltaTip` is a sum's formula, which `Figure` alone fills.
type Parts = None<Undeclared<"Stack" | "Grid" | "Card" | "Section" | "Slider" | "NumberInput" | "Tick" | "TakeawayRow"> | Exclude<Undeclared<"Stat">, "deltaTip">>;

// Held by name alone: the declared signature differs from the real one on purpose.
type ByName = [typeof R.definePlugin, typeof R.useProduct, typeof R.useRows, typeof R.useNode, typeof R.read];
type ByNameKeys = { definePlugin: 0; useProduct: 0; useRows: 0; useNode: 0; read: 0 };

type Values = [
  Every<Assignable<typeof R, typeof D, keyof ByNameKeys>>,
  Every<Assignable<typeof RC, typeof DC>>,
  // `Table` is generic over its row: held by instantiation in `KitEntry`.
  Every<Assignable<typeof RK, typeof DK, "Table">>,
];

type Plugin = [
  Is<R.PaneProps, D.PaneProps>,
  Is<R.Pane, D.Pane>,
  Is<R.Plugin, D.Plugin>,
  Is<R.Stage, D.Stage>,
  Is<typeof R.useStage, typeof D.useStage>,
  Is<R.RowsBody, D.RowsBody>,
  Is<R.BarRow, D.BarRow>,
  Is<R.BarsQuery, D.BarsQuery>,
  Is<R.DayQuote, D.DayQuote>,
  Is<typeof R.useBars, typeof D.useBars>,
  Is<typeof R.useQuotes, typeof D.useQuotes>,
  Is<R.Quote, D.Quote>,
  Is<typeof R.useQuote, typeof D.useQuote>,
  Is<typeof R.usePin, typeof D.usePin>,
  Is<typeof R.usePinnedNode, typeof D.usePinnedNode>,
  Is<typeof R.Refused, typeof D.Refused>,
  Is<typeof R.keep, typeof D.keep>,
  Is<typeof R.keepPane, typeof D.keepPane>,
  Is<typeof R.usePaneState, typeof D.usePaneState>,
  Is<typeof R.setting, typeof D.setting>,
  Is<typeof R.paneSetting, typeof D.paneSetting>,
  Is<typeof R.usePaneShown, typeof D.usePaneShown>,
  Is<typeof R.pickSymbol, typeof D.pickSymbol>,
  Is<typeof R.setChartSymbol, typeof D.setChartSymbol>,
  Is<typeof R.say, typeof D.say>,
  Is<R.Ask, D.Ask>,
  Is<typeof R.ask, typeof D.ask>,
  Is<typeof R.usePickedAccount, typeof D.usePickedAccount>,
  Is<typeof R.STAGE_LOADING, typeof D.STAGE_LOADING>,
  Is<R.DraftVerb, D.DraftVerb>,
  Is<typeof R.draft, typeof D.draft>,
  Is<typeof R.trackTerms, typeof D.trackTerms>,
  Is<typeof R.Unserved, typeof D.Unserved>,
  Is<R.ChainRow, D.ChainRow>,
  Is<R.Expiry, D.Expiry>,
  Is<R.ChainBody, D.ChainBody>,
  Is<R.ChainQuery, D.ChainQuery>,
  Is<typeof R.useChain, typeof D.useChain>,
  Is<typeof R.useChainEach, typeof D.useChainEach>,
  Is<typeof R.rereadChain, typeof D.rereadChain>,
  Is<R.TickWords, D.TickWords>,
  Is<R.Ticks, D.Ticks>,
  Is<typeof R.useTicksEach, typeof D.useTicksEach>,
  Is<typeof R.useDisplayTz, typeof D.useDisplayTz>,
];

// The kit's pieces a pane may draw with, re-exported from "@taji/plugin" under the props the option chain's shared files pass.
type Kit = [
  Is<typeof R.ChevronDown, typeof D.ChevronDown>,
  Is<typeof R.RefreshCw, typeof D.RefreshCw>,
  Is<typeof R.IconAct, typeof D.IconAct>,
  Is<typeof R.Act, typeof D.Act>,
  Is<typeof R.Logo, typeof D.Logo>,
  Is<typeof R.Updown, typeof D.Updown>,
  Is<typeof R.useScrollRegion, typeof D.useScrollRegion>,
  Is<typeof R.refusalLine, typeof D.refusalLine>,
  Is<typeof R.textOf, typeof D.textOf>,
  Is<typeof R.classOf, typeof D.classOf>,
  Is<typeof R.itemOf, typeof D.itemOf>,
  Is<typeof R.asOfIn, typeof D.asOfIn>,
  Is<typeof R.clockIn, typeof D.clockIn>,
  Is<typeof R.decimalNumber, typeof D.decimalNumber>,
  Is<typeof R.compactNumber, typeof D.compactNumber>,
  Is<typeof R.providerName, typeof D.providerName>,
  Is<typeof R.INDICATIVE, typeof D.INDICATIVE>,
  Is<typeof R.DelayedChip, typeof D.DelayedChip>,
  Is<typeof R.TAJI, typeof D.TAJI>,
  Is<typeof R.SourceMark, typeof D.SourceMark>,
];

type Chart = [
  Is<RC.PlotTokens, DC.PlotTokens>,
  Is<RC.Units<{ a: number }>, DC.Units<{ a: number }>>,
  Is<typeof RC.Chart, typeof DC.Chart>,
  Is<typeof RC.stepped, typeof DC.stepped>,
  Is<typeof RC.treemap, typeof DC.treemap>,
];

type Row = { a: number };

// "@taji/plugin/kit". A declared part's props must be assignable to the real ones (props are contravariant), so each prop
// a pane passes has a type the part takes; `Columns` the same way, a column definition the real table takes.
type KitEntry = [
  Is<RK.Option<string>, DK.Option<string>>,
  Is<typeof RK.Dropdown, typeof DK.Dropdown>,
  Is<typeof RK.Float, typeof DK.Float>,
  Is<RK.SaidValue, DK.SaidValue>,
  Is<typeof RK.useSaid, typeof DK.useSaid>,
  Is<typeof RK.Said, typeof DK.Said>,
  Is<typeof RK.Switch, typeof DK.Switch>,
  Is<RK.SegmentedOption, DK.SegmentedOption>,
  Is<typeof RK.Segmented, typeof DK.Segmented>,
  Is<RK.TabItem, DK.TabItem>,
  Is<typeof RK.TabBar, typeof DK.TabBar>,
  Is<RK.StackProps, DK.StackProps>,
  Is<RK.GridProps, DK.GridProps>,
  Is<RK.CardProps, DK.CardProps>,
  Is<RK.SectionProps, DK.SectionProps>,
  Is<RK.StatProps, DK.StatProps>,
  Is<RK.SliderProps, DK.SliderProps>,
  Is<RK.NumberInputProps, DK.NumberInputProps>,
  Is<RK.TakeawayRowProps, DK.TakeawayRowProps>,
  Is<RK.Format, DK.Format>,
  Is<RK.Source, DK.Source>,
  Is<RK.Binding, DK.Binding>,
  Is<RK.Column, DK.Column>,
  Is<RK.Tone, DK.Tone>,
  Is<typeof RK.Figure, typeof DK.Figure>,
  Is<typeof RK.Live, typeof DK.Live>,
  Is<typeof RK.Words, typeof DK.Words>,
  Is<typeof RK.Each, typeof DK.Each>,
  Is<typeof RK.Listing, typeof DK.Listing>,
  Is<typeof RK.Lines, typeof DK.Lines>,
  Is<typeof RK.Candles, typeof DK.Candles>,
  Is<typeof RK.Histogram, typeof DK.Histogram>,
  Is<typeof RK.Profile, typeof DK.Profile>,
  Is<typeof RK.Levels, typeof DK.Levels>,
  Is<typeof RK.LevelTable, typeof DK.LevelTable>,
  Is<typeof RK.Payoff, typeof DK.Payoff>,
  Is<typeof RK.Smile, typeof DK.Smile>,
  Is<typeof RK.SymbolInput, typeof DK.SymbolInput>,
  Is<typeof RK.Choice, typeof DK.Choice>,
  Is<typeof RK.Do, typeof DK.Do>,
  Is<typeof RK.Show, typeof DK.Show>,
  Is<typeof RK.AskAgent, typeof DK.AskAgent>,
  Is<typeof RK.DraftOrder, typeof DK.DraftOrder>,
  Is<typeof RK.printed, typeof DK.printed>,
  Is<typeof RK.axisTicks, typeof DK.axisTicks>,
  Is<typeof RK.useScoped, typeof DK.useScoped>,
  Is<typeof RK.sortLine, typeof DK.sortLine>,
  Is<RK.Meta, DK.Meta>,
  Is<DK.Columns<Row>, RK.Columns<Row>>,
  Is<RK.Sort, DK.Sort>,
  Is<typeof RK.Table<Row>, typeof DK.Table<Row>>,
  Is<typeof RK.enter, typeof DK.enter>,
  Is<typeof RK.NOT_YET, typeof DK.NOT_YET>,
  Is<typeof RK.percent, typeof DK.percent>,
  Is<RK.KernelInstrument, DK.KernelInstrument>,
  Is<typeof RK.occOption, typeof DK.occOption>,
  Is<typeof RK.spell, typeof DK.spell>,
  Is<RK.Atm, DK.Atm>,
  Is<RK.VolumeRow, DK.VolumeRow>,
  Is<RK.SurfaceAnswer, DK.SurfaceAnswer>,
  Is<typeof RK.surfacePath, typeof DK.surfacePath>,
  Is<typeof RK.runs, typeof DK.runs>,
  Is<RK.SpreadLeg, DK.SpreadLeg>,
  Is<RK.Net, DK.Net>,
  Is<RK.DraftNode, DK.DraftNode>,
  Is<typeof RK.Dialog, typeof DK.Dialog>,
  Is<typeof RK.Tabs, typeof DK.Tabs>,
  Is<typeof RK.Menu, typeof DK.Menu>,
  Is<typeof RK.Popover, typeof DK.Popover>,
  Is<typeof RK.ArrowDown, typeof DK.ArrowDown>,
  Is<typeof RK.ArrowUp, typeof DK.ArrowUp>,
  Is<typeof RK.Calendar, typeof DK.Calendar>,
  Is<typeof RK.Camera, typeof DK.Camera>,
  Is<typeof RK.Check, typeof DK.Check>,
  Is<typeof RK.ChevronLeft, typeof DK.ChevronLeft>,
  Is<typeof RK.ChevronRight, typeof DK.ChevronRight>,
  Is<typeof RK.CircleHelp, typeof DK.CircleHelp>,
  Is<typeof RK.Eye, typeof DK.Eye>,
  Is<typeof RK.EyeOff, typeof DK.EyeOff>,
  Is<typeof RK.Info, typeof DK.Info>,
  Is<typeof RK.Maximize2, typeof DK.Maximize2>,
  Is<typeof RK.Minus, typeof DK.Minus>,
  Is<typeof RK.Pencil, typeof DK.Pencil>,
  Is<typeof RK.Plus, typeof DK.Plus>,
  Is<typeof RK.RotateCcw, typeof DK.RotateCcw>,
  Is<typeof RK.Settings, typeof DK.Settings>,
  Is<typeof RK.SlidersHorizontal, typeof DK.SlidersHorizontal>,
  Is<typeof RK.Trash2, typeof DK.Trash2>,
  Is<typeof RK.X, typeof DK.X>,
];

export type Held = [Named, Whole, Parts, ByName, Values, Plugin, Kit, Chart, KitEntry];
