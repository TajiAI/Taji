// `@taji/plugin/kit`: Taji's own parts for a pane, the trading ones that read a product (`view/`) among them, served by the frame runtime from the window's one copy of `@taji/kit`,
// Base UI and lucide, so a kit part and a pane's own Base UI part share one dismiss and focus context.
import "@taji/kit/chart/sheet.css";
export { Dropdown, type Option } from "@taji/kit/ui/Select";
export { default as Float } from "@taji/kit/ui/Float";
export { default as Said, useSaid, type SaidValue } from "@taji/kit/ui/Said";
export { default as Switch } from "@taji/kit/ui/Switch";
export { default as Segmented, type SegmentedOption } from "@taji/kit/ui/Segmented";
export { default as TabBar, type TabItem } from "@taji/kit/ui/TabBar";
export { default as Tick } from "@taji/kit/ui/Tick";
export {
  Grid,
  NumberInput,
  Section,
  Slider,
  Stack,
  Stat,
  TakeawayRow,
  type CardProps,
  type GridProps,
  type NumberInputProps,
  type SectionProps,
  type SliderProps,
  type StackProps,
  type StatProps,
  type TakeawayRowProps,
} from "@taji/kit/ui/view/index";
export { AskAgent, Card, Choice, Do, DraftOrder, Each, Figure, Histogram, Lines, Live, Payoff, Show, Smile, type Binding, type Column, type Source } from "./view/parts";
export { Candles } from "./view/Candles";
export { Levels, LevelTable, type Tone } from "./view/Levels";
export { Listing } from "./view/Listing";
export { Profile } from "./view/Profile";
export { SymbolInput } from "./view/SymbolInput";
export { Words } from "./view/Words";
export { axisTicks, printed, type Format } from "./view/figures";
export { useScoped } from "@taji/kit/ui/scoped";
export { sortLine } from "@taji/kit/ui/sortLine";
export { default as Table, type Columns, type Meta, type Sort } from "@taji/kit/table/Table";
export { enter } from "@taji/kit/shell/keys";
export { NOT_YET } from "@taji/kit/financials/reasons";
export { percent } from "@taji/kit/book/rows";
export { occOption, spell, type KernelInstrument } from "@taji/kit/chart/instrument";
export { runs, surfacePath, type Atm, type SurfaceAnswer, type VolumeRow } from "@taji/kit/options/surface";
export type { DraftNode, Net, SpreadLeg } from "@taji/kit/trade/ticket";
export { Dialog } from "@base-ui/react/dialog";
export { Menu } from "@base-ui/react/menu";
export { Popover } from "@taji/kit/ui/Pop";
export { Tabs } from "@base-ui/react/tabs";
export {
  ArrowDown,
  ArrowUp,
  Calendar,
  Camera,
  Check,
  ChevronLeft,
  ChevronRight,
  CircleHelp,
  Eye,
  EyeOff,
  Info,
  Maximize2,
  Minus,
  Pencil,
  Plus,
  RotateCcw,
  Settings,
  SlidersHorizontal,
  Trash2,
  X,
} from "lucide-react";
