// Reference: the Financials, News and Filings panes, and the details pane's sections and news card.
import { ChartColumn, FileText, Newspaper } from "lucide-react";
import { definePlugin, late } from "@taji/plugin";
import { lucide } from "@taji/kit/ui/lucide";
import { showFilings } from "./filings/shell";
import NewsCard from "./news/NewsCard";
import { NewsPane, showNews } from "./news/NewsPage";
import { FinancialsPane, showFinancials } from "./Financials";
import { DetailsSections } from "./Sections";

// Loaded when first shown: the window's first load stays without them. News and Financials are the details pane's too (`Sections`, `NewsCard`), so they load with it.
const FilingsPane = late(() => import("./filings/FilingsPage").then((page) => ({ default: page.FilingsPane })));
const preview = (kind: "FilingsPreview" | "FinancialsPreview" | "NewsPreview") => late(() => import("./Preview").then((cards) => ({ default: cards[kind] })));
const [FilingsPreview, FinancialsPreview, NewsPreview] = [preview("FilingsPreview"), preview("FinancialsPreview"), preview("NewsPreview")];

export default definePlugin({
  id: "reference",
  panes: [
    { kind: "news", label: "News", Icon: lucide(Newspaper), Preview: NewsPreview, size: { w: 960, h: 600 }, link: true, source: "news", Body: NewsPane },
    { kind: "financials", label: "Financials", Icon: lucide(ChartColumn), Preview: FinancialsPreview, size: { w: 960, h: 600 }, link: true, source: "fundamentals", Body: FinancialsPane },
    { kind: "filings", label: "Filings", Icon: lucide(FileText), Preview: FilingsPreview, size: { w: 960, h: 600 }, link: true, source: "filings", Body: FilingsPane },
  ],
  fills: [
    { slot: "details.sections@1", order: 10, Body: DetailsSections },
    { slot: "details.news@1", order: 10, Body: NewsCard },
  ],
  commands: {
    "reference.showNews@1": showNews,
    "reference.showFilings@1": showFilings,
    "reference.showFinancials@1": ({ item, tab }) => showFinancials(item, tab),
  },
});
