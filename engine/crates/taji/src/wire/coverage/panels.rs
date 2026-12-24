//! `docs/reference/coverage/panels.md` and `GET /read/data/panels`: which products each
//! window panel reads, and per class who answers them, off the hub's own
//! routing ([`source::order`]) and `details`' composition ([`details::ranks`]),
//! never a table of its own.

use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Value, json};
use taji_brokerage::data_request::Access;
use taji_brokerage::{DataProduct, Get, InstrumentClass, Policy, ProviderId, ReadError};
use taji_trading::hub::grants::{ClassGrant, Grants};
#[cfg(test)]
use taji_trading::hub::products::HOTLISTS;
use taji_trading::hub::products::{self, Span};
use taji_trading::hub::source::{self, Held};
use taji_trading::hub::ties;
use taji_trading::hub::{capped, details};
#[cfg(test)]
use taji_trading::hub::{listings, reason};
use taji_types::Timeframe;

#[cfg(test)]
use crate::entitlements::link::keyless;

use InstrumentClass::{Crypto, Equity, Future, FutureOption, Index, Option as Opt};

/// One window panel: the `ui/src` files that read for it and what they read.
pub struct Panel {
    pub id: &'static str,
    #[cfg(test)]
    pub title: &'static str,
    #[cfg(test)]
    pub files: &'static [&'static str],
    pub reads: &'static [(DataProduct, &'static [InstrumentClass])],
    /// Its row on a provider's page in Connections: the short title and which
    /// of `reads` the row lists; `None` for a panel the page leaves out.
    pub page: Option<(&'static str, &'static [DataProduct])>,
}

/// A panel reading whatever class its symbol is; forex is left out.
const ANY: &[InstrumentClass] = &[Equity, Index, Future, Opt, FutureOption, Crypto];
const EQUITY: &[InstrumentClass] = &[Equity];

pub const PANELS: &[Panel] = &[
    Panel {
        id: "chart",
        #[cfg(test)]
        title: "Chart bars and quotes",
        #[cfg(test)]
        files: &[
            "../../plugins/chart/ui/Pane.tsx",
            "../../plugins/chart/ui/Limits.tsx",
            "../../plugins/chart/ui/data.ts",
            "../../packages/plugin/state/chart.ts",
        ],
        reads: &[(DataProduct::Bars, ANY), (DataProduct::Quotes, ANY)],
        page: Some(("Chart", &[DataProduct::Bars, DataProduct::Quotes])),
    },
    Panel {
        id: "chart-events",
        #[cfg(test)]
        title: "Chart events",
        #[cfg(test)]
        files: &["../../plugins/chart/ui/events.tsx"],
        reads: &[
            (DataProduct::Earnings, EQUITY),
            (DataProduct::CorporateActions, EQUITY),
            (DataProduct::News, EQUITY),
            (DataProduct::InsiderTrades, EQUITY),
            (DataProduct::Filings, EQUITY),
        ],
        page: Some((
            "Chart events",
            &[
                DataProduct::Earnings,
                DataProduct::CorporateActions,
                DataProduct::News,
                DataProduct::InsiderTrades,
                DataProduct::Filings,
            ],
        )),
    },
    Panel {
        id: "symbol-search",
        #[cfg(test)]
        title: "Symbol search",
        #[cfg(test)]
        files: &[
            "../../packages/plugin/ui/SymbolSearch.tsx",
            "../../plugins/chart/ui/listing.ts",
        ],
        reads: &[(DataProduct::Search, ANY)],
        page: Some(("Symbol search", &[DataProduct::Search])),
    },
    Panel {
        id: "symbol-info",
        #[cfg(test)]
        title: "Symbol info",
        #[cfg(test)]
        files: &["../../plugins/chart/ui/SymbolInfo.tsx"],
        reads: &[(DataProduct::Details, ANY)],
        page: Some(("Symbol info", &[DataProduct::Details])),
    },
    Panel {
        id: "news",
        #[cfg(test)]
        title: "News",
        #[cfg(test)]
        files: &["../../plugins/reference/ui/news/NewsPage.tsx"],
        reads: &[(DataProduct::News, EQUITY), (DataProduct::Details, EQUITY)],
        page: Some(("News", &[DataProduct::News])),
    },
    Panel {
        id: "filings",
        #[cfg(test)]
        title: "Filings",
        #[cfg(test)]
        files: &[
            "../../plugins/reference/ui/filings/FilingsPage.tsx",
            "../../plugins/reference/ui/filings/Viewer.tsx",
        ],
        reads: &[
            (DataProduct::Filings, EQUITY),
            (DataProduct::FilingSections, EQUITY),
            (DataProduct::Details, EQUITY),
        ],
        page: Some((
            "Filings",
            &[DataProduct::Filings, DataProduct::FilingSections],
        )),
    },
    Panel {
        id: "holdings",
        #[cfg(test)]
        title: "Fund holdings",
        #[cfg(test)]
        files: &["../../plugins/reference/ui/filings/Holdings.tsx"],
        reads: &[
            (DataProduct::Holdings, EQUITY),
            (DataProduct::Details, EQUITY),
        ],
        page: Some(("Fund holdings", &[DataProduct::Holdings])),
    },
    Panel {
        id: "stakes",
        #[cfg(test)]
        title: "Ownership stakes",
        #[cfg(test)]
        files: &["../../plugins/reference/ui/filings/Stakes.tsx"],
        reads: &[
            (DataProduct::OwnershipStakes, EQUITY),
            (DataProduct::Details, EQUITY),
        ],
        page: Some(("Ownership stakes", &[DataProduct::OwnershipStakes])),
    },
    Panel {
        id: "insiders",
        #[cfg(test)]
        title: "Insider trades",
        #[cfg(test)]
        files: &["../../plugins/reference/ui/filings/Insiders.tsx"],
        reads: &[
            (DataProduct::InsiderTrades, EQUITY),
            (DataProduct::Details, EQUITY),
        ],
        page: Some(("Insider trades", &[DataProduct::InsiderTrades])),
    },
    Panel {
        id: "financials",
        #[cfg(test)]
        title: "Financials",
        #[cfg(test)]
        files: &[
            "../../plugins/reference/ui/Financials.tsx",
            "../../plugins/reference/ui/Dividends.tsx",
            "../../plugins/reference/ui/Earnings.tsx",
            "../../plugins/reference/ui/Transcript.tsx",
            "../../plugins/reference/ui/Forecast.tsx",
            "../../plugins/reference/ui/Executives.tsx",
            "../../plugins/reference/ui/Holdings.tsx",
            "../../plugins/reference/ui/Empty.tsx",
        ],
        reads: &[
            (DataProduct::Fundamentals, EQUITY),
            (DataProduct::Details, EQUITY),
            (DataProduct::Filings, EQUITY),
            (DataProduct::Quotes, EQUITY),
            (DataProduct::CorporateActions, EQUITY),
            (DataProduct::Earnings, EQUITY),
            (DataProduct::Transcripts, EQUITY),
            (DataProduct::Estimates, EQUITY),
            (DataProduct::Ratings, EQUITY),
            (DataProduct::ExecutiveComp, EQUITY),
            (DataProduct::Constituents, EQUITY),
        ],
        page: Some(("Financials", &[DataProduct::Fundamentals])),
    },
    Panel {
        id: "financials-volume",
        #[cfg(test)]
        title: "Financials volume",
        #[cfg(test)]
        files: &[
            "../../plugins/watchlist/ui/Volume.tsx",
            "../../plugins/watchlist/ui/Details.tsx",
        ],
        reads: &[(DataProduct::Details, EQUITY)],
        page: None,
    },
    Panel {
        id: "calendar",
        #[cfg(test)]
        title: "Calendar (dividends, splits, earnings, economic, IPOs)",
        #[cfg(test)]
        files: &[
            "../../plugins/calendar/ui/Calendar.tsx",
            "../../plugins/calendar/ui/Today.tsx",
        ],
        reads: &[
            (DataProduct::Earnings, EQUITY),
            (DataProduct::CorporateActions, EQUITY),
            // Class-less: `products::unclassed` answers them.
            (DataProduct::Economic, &[]),
            (DataProduct::Ipos, &[]),
        ],
        page: Some((
            "Calendar",
            &[
                DataProduct::Earnings,
                DataProduct::CorporateActions,
                DataProduct::Economic,
                DataProduct::Ipos,
            ],
        )),
    },
    Panel {
        id: "advanced",
        #[cfg(test)]
        title: "Advanced",
        #[cfg(test)]
        files: &["../../plugins/watchlist/ui/advanced/Advanced.tsx"],
        reads: &[
            (DataProduct::Details, ANY),
            (DataProduct::Earnings, EQUITY),
            (DataProduct::CorporateActions, EQUITY),
            (DataProduct::News, EQUITY),
        ],
        page: None,
    },
    Panel {
        id: "details",
        #[cfg(test)]
        title: "Details",
        #[cfg(test)]
        files: &[
            "../../plugins/watchlist/ui/Details.tsx",
            "../../plugins/reference/ui/Sections.tsx",
            "../../plugins/reference/ui/Earnings.tsx",
            "../../plugins/reference/ui/Dividends.tsx",
            "../../plugins/reference/ui/Holdings.tsx",
        ],
        reads: &[
            (DataProduct::Details, ANY),
            (DataProduct::Fundamentals, EQUITY),
            (DataProduct::Earnings, EQUITY),
            (DataProduct::CorporateActions, EQUITY),
            (DataProduct::Constituents, EQUITY),
        ],
        page: None,
    },
    Panel {
        id: "watchlist",
        #[cfg(test)]
        title: "Watchlist",
        #[cfg(test)]
        files: &["../../plugins/watchlist/ui/Watchlist.tsx"],
        // Search: Upload list…'s exact lookup of each row.
        reads: &[
            (DataProduct::Details, ANY),
            (DataProduct::Quotes, ANY),
            (DataProduct::Search, ANY),
        ],
        page: None,
    },
    Panel {
        id: "hotlists-screener",
        #[cfg(test)]
        title: "Hotlists and screener",
        #[cfg(test)]
        files: &[
            "../../plugins/screener/ui/Screener.tsx",
            "../../plugins/screener/ui/query.ts",
            "../../plugins/watchlist/ui/Watchlist.tsx",
        ],
        reads: &[(DataProduct::Screener, EQUITY)],
        page: Some(("Screener", &[DataProduct::Screener])),
    },
    Panel {
        id: "option-chain",
        #[cfg(test)]
        title: "Option chain",
        #[cfg(test)]
        files: &[
            "../../plugins/options/ui/ChainMode.tsx",
            "../../plugins/options/ui/chain.tsx",
            "../../plugins/options/ui/fork.tsx",
            "../../plugins/options/ui/BuilderEditor.tsx",
            "../../plugins/options/ui/BuilderDialogs.tsx",
            "../../plugins/options/ui/Stats.tsx",
        ],
        reads: &[
            (DataProduct::Chains, &[Opt]),
            (DataProduct::Quotes, &[Equity, Index]),
            (DataProduct::Statistics, &[Equity, Index]),
        ],
        page: Some(("Option chain", &[DataProduct::Chains])),
    },
    Panel {
        id: "dom",
        #[cfg(test)]
        title: "DOM",
        #[cfg(test)]
        files: &["../../plugins/ladder/ui/Ladder.tsx"],
        reads: &[
            (DataProduct::Depth, ANY),
            (DataProduct::Trades, ANY),
            (DataProduct::Quotes, ANY),
        ],
        page: Some(("DOM", &[DataProduct::Depth, DataProduct::Trades])),
    },
    Panel {
        id: "ticket",
        #[cfg(test)]
        title: "Order ticket",
        #[cfg(test)]
        files: &["trade/Ticket.tsx", "shell/Approvals.tsx"],
        reads: &[(DataProduct::Quotes, ANY), (DataProduct::Chains, &[Opt])],
        page: None,
    },
    Panel {
        id: "agent",
        #[cfg(test)]
        title: "Agent",
        #[cfg(test)]
        files: &["agent/composer.tsx"],
        reads: &[(DataProduct::Details, ANY), (DataProduct::Search, ANY)],
        page: None,
    },
    Panel {
        id: "sector-map",
        #[cfg(test)]
        title: "Sector map",
        #[cfg(test)]
        files: &["../../plugins/taji-sectors/ui/plugin.tsx"],
        reads: &[(DataProduct::Constituents, &[Index])],
        page: Some(("Sector map", &[DataProduct::Constituents])),
    },
    // The stock panes read whichever product, stored table or study their props name: no read of their own to route.
    Panel {
        id: "stock-table",
        #[cfg(test)]
        title: "Stock table",
        #[cfg(test)]
        files: &["../../plugins/stock/ui/Table.tsx"],
        reads: &[],
        page: None,
    },
    Panel {
        id: "stock-card",
        #[cfg(test)]
        title: "Stock card",
        #[cfg(test)]
        files: &["../../plugins/stock/ui/Card.tsx"],
        reads: &[],
        page: None,
    },
];

/// Queued work: `(panel id, product, what)`; a landing deletes its line.
#[cfg(test)]
pub const NOT_BUILT: &[(&str, DataProduct, &str)] = &[
    (
        "chart",
        DataProduct::Bars,
        "bars carry the vendor's `trade_count`, `up_volume` and `down_volume`",
    ),
    (
        "details",
        DataProduct::Details,
        "Schwab's market cap, shares outstanding and float",
    ),
];

/// One panel's first paint, the stall gate's case (`ui/mock/app/stall.ts` off
/// `tests/fixtures/wire/first-paint.json`): what it draws before its reads
/// answer, the words a pending read must never put in it, and how the gate
/// mounts it over the fake kernel.
pub struct FirstPaint {
    pub id: &'static str,
    /// The `ui/src` file that draws the root.
    pub file: &'static str,
    /// The root's `data-eid`; `None` where it has none and `root` is its class.
    pub root_eid: Option<&'static str>,
    pub root: Option<&'static str>,
    /// Shown under the root (or the root) answered, stalled and in hop 2.
    pub frame_selectors: &'static [&'static str],
    /// Shown only while the reads pend: the frame's own empty parts.
    pub pending_selectors: &'static [&'static str],
    pub forbidden_texts: &'static [&'static str],
    /// Regex sources of the reads a parent's answer starts, held in hop 2.
    pub hop2_paths: &'static [&'static str],
    /// The scene the gate runs, answered in full.
    pub scene: &'static str,
    /// The scene that pictures the frame, its reads held by its own stall.
    pub shot: Option<&'static str>,
    /// Regex sources of whole paths answered in every mode: what mounts it.
    pub door: &'static [&'static str],
    pub settings: &'static [(&'static str, &'static str)],
    pub hover: Option<&'static str>,
    pub press: &'static [&'static str],
    /// What the parent's answer shows in hop 2.
    pub filled: &'static [&'static str],
    /// Selectors that say this panel's refusal, beside the generic marks.
    pub refused: &'static [&'static str],
    /// Regex sources of the reads the refused mode refuses: the panel's own,
    /// where it borrows the rest; empty, every read but the door's.
    pub refuse: &'static [&'static str],
    /// Selectors that say the refusal of reads the panel borrows, each
    /// scoped to the panel it borrows from (the focused pane's or the grid's
    /// for the bottom bar): refused, the root need not mount, and one that
    /// does keeps its frame and no forbidden word.
    pub refused_by: &'static [&'static str],
    /// Draws whole off its door, its other reads feeding a part it does not
    /// show: refused, its frame stands with no forbidden word and no refusal.
    pub whole: bool,
}

/// The Shell's two reads: a desk panel mounts once both answer.
const SHELL: &[&str] = &["desks$", "link$"];
/// Past the Shell, the active desk's layout and its chart's view and bars.
const CHARTED: &[&str] = &[
    "desks$",
    "link$",
    r"desk/[^/]+/layouts?$",
    r"desk/[^/]+/chart(/\d+)?/view$",
    r"desk/[^/]+/chart(/\d+)?/bars$",
];
/// Past the Shell, the active desk's layout: what lays a pane in it.
const LAID: &[&str] = &["desks$", "link$", r"desk/[^/]+/layouts?$"];
/// Past the chart, the stage (`ui`), a staged draft and its ticket: the floating ticket shows nothing before all three answer.
const TICKETED: &[&str] = &[
    "desks$",
    "link$",
    r"desk/[^/]+/layouts?$",
    r"desk/[^/]+/chart(/\d+)?/view$",
    r"desk/[^/]+/chart(/\d+)?/bars$",
    r"trading/[^/]+/(ticket|draft)$",
    "ui$",
];
/// Past the chart, the Watchlist's list and its picked row's details.
const LISTED: &[&str] = &[
    "desks$",
    "link$",
    r"desk/[^/]+/layouts?$",
    r"desk/[^/]+/chart(/\d+)?/view$",
    r"desk/[^/]+/chart(/\d+)?/bars$",
    r"desk/[^/]+/watchlist$",
    "get/details",
    "get/quotes",
    "ui$",
];
/// The focused pane's refusal of its view or bars, or the grid's of its layout.
const FOCUSED_REFUSED: &[&str] = &[
    r#"[data-eid="pane"][data-active="true"] [data-eid="state.pane.dead"]"#,
    r#"[data-eid="grid"] > [data-eid="grid.refused"]"#,
];
const DASH: &str = "—";
const UNSERVED: &str = "is not served by your linked providers";

const fn paint(
    id: &'static str,
    file: &'static str,
    root_eid: &'static str,
    scene: &'static str,
) -> FirstPaint {
    FirstPaint {
        id,
        file,
        root_eid: Some(root_eid),
        root: None,
        frame_selectors: &[],
        pending_selectors: &[],
        forbidden_texts: &[DASH],
        hop2_paths: &[],
        scene,
        shot: None,
        door: SHELL,
        settings: &[],
        hover: None,
        press: &[],
        filled: &[],
        refused: &[],
        refuse: &[],
        refused_by: &[],
        whole: false,
    }
}

/// Every [`PANELS`] id and the Shell's own panels, each as first painted.
pub const FIRST_PAINT: &[FirstPaint] = &[
    FirstPaint {
        root_eid: None,
        root: Some(".win"),
        frame_selectors: &[".frame", r#"[data-eid="toolbar"]"#, r#"[data-eid="side"]"#],
        pending_selectors: &[r#".fr-chart[data-eid="frame.pending"]"#],
        forbidden_texts: &[
            "No desk yet",
            "No desk",
            "No paper account",
            "No live account · link one",
            "No panes",
            DASH,
        ],
        hop2_paths: &["^desks$", "^link$"],
        shot: Some("shell-undecided"),
        door: &[],
        refused: &[
            r#"[data-eid="state.desks.refused"]"#,
            r#"[data-eid="toolbar.book.refused"]"#,
        ],
        ..paint("shell", "shell/Shell.tsx", "", "watchlist")
    },
    FirstPaint {
        frame_selectors: &[".pane"],
        pending_selectors: &[r#".grid[data-eid="grid"][data-pending="true"] > .pane"#],
        forbidden_texts: &["No panes", DASH],
        hop2_paths: &[r"^desk/[^/]+/layout$"],
        refused: &[r#"[data-eid="grid.refused"]"#],
        ..paint("grid", "shell/Canvas.tsx", "grid", "watchlist")
    },
    FirstPaint {
        root_eid: None,
        root: Some(".frame"),
        frame_selectors: &[".fr-center", r#"[data-eid="toolbar"]"#],
        forbidden_texts: &["No desk yet", "No desk", DASH],
        hop2_paths: &[r"desk/[^/]+/layouts?$"],
        ..paint("frame", "shell/Frame.tsx", "", "watchlist")
    },
    FirstPaint {
        frame_selectors: &[".tb-pill", r#"[data-eid="toolbar.layouts"]"#],
        forbidden_texts: &["No paper account", "No live account · link one", DASH],
        hop2_paths: &[r"desk/[^/]+/chart"],
        // The layout tabs are the active desk's, which the Shell decides off `link`; the book chip says that read's refusal.
        door: LAID,
        refused: &[r#"[data-eid="toolbar.book.refused"]"#],
        refuse: &["^link$"],
        ..paint("toolbar", "shell/Toolbar.tsx", "toolbar", "watchlist")
    },
    // Its range and session are the focused pane's view and bars: the pane says their refusal, the grid its layout's.
    FirstPaint {
        hop2_paths: &[r"desk/[^/]+/chart"],
        door: LAID,
        refused_by: FOCUSED_REFUSED,
        ..paint(
            "bottombar",
            "../../plugins/chart/ui/BottomBar.tsx",
            "bottom",
            "watchlist",
        )
    },
    FirstPaint {
        frame_selectors: &[
            r#"[data-eid="trading.head"]"#,
            r#"[data-eid="trading.acts"]"#,
        ],
        door: LAID,
        hop2_paths: &["trading/"],
        ..paint(
            "trading",
            "../../plugins/book/ui/Trading.tsx",
            "trading",
            "trading-positions",
        )
    },
    FirstPaint {
        frame_selectors: &[
            r#"[data-eid="alertspanel.tab.alerts"]"#,
            r#"[data-eid="alertspanel.tab.log"]"#,
        ],
        door: LAID,
        ..paint(
            "alerts",
            "../../plugins/chart/ui/alerts/AlertsPanel.tsx",
            "alertspanel",
            "pane-alerts",
        )
    },
    FirstPaint {
        frame_selectors: &[r#"[data-eid="notes"]"#],
        forbidden_texts: &["No notes yet", "No desk", DASH],
        hop2_paths: &[r"^desk/[^/]+/notes$"],
        shot: Some("notes-stalled"),
        door: LAID,
        ..paint(
            "notes",
            "../../plugins/watchlist/ui/Notes.tsx",
            "notes",
            "pane-notes",
        )
    },
    // The stage it opens on is the window's (`ui`), so that answers with the Shell's; the book is the page's own read.
    FirstPaint {
        frame_selectors: &[
            r#"[data-eid="accounts.head"]"#,
            r#"[data-eid="page.title"]"#,
        ],
        forbidden_texts: &["account yet", "$0.00", DASH],
        hop2_paths: &["^trading/book"],
        door: &["desks$", "link$", "ui$"],
        shot: Some("accounts-stalled"),
        refused: &[r#"[data-eid="accounts.refused"]"#],
        refuse: &["^trading/book"],
        ..paint("accounts", "accounts/Page.tsx", "accounts", "accounts")
    },
    // The matrix is Compare's, behind Market data's act: the page's own frame is its headline and the two cards, their
    // rows' frame empty while the offer, the link forms and the plugin rows pend.
    FirstPaint {
        frame_selectors: &[
            r#"[data-eid="connections.head"]"#,
            r#"[data-eid="page.title"]"#,
            r#"[data-eid="cx.brokerages"]"#,
            r#"[data-eid="cx.data"]"#,
        ],
        pending_selectors: &[
            r#"[data-eid="cx.brokerages"] .cx-rows[data-pending]"#,
            r#"[data-eid="cx.data"] .cx-rows[data-pending]"#,
        ],
        forbidden_texts: &["0 free sources", DASH],
        hop2_paths: &["data/coverage/"],
        shot: Some("connections-stalled"),
        filled: &[r#"[data-eid="page.title"]"#],
        ..paint(
            "connections",
            "connections/Page.tsx",
            "connections",
            "connections",
        )
    },
    // The vault's row is the page's own off `link`, the Shell's door: the recorder's and voice's reads feed rows that
    // wait for them.
    FirstPaint {
        frame_selectors: &[
            r#"[data-eid="settings.head"]"#,
            r#"[data-eid="page.title"]"#,
            r#"[data-eid="vault.list"]"#,
        ],
        shot: Some("settings-stalled"),
        ..paint("settings", "settings/Page.tsx", "settings", "settings")
    },
    FirstPaint {
        frame_selectors: &[
            r#"[data-eid="first.welcome"]"#,
            r#"[data-eid="first.title"]"#,
        ],
        hop2_paths: &["data/coverage"],
        // The hero is the page's own off `link` (a locked vault's unlock is the sheet's view); `data/coverage` feeds
        // the board.
        whole: true,
        ..paint("first", "first/First.tsx", "first", "first")
    },
    FirstPaint {
        frame_selectors: &[".chart"],
        forbidden_texts: &["No chart", DASH],
        hop2_paths: &[r"desk/[^/]+/chart(/\d+)?/(bars|objects|drawings)"],
        door: &["desks$", "link$", r"desk/[^/]+/layouts?$"],
        filled: &[".chart"],
        refused: &[r#"[data-eid="state.pane.dead"]"#],
        ..paint("chart", "shell/Canvas.tsx", "pane", "watchlist")
    },
    FirstPaint {
        frame_selectors: &[".chart"],
        hop2_paths: &["get/(earnings|corporate_actions|news)"],
        door: CHARTED,
        // The badges are marks over a whole chart: a refused events read draws none, as one that served none.
        whole: true,
        ..paint("chart-events", "shell/Canvas.tsx", "pane", "watchlist")
    },
    FirstPaint {
        frame_selectors: &["input"],
        hop2_paths: &["get/search"],
        door: CHARTED,
        press: &["Change symbol"],
        ..paint(
            "symbol-search",
            "../../packages/plugin/ui/SymbolSearch.tsx",
            "search",
            "chart-search-empty",
        )
    },
    FirstPaint {
        hop2_paths: &["get/(details|instrument|fundamentals)"],
        door: CHARTED,
        hover: Some(r#"[data-eid="pane.legend.identity"]"#),
        press: &["More for SPY", "Symbol info…"],
        ..paint(
            "symbol-info",
            "../../plugins/chart/ui/SymbolInfo.tsx",
            "symbol-info",
            "symbol-info",
        )
    },
    FirstPaint {
        door: &[
            "desks$",
            "link$",
            r"desk/[^/]+/layouts?$",
            r"desk/[^/]+/chart(/\d+)?/view$",
            r"desk/[^/]+/chart(/\d+)?/bars$",
            r"desk/[^/]+/watchlist$",
            "get/details",
            "get/quotes",
            "ui$",
            "get/news",
        ],
        press: &["More events"],
        // Opened off the Details' card, which shows only over an answered story (`get/news` is its door): past it the
        // page holds whole, its name read refused falling back to the symbol.
        whole: true,
        ..paint(
            "news",
            "../../plugins/reference/ui/news/NewsPage.tsx",
            "news.page",
            "news-page",
        )
    },
    FirstPaint {
        frame_selectors: &[
            r#"[data-eid="filings.view"]"#,
            ".fl-filters",
            ".fl-body table thead",
        ],
        forbidden_texts: &[UNSERVED, DASH],
        hop2_paths: &["get/filings"],
        shot: Some("filings-table-stalled"),
        door: LISTED,
        press: &["Metrics", "Documents", "Events"],
        ..paint(
            "filings",
            "../../plugins/reference/ui/filings/FilingsPage.tsx",
            "filings.page",
            "filings-page-table",
        )
    },
    FirstPaint {
        hop2_paths: &["get/holdings"],
        door: LISTED,
        press: &["Metrics", "Fund holdings"],
        ..paint(
            "holdings",
            "../../plugins/reference/ui/filings/Holdings.tsx",
            "holdings.page",
            "holdings-page",
        )
    },
    FirstPaint {
        hop2_paths: &["get/ownership_stakes"],
        door: LISTED,
        press: &["Metrics", "Ownership stakes"],
        ..paint(
            "stakes",
            "../../plugins/reference/ui/filings/Stakes.tsx",
            "stakes.page",
            "stakes-page",
        )
    },
    FirstPaint {
        frame_selectors: &[".fl-purpose", ".fl-body table thead"],
        forbidden_texts: &[UNSERVED, DASH],
        hop2_paths: &["get/ownership_stakes"],
        shot: Some("stakes-feed-stalled"),
        door: LISTED,
        press: &["Metrics", "Ownership stakes", "All companies"],
        ..paint(
            "stakes-feed",
            "../../plugins/reference/ui/filings/Stakes.tsx",
            "stakes.feed.page",
            "stakes-feed",
        )
    },
    FirstPaint {
        frame_selectors: &[".fl-filters", ".fl-body table thead"],
        forbidden_texts: &[UNSERVED, DASH],
        hop2_paths: &["get/insider_trades"],
        shot: Some("insiders-stalled"),
        door: LISTED,
        press: &["Metrics", "Insider trades"],
        ..paint(
            "insiders",
            "../../plugins/reference/ui/filings/Insiders.tsx",
            "insiders.page",
            "insiders-page",
        )
    },
    FirstPaint {
        frame_selectors: &[r#"[data-eid="financials.tabs"]"#],
        pending_selectors: &[
            r#"[data-eid="financials.performance"][data-pending]"#,
            r#"[data-eid="financials.conversion"][data-pending]"#,
        ],
        forbidden_texts: &[UNSERVED, DASH],
        hop2_paths: &["get/(fundamentals|statistics)"],
        shot: Some("financials-overview-stalled"),
        door: LISTED,
        press: &["Financials"],
        ..paint(
            "financials",
            "../../plugins/reference/ui/Financials.tsx",
            "financials.page",
            "financials-overview-served",
        )
    },
    FirstPaint {
        frame_selectors: &[r#"[data-eid="financials.tabs"]"#],
        pending_selectors: &[r#"[data-eid="financials.table.statistics"][data-pending]"#],
        forbidden_texts: &[UNSERVED, "Currency:", DASH],
        hop2_paths: &["get/fundamentals"],
        shot: Some("financials-statistics-stalled"),
        door: LISTED,
        press: &["Financials", "Statistics"],
        ..paint(
            "financials-statistics",
            "../../plugins/reference/ui/Financials.tsx",
            "financials.page",
            "financials-statistics-served",
        )
    },
    FirstPaint {
        frame_selectors: &[".fn-body table thead"],
        pending_selectors: &[".fn-body tr.none"],
        forbidden_texts: &["Executives is not served by your linked providers", DASH],
        hop2_paths: &["get/executive_comp"],
        shot: Some("executives-stalled"),
        door: LISTED,
        press: &["Financials", "Executives"],
        ..paint(
            "financials-executives",
            "../../plugins/reference/ui/Financials.tsx",
            "financials.page",
            "executives-tab",
        )
    },
    FirstPaint {
        hop2_paths: &["get/bars"],
        door: LISTED,
        // Its 30-day average is `get/details`: the Details over its row say that read's refusal.
        refuse: &["get/details"],
        refused_by: &[r#"[data-eid="details"] [data-eid="details.row.refused"]"#],
        ..paint(
            "financials-volume",
            "../../plugins/watchlist/ui/Volume.tsx",
            "details.volume",
            "details-volume",
        )
    },
    FirstPaint {
        hop2_paths: &["get/(economic|earnings)"],
        door: LISTED,
        ..paint(
            "calendar",
            "../../plugins/calendar/ui/Calendar.tsx",
            "calendar",
            "calendar-economic",
        )
    },
    FirstPaint {
        frame_selectors: &[
            r#"[data-eid="advanced.symbols"]"#,
            r#"[data-eid="advanced.row"]"#,
        ],
        hop2_paths: &["get/details"],
        shot: Some("advanced-stalled"),
        door: &[
            "desks$",
            "link$",
            r"desk/[^/]+/layouts?$",
            r"desk/[^/]+/chart(/\d+)?/view$",
            r"desk/[^/]+/chart(/\d+)?/bars$",
            r"desk/[^/]+/watchlist$",
            "get/quotes",
            "ui$",
        ],
        press: &["Advanced view"],
        ..paint(
            "advanced",
            "../../plugins/watchlist/ui/advanced/Advanced.tsx",
            "advanced",
            "advanced-overview",
        )
    },
    FirstPaint {
        frame_selectors: &[
            r#"[data-eid="details.head"]"#,
            r#"[data-eid="details.now"]"#,
        ],
        pending_selectors: &[r#"[data-eid="details.stats"]"#],
        hop2_paths: &["get/details"],
        shot: Some("watchlist-stalled"),
        door: CHARTED,
        filled: &[r#"[data-eid="details.head"]"#],
        ..paint(
            "details",
            "../../plugins/watchlist/ui/Details.tsx",
            "details",
            "pane-details",
        )
    },
    FirstPaint {
        frame_selectors: &[
            r#"[data-eid="watchlist.head"]"#,
            r#"[data-eid="watchlist.lists"]"#,
            r#"[data-eid="watchlist.add"]"#,
            r#"[data-eid="watchlist.more"]"#,
            r#"[data-eid="watchlist.cols"]"#,
            r#"[data-eid="watchlist.list"]"#,
        ],
        forbidden_texts: &["No desk", DASH],
        hop2_paths: &["get/details", "get/quotes"],
        shot: Some("watchlist-stalled"),
        door: LAID,
        filled: &[".wl"],
        refused: &[r#"[data-eid="watchlist.refused"]"#],
        ..paint(
            "watchlist",
            "../../plugins/watchlist/ui/Watchlist.tsx",
            "watchlist",
            "watchlist",
        )
    },
    FirstPaint {
        hop2_paths: &["get/screener"],
        door: CHARTED,
        ..paint(
            "hotlists-screener",
            "../../plugins/screener/ui/Screener.tsx",
            "screener",
            "screener",
        )
    },
    // The Option chain pane's Chain: the listing's loading line is its frame, each expiry's read hop 2.
    FirstPaint {
        frame_selectors: &[".ox-filters", ".ox-head"],
        pending_selectors: &[r#"[data-eid="options.listing.loading"]"#],
        forbidden_texts: &["No desk", "No chart", DASH],
        hop2_paths: &["expiry="],
        shot: Some("o-legend-loading"),
        door: CHARTED,
        filled: &[r#"[data-eid="options.expiry"]"#],
        refused: &[".ox-said"],
        ..paint(
            "option-chain",
            "../../plugins/options/ui/ChainMode.tsx",
            "options.chain",
            "o-legend-default",
        )
    },
    FirstPaint {
        frame_selectors: &[".dm-head"],
        pending_selectors: &[r#"[data-eid="ladder.rows"]"#],
        forbidden_texts: &["No chart", DASH],
        hop2_paths: &[
            r"desk/[^/]+/chart(/\d+)?/bars$",
            r"desk/[^/]+/chart(/\d+)?/view$",
            "trading/",
        ],
        door: LAID,
        shot: Some("dom-stalled"),
        ..paint(
            "dom",
            "../../plugins/ladder/ui/Ladder.tsx",
            "ladder",
            "dom-l1",
        )
    },
    FirstPaint {
        frame_selectors: &[r#"[data-eid="tk.head"]"#],
        forbidden_texts: &["Paper or Live is still loading", DASH],
        door: TICKETED,
        hop2_paths: &["get/quotes"],
        // Its account, capability and quote reads refused, it still stands whole off the draft and its ticket.
        whole: true,
        ..paint("ticket", "trade/Ticket.tsx", "tk", "ticket-limit")
    },
    FirstPaint {
        hop2_paths: &["agent/"],
        settings: &[("taji.agent", "open")],
        ..paint("agent", "agent/Agent.tsx", "agent", "agent-picker")
    },
    FirstPaint {
        frame_selectors: &[".sectors-plot", ".sectors-foot"],
        pending_selectors: &[r#"[data-eid="taji-sectors.map.pending"]"#],
        forbidden_texts: &["No members stated", DASH],
        hop2_paths: &["get/constituents"],
        door: LAID,
        refused: &[r#"[data-eid="taji-sectors.map.error"]"#],
        ..paint(
            "sector-map",
            "../../plugins/taji-sectors/ui/plugin.tsx",
            "taji-sectors.map",
            "pane-sectors",
        )
    },
    FirstPaint {
        pending_selectors: &[r#"[data-eid="stock.table.pending"]"#],
        door: LAID,
        refused: &[r#"[data-eid="stock.table.unserved"]"#],
        ..paint(
            "stock-table",
            "../../plugins/stock/ui/Table.tsx",
            "stock.table",
            "stock-table",
        )
    },
    FirstPaint {
        pending_selectors: &[r#"[data-eid="stock.card.pending"]"#],
        door: LAID,
        refused: &[r#"[data-eid="stock.card.said"]"#],
        ..paint(
            "stock-card",
            "../../plugins/stock/ui/Card.tsx",
            "stock.card.root",
            "stock-card",
        )
    },
];

/// The Shell's panels beside [`PANELS`], each a [`FIRST_PAINT`] row.
#[cfg(test)]
pub const SHELL_PANELS: &[&str] = &[
    "shell",
    "grid",
    "frame",
    "toolbar",
    "bottombar",
    "trading",
    "alerts",
    "notes",
    "accounts",
    "connections",
    "settings",
    "first",
];

/// `file`, named from `ui/src`, as a path from the repo root.
fn repo_path(file: &str) -> String {
    let mut parts = vec!["ui", "src"];
    for part in file.split('/') {
        if part == ".." {
            parts.pop();
        } else {
            parts.push(part);
        }
    }
    parts.join("/")
}

/// `tests/fixtures/wire/first-paint.json`: [`FIRST_PAINT`], the stall gate's cases.
#[must_use]
pub fn first_paint() -> Value {
    let opt = |one: Option<&str>| one.map_or(Value::Null, |one| json!(one));
    Value::Array(
        FIRST_PAINT
            .iter()
            .map(|one| {
                let settings: serde_json::Map<String, Value> = one
                    .settings
                    .iter()
                    .map(|(key, value)| ((*key).to_string(), json!(value)))
                    .collect();
                json!({
                    "id": one.id,
                    "file": repo_path(one.file),
                    "root_eid": opt(one.root_eid),
                    "root": opt(one.root),
                    "frame_selectors": one.frame_selectors,
                    "pending_selectors": one.pending_selectors,
                    "forbidden_texts": one.forbidden_texts,
                    "hop2_paths": one.hop2_paths,
                    "scene": one.scene,
                    "shot": opt(one.shot),
                    "door": one.door,
                    "settings": settings,
                    "hover": opt(one.hover),
                    "press": one.press,
                    "filled": one.filled,
                    "refused": one.refused,
                    "refuse": one.refuse,
                    "refused_by": one.refused_by,
                    "whole": one.whole,
                })
            })
            .collect(),
    )
}

const DAY: i64 = 86_400;

/// An item `product` reads as `class`: a panel's read is routed by its
/// item's class alone, a chain's by its underlying's options.
fn stand_in(product: DataProduct, class: InstrumentClass) -> taji_brokerage::Subject {
    let text = match (product, class) {
        (DataProduct::Chains, InstrumentClass::FutureOption) | (_, InstrumentClass::Future) => {
            "future:XZ26"
        }
        (DataProduct::Chains, _) | (_, InstrumentClass::Equity) => "equity:X",
        (_, InstrumentClass::Index) => "index:$X",
        (_, InstrumentClass::Option) => "option:X261218C00100000",
        (_, InstrumentClass::Crypto) => "crypto:X/USD",
        (_, InstrumentClass::FutureOption) => "future_option:NQZ26 C30750",
        (_, InstrumentClass::Forex) => "forex:EUR/USD",
    };
    text.parse().expect("an item")
}

/// The ask a panel sends for `product` of `class` at `now`, and the span it is
/// routed at: bars a 1m span, the ticks and the book streamed, the dated
/// products a span, every other product as `source::span` reads it.
pub(super) fn ask(product: DataProduct, class: InstrumentClass, now: i64) -> (Get, Span) {
    let mut g = Get::new(product, vec![stand_in(product, class)], now);
    let span = match product {
        DataProduct::Bars => {
            g.timeframe = Some(Timeframe::OneMinute);
            g.from = Some(now - DAY);
            Span::History
        }
        DataProduct::Quotes | DataProduct::Trades | DataProduct::Depth => Span::Live,
        DataProduct::Earnings | DataProduct::CorporateActions | DataProduct::News => {
            g.from = Some(now - 7 * DAY);
            Span::History
        }
        DataProduct::Fundamentals => {
            g.words.insert("kind".into(), "income".into());
            source::span(&g)
        }
        DataProduct::Search => {
            // A search names its class and no item.
            g.symbols.clear();
            g.class = Some(class);
            g.words.insert("search".into(), "X".into());
            source::span(&g)
        }
        _ => source::span(&g),
    };
    (g, span)
}

pub(super) fn order(
    g: &Get,
    span: Span,
    class: InstrumentClass,
    linked: Vec<ProviderId>,
    grants: Grants,
    now: i64,
) -> Result<Vec<ProviderId>, ReadError> {
    let held = Held {
        linked,
        preferred: Vec::new(),
        grants,
        now,
        streaming: std::collections::HashMap::new(),
        locked: Vec::new(),
        unseated: Vec::new(),
        off: Vec::new(),
        down: Vec::new(),
        option_down: Vec::new(),
        ties: ties::build(),
        declared: true,
    };
    source::order(g, span, class, &Policy::default(), &held)
}

/// Whether a key's plan decides what `p` serves of `class`: Taji models a
/// plan for it ([`Grants::grant`]).
fn gated(p: ProviderId, class: InstrumentClass) -> bool {
    Grants::default().grant(p, class).is_some()
}

#[cfg(test)]
fn seated(p: ProviderId, class: InstrumentClass, access: Access) -> Grants {
    Grants::default().with(
        p,
        class,
        ClassGrant {
            access: Some(access),
            ..ClassGrant::default()
        },
    )
}

/// Every plan Taji models, real-time.
pub(in crate::wire) fn covered() -> Grants {
    let mut grants = Grants::default();
    for (p, _) in capped() {
        for class in InstrumentClass::ALL {
            if gated(p, class) {
                grants = grants.with(
                    p,
                    class,
                    ClassGrant {
                        access: Some(Access::Realtime),
                        ..ClassGrant::default()
                    },
                );
            }
        }
    }
    grants
}

/// What `p` reads of `class` `product`: `history`, `live`, `realtime`.
#[cfg(test)]
fn spans(p: ProviderId, class: InstrumentClass, product: DataProduct) -> String {
    [
        (Span::History, "history"),
        (Span::Live, "live"),
        (Span::Now, "realtime"),
    ]
    .into_iter()
    .filter(|(span, _)| products::reads(p).contains(&(class, product, *span)))
    .map(|(_, word)| word)
    .collect::<Vec<_>>()
    .join("/")
}

#[cfg(test)]
fn quoted(e: &ReadError) -> String {
    format!("`{}`", reason(e))
}

#[cfg(test)]
pub(super) fn names(order: &[ProviderId]) -> String {
    order
        .iter()
        .map(|p| p.wire())
        .collect::<Vec<_>>()
        .join(", ")
}

/// One table row: default, linked order, the providers a refusing plan gates.
#[cfg(test)]
fn cells(g: &Get, span: Span, class: InstrumentClass, now: i64) -> [String; 3] {
    let default = match order(
        g,
        span,
        class,
        keyless(ties::build()),
        Grants::default(),
        now,
    ) {
        Ok(order) => format!("answers off {}", names(&order)),
        Err(e) => quoted(&e),
    };
    let every: Vec<ProviderId> = capped().into_iter().map(|(p, _)| p).collect();
    let Ok(linked) = order(g, span, class, every, covered(), now) else {
        return [default, "no provider".into(), "—".into()];
    };
    let mut winning = linked
        .iter()
        .map(|p| format!("{} ({})", p.wire(), spans(*p, class, g.product)))
        .collect::<Vec<_>>()
        .join(", ");
    for (_, group, order) in (ties::build().groups.iter()).filter(|(p, ..)| *p == g.product) {
        winning.push_str(&format!(" · {group}: {}", order.join(", ")));
    }
    if products::UNIONS.contains(&g.product) {
        winning.push_str(" · rows: union");
    }
    if products::NAMED.contains(&g.product) {
        winning.push_str(" · name, primary: listings");
    }
    let refusing: Vec<&str> = linked
        .iter()
        .filter(|p| gated(**p, class))
        .filter(|p| {
            order(
                g,
                span,
                class,
                vec![**p],
                seated(**p, class, Access::Refused),
                now,
            )
            .is_err()
        })
        .map(|p| p.wire())
        .collect();
    let gated = if refusing.is_empty() {
        "—".into()
    } else {
        refusing.join(" · ")
    };
    [default, winning, gated]
}

/// `search`'s row: [`cells`], its Default what an unnamed search answers with
/// nothing linked, off `listings` and an option's or a future's `contracts`.
#[cfg(test)]
fn search_cells(g: &Get, span: Span, class: InstrumentClass, now: i64) -> [String; 3] {
    let [refused, linked, gated] = cells(g, span, class, now);
    let keyless = match class {
        Future | Opt => {
            "listings (underlying names); contracts (contract symbols once a chain has opened)"
        }
        class if listings::CLASSES.contains(&class) => "listings (names)",
        _ => return [refused, linked, gated],
    };
    [format!("{keyless}, else {refused}"), linked, gated]
}

/// `details`' row: [`details::ranks`]' order per column group.
#[cfg(test)]
fn details_cells(class: InstrumentClass) -> [String; 3] {
    let ranks = details::ranks(class);
    let linked = if ranks.is_empty() {
        "no provider".into()
    } else {
        ranks
            .iter()
            .map(|(group, order)| format!("{group}: {}", order.join(", ")))
            .collect::<Vec<_>>()
            .join(" · ")
    };
    let refused = quoted(&details::unlinked(class));
    let yahoo: Vec<&str> = ranks
        .iter()
        .filter(|(_, order)| order.contains(&taji_yahoo::provider().wire()))
        .map(|(group, _)| *group)
        .collect();
    let mut keyless = Vec::new();
    if listings::CLASSES.contains(&class) {
        keyless.push("listings (identity, profile) where it lists the symbol".to_string());
    }
    if !yahoo.is_empty() {
        keyless.push(format!("yahoo ({})", yahoo.join(", ")));
    }
    let default = if keyless.is_empty() {
        refused
    } else {
        format!("{}, else {refused}", keyless.join("; "))
    };
    [default, linked, "not rendered".into()]
}

/// A class-less product's row: every provider whose `unclassed` holds it,
/// Default those a new device links.
#[cfg(test)]
fn unclassed_cells(product: DataProduct) -> [String; 3] {
    let serving: Vec<ProviderId> = (capped().into_iter())
        .map(|(p, _)| p)
        .filter(|p| products::unclassed(*p).iter().any(|(q, _)| *q == product))
        .collect();
    if serving.is_empty() {
        return ["no provider".into(), "no provider".into(), "—".into()];
    }
    let spans = |p: ProviderId| {
        products::unclassed(p)
            .iter()
            .filter(|(q, _)| *q == product)
            .map(|(_, span)| match span {
                Span::History => "history",
                Span::Live => "live",
                Span::Now => "realtime",
            })
            .collect::<Vec<_>>()
            .join("/")
    };
    let held = keyless(ties::build());
    let keyless: Vec<ProviderId> = serving
        .iter()
        .copied()
        .filter(|p| held.contains(p))
        .collect();
    let default = match keyless.is_empty() {
        true => "refused unlinked".into(),
        false => format!("answers off {}", names(&keyless)),
    };
    let mut linked = serving
        .iter()
        .map(|p| format!("{} ({})", p.wire(), spans(*p)))
        .collect::<Vec<_>>()
        .join(", ");
    if products::UNIONS.contains(&product) {
        linked.push_str(" · rows: union");
    }
    [default, linked, "—".into()]
}

#[cfg(test)]
fn row(out: &mut String, product: &str, class: InstrumentClass, cells: &[String; 3]) {
    out.push_str(&format!(
        "| {product} | {} | {} | {} | {} |\n",
        class.wire(),
        cells[0],
        cells[1],
        cells[2]
    ));
}

/// `docs/reference/coverage/panels.md`.
#[must_use]
#[cfg(test)]
pub fn render_panels() -> String {
    let now = taji_types::clock::now().as_second();
    let mut out = format!("# Panels — coverage\n\n{}\n\n", super::GENERATED);
    out.push_str(
        "Off the hub's \
         routing (`hub/source.rs` `order`), `details`' composition (`hub/details.rs` `RANK`) and each panel's first \
         paint (`wire/coverage/panels.rs` `FIRST_PAINT`), so it restates code; `wire::coverage::panels`' liveness test holds each panel's reads to its \
         `ui/src` files. Per panel and class: **Default** is what answers with only the providers a new device links \
         (EDGAR, Yahoo, Cboe; `entitlements/link.rs` `keyless`), else the kernel's refusal; **Linked** \
         every provider that serves it, linked, in winning order with the spans it reads (`history`, `live` streamed, \
         `realtime` answered live on request), each plan Taji models real-time, ties in the order the providers were \
         linked (here the bars rows'), a `link.prefer` choice first; **Plan-gated** the linked providers that refuse the class \
         when the plan Taji models for them lacks it; not a refusal on this device. Bars are a 1m span in the regular session (other intervals and sessions: \
         `docs/reference/coverage/<provider>.md`), quotes, trades and depth a stream; `details` is composed per column group, \
         each column off the first in its group's order that states it, `yahoo` the last vendor in the \
         groups it states, `listings` (the embedded FinanceDatabase table) after every vendor in identity and \
         profile. A \
         provider whose `data.<provider>` setting is false answers nothing, as if unlinked. A class-less product is \
         one row of class `—`, off each provider's class-less reads (`hub/products.rs` `unclassed`). Forex is left \
         out. **First paint** is `FIRST_PAINT`, the stall gate's input (`ui/mock/app/stall.ts` reads it from \
         `tests/fixtures/wire/first-paint.json`): per panel what it draws before its reads answer and the words a \
         pending read must never put in it.\n",
    );
    for panel in PANELS {
        let files: Vec<String> = panel
            .files
            .iter()
            .map(|file| format!("`{}`", repo_path(file)))
            .collect();
        out.push_str(&format!(
            "\n## {} (`{}`)\n\n{}\n\n| Product | Class | Default | Linked | Plan-gated |\n|---|---|---|---|---|\n",
            panel.title,
            panel.id,
            files.join(", ")
        ));
        for (product, classes) in panel.reads {
            if classes.is_empty() {
                out.push_str(&format!(
                    "| {} | — | {} |\n",
                    product.wire(),
                    unclassed_cells(*product).join(" | ")
                ));
            }
            for class in *classes {
                if *product == DataProduct::Details {
                    row(&mut out, product.wire(), *class, &details_cells(*class));
                    continue;
                }
                let (g, span) = ask(*product, *class, now);
                if *product == DataProduct::Search {
                    row(
                        &mut out,
                        product.wire(),
                        *class,
                        &search_cells(&g, span, *class, now),
                    );
                    continue;
                }
                row(
                    &mut out,
                    product.wire(),
                    *class,
                    &cells(&g, span, *class, now),
                );
                if *product == DataProduct::Screener {
                    for list in HOTLISTS {
                        let mut g = g.clone();
                        g.words.insert("list".into(), list.into());
                        let label = format!("{} `list={list}`", product.wire());
                        row(&mut out, &label, *class, &cells(&g, span, *class, now));
                    }
                }
            }
        }
    }
    out.push_str(
        "\n## First paint\n\n| Panel | Root | Frame | Pending only | Forbidden | Hop 2 | Scene | Shot |\n|---|---|---|---|---|---|---|---|\n",
    );
    for one in FIRST_PAINT {
        let code = |all: &[&str]| -> String {
            all.iter()
                .map(|one| format!("`{}`", one.replace('|', "\\|")))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let root = one.root_eid.map_or_else(
            || code(&[one.root.unwrap_or_default()]),
            |eid| format!("`{eid}`"),
        );
        out.push_str(&format!(
            "| `{}` | {root} in `{}` | {} | {} | {} | {} | `{}` | {} |\n",
            one.id,
            repo_path(one.file),
            code(one.frame_selectors),
            code(one.pending_selectors),
            one.forbidden_texts
                .iter()
                .map(|word| format!("\"{word}\""))
                .collect::<Vec<_>>()
                .join(", "),
            code(one.hop2_paths),
            one.scene,
            one.shot
                .map_or_else(String::new, |shot| format!("`{shot}`")),
        ));
    }
    out.push_str("\n## Not yet built\n\n| Panel | Product | What |\n|---|---|---|\n");
    for (panel, product, what) in NOT_BUILT {
        out.push_str(&format!("| `{panel}` | {} | {what} |\n", product.wire()));
    }
    out
}

/// The classes of `read` that `p` serves `product` of, as `panels.md`'s
/// Linked column has it, and the providers in `linked` the hub asks before
/// `p` in the first of them, in winning order.
fn served(
    p: ProviderId,
    product: DataProduct,
    read: &[InstrumentClass],
    linked: &[ProviderId],
    grants: &Grants,
    now: i64,
) -> (Vec<InstrumentClass>, Vec<ProviderId>) {
    if product == DataProduct::Details {
        let group = |class| {
            details::ranks(class)
                .into_iter()
                .map(|(_, order)| order)
                .find(|order| order.contains(&p.wire()))
        };
        let classes: Vec<InstrumentClass> = read
            .iter()
            .copied()
            .filter(|c| group(*c).is_some())
            .collect();
        let ahead = classes
            .first()
            .and_then(|c| group(*c))
            .map(|order| {
                order
                    .into_iter()
                    .take_while(|name| *name != p.wire())
                    .filter_map(ProviderId::from_wire)
                    .filter(|q| linked.contains(q))
                    .collect()
            })
            .unwrap_or_default();
        return (classes, ahead);
    }
    let every: Vec<ProviderId> = capped().into_iter().map(|(p, _)| p).collect();
    let classes: Vec<InstrumentClass> = read
        .iter()
        .copied()
        .filter(|class| {
            let (g, span) = ask(product, *class, now);
            order(&g, span, *class, every.clone(), covered(), now).is_ok_and(|o| o.contains(&p))
        })
        .collect();
    let Some(first) = classes.first().copied() else {
        return (classes, Vec::new());
    };
    let mut held = linked.to_vec();
    let mut grants = grants.clone();
    // Unlinked, it ranks as on a real-time plan, as `panels.md`'s Linked
    // column models it; linked, on what its plan grants.
    if !held.contains(&p) {
        held.push(p);
        if gated(p, first) {
            grants = grants.with(
                p,
                first,
                ClassGrant {
                    access: Some(Access::Realtime),
                    ..ClassGrant::default()
                },
            );
        }
    }
    let (g, span) = ask(product, first, now);
    let winning = order(&g, span, first, held, grants, now).unwrap_or_default();
    let ahead = winning.iter().copied().take_while(|q| *q != p).collect();
    (classes, ahead)
}

/// Each provider's line, `(id, about)`: each `declared` manifest's `about`, in
/// the build's `Ties.board` order, a provider it does not name after them by id.
fn providers(declared: &[(String, String)]) -> Vec<(String, String)> {
    let mut rows = declared.to_vec();
    let board = ties::build().board;
    rows.sort_by_key(|(id, _)| {
        (
            board
                .iter()
                .position(|named| named == id)
                .unwrap_or(board.len()),
            id.clone(),
        )
    });
    rows
}

/// What a provider's page in Connections lists.
#[derive(Serialize, JsonSchema)]
pub struct Panels {
    /// Every provider with its one-sentence `about`, in the build's board order.
    pub providers: Vec<ProviderLine>,
    /// One row per (provider, panel, product) it answers, the panels and their short `title`s those `PANELS` puts on the page, off the routing `docs/reference/coverage/panels.md` states.
    pub serves: Vec<PanelServe>,
}

/// A provider's line on its page.
#[derive(Serialize, JsonSchema)]
pub struct ProviderLine {
    /// The id its manifest declares.
    pub provider: String,
    /// One sentence, its manifest's `about`.
    pub about: String,
}

/// A product a provider answers for a panel.
#[derive(Serialize, JsonSchema)]
pub struct PanelServe {
    /// The provider's word.
    pub provider: &'static str,
    /// The window panel's id.
    pub panel: &'static str,
    /// The panel's short title on the provider's page.
    pub title: &'static str,
    /// The data product it answers for the panel, as the bridge's `data_<product>` tools name it.
    pub product: &'static str,
    /// The classes of that panel's read it serves, empty for the class-less `economic`.
    pub classes: Vec<&'static str>,
    /// The linked providers the hub asks before it for that product in the first of `classes`, in winning order (empty first or alone), so linking a provider moves it into another's `ahead`.
    pub ahead: Vec<&'static str>,
}

/// `GET /read/data/panels`: each provider's line (`declared`, each
/// manifest's `about`), and one row per (provider, page panel,
/// product) it serves; `linked` and `grants` are the device's, so `ahead`
/// follows what is linked.
#[must_use]
pub fn read(linked: &[ProviderId], grants: &Grants, declared: &[(String, String)]) -> Panels {
    let now = taji_types::clock::now().as_second();
    let mut serves = Vec::new();
    let providers = providers(declared);
    let known: Vec<ProviderId> = (providers.iter())
        .filter_map(|(id, _)| ProviderId::from_wire(id))
        .collect();
    for p in &known {
        for panel in PANELS {
            let Some((title, shown)) = panel.page else {
                continue;
            };
            for (product, read) in panel
                .reads
                .iter()
                .filter(|(product, _)| shown.contains(product))
            {
                // Class-less: each provider whose `unclassed` holds it,
                // ranked against no one.
                let (classes, ahead) = if read.is_empty() {
                    if !products::unclassed(*p).iter().any(|(q, _)| q == product) {
                        continue;
                    }
                    (Vec::new(), Vec::new())
                } else {
                    let (classes, ahead) = served(*p, *product, read, linked, grants, now);
                    if classes.is_empty() {
                        continue;
                    }
                    (classes, ahead)
                };
                serves.push(PanelServe {
                    provider: p.wire(),
                    panel: panel.id,
                    title,
                    product: product.wire(),
                    classes: classes.iter().map(|c| c.wire()).collect(),
                    ahead: ahead.iter().map(|q| q.wire()).collect(),
                });
            }
        }
    }
    Panels {
        providers: providers
            .into_iter()
            .map(|(provider, about)| ProviderLine { provider, about })
            .collect(),
        serves,
    }
}

/// `/describe/data/panels`: how many page panels each provider feeds.
#[must_use]
pub fn line(node: &Panels) -> String {
    (node.providers.iter())
        .map(|row| {
            let mut panels: Vec<&str> = (node.serves.iter())
                .filter(|serve| serve.provider == row.provider)
                .map(|serve| serve.panel)
                .collect();
            panels.dedup();
            format!("{} {}", row.provider, panels.len())
        })
        .collect::<Vec<_>>()
        .join(" · ")
        + " panels fed"
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::wire::to_wire;

    fn ui() -> PathBuf {
        Path::new(env!("TAJI_CHECKOUT")).join("ui/src")
    }

    /// The readers' own definitions, which read for every panel.
    const READERS_OWN: [&str; 5] = [
        "state/data.ts",
        "state/ticks.ts",
        "state/get.ts",
        "state/quotes.ts",
        "state/bars.ts",
    ];

    /// Each reader by name: one naming its product as its first word, or one
    /// that reads its own.
    const READERS: [(&str, Option<DataProduct>); 16] = [
        ("useProduct", None),
        ("useProductEach", None),
        ("getProduct", None),
        ("useRows", None),
        ("useRowsEach", None),
        ("getRows", None),
        ("useTicks", None),
        ("socketGet", None),
        ("useChain", Some(DataProduct::Chains)),
        ("useBars", Some(DataProduct::Bars)),
        ("useBarsEach", Some(DataProduct::Bars)),
        ("subscribeBars", Some(DataProduct::Bars)),
        ("getBars", Some(DataProduct::Bars)),
        ("useQuote", Some(DataProduct::Quotes)),
        ("useQuotes", Some(DataProduct::Quotes)),
        ("useDetails", Some(DataProduct::Details)),
    ];

    fn words() -> Vec<DataProduct> {
        let mut all = DataProduct::ALL.to_vec();
        all.extend([
            DataProduct::Series,
            DataProduct::Economic,
            DataProduct::Ipos,
        ]);
        all
    }

    /// `text` without its `/* */` and `//` comments; a `//` after `:` is a URL's.
    fn code(text: &str) -> String {
        let mut out = String::new();
        let mut rest = text;
        while let Some(at) = rest.find("/*") {
            out.push_str(&rest[..at]);
            rest = rest[at..]
                .find("*/")
                .map_or("", |end| &rest[at + end + 2..]);
        }
        out.push_str(rest);
        out.lines()
            .map(|line| {
                let cut = line
                    .match_indices("//")
                    .find(|(at, _)| *at == 0 || line.as_bytes()[at - 1].is_ascii_whitespace());
                cut.map_or(line, |(at, _)| &line[..at])
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn ident(byte: u8) -> bool {
        byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$'
    }

    /// The products one `ui/src` file reads: a reader's call, its first quoted
    /// product word up to the statement's end where it names none of its own,
    /// and a quoted `get/<product>` path, whole (ended by `?` or a quote).
    fn reads_in(text: &str) -> BTreeSet<DataProduct> {
        let code = code(text);
        let bytes = code.as_bytes();
        let mut found = BTreeSet::new();
        for (name, own) in READERS {
            for (at, _) in code.match_indices(name) {
                let end = at + name.len();
                let called = matches!(bytes.get(end), Some(b'(' | b'<'));
                if !called || (at > 0 && ident(bytes[at - 1])) {
                    continue;
                }
                if let Some(product) = own {
                    found.insert(product);
                    continue;
                }
                let tail = &code[end..];
                let tail = &tail[..tail.find(';').unwrap_or(tail.len())];
                let first = words()
                    .into_iter()
                    .filter_map(|product| {
                        ['"', '\'']
                            .iter()
                            .filter_map(|q| tail.find(&format!("{q}{}{q}", product.wire())))
                            .min()
                            .map(|at| (at, product))
                    })
                    .min_by_key(|(at, _)| *at);
                if let Some((_, product)) = first {
                    found.insert(product);
                }
            }
        }
        for q in ['"', '\'', '`'] {
            for (at, path) in code.match_indices(&format!("{q}get/")) {
                let rest = &code[at + path.len()..];
                let word: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_lowercase() || *c == '_')
                    .collect();
                let whole = rest[word.len()..].starts_with(['?', '"', '\'', '`']);
                if let Some(product) = DataProduct::of_wire(&word).filter(|_| whole) {
                    found.insert(product);
                }
            }
        }
        found
    }

    #[test]
    fn a_get_path_literal_reads_its_product_only_whole() {
        let reads = |text: &str| reads_in(text).contains(&DataProduct::Details);
        assert!(reads("row(`get/details?${word}`)"));
        assert!(reads("at = 'get/details'"));
        assert!(!reads("at = \"get/details/x\""));
        assert!(!reads("at = \"get/detailsX\""));
        assert!(!reads("at = \"get/\" + product"));
    }

    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("ui/src reads") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                walk(&path, out);
            } else if path
                .extension()
                .is_some_and(|ext| ext == "ts" || ext == "tsx")
                && !path.to_string_lossy().contains(".test.")
            {
                out.push(path);
            }
        }
    }

    fn serve(node: &Value, p: ProviderId, product: DataProduct) -> &Value {
        node["serves"]
            .as_array()
            .expect("serves")
            .iter()
            .find(|row| row["provider"] == p.wire() && row["product"] == product.wire())
            .unwrap_or_else(|| panic!("no {} {} row: {node}", p.wire(), product.wire()))
    }

    #[test]
    fn declared_providers_follow_board_order_then_unnamed_by_id() {
        let board = ties::build().board;
        let first = board[0];
        let second = board[board.len() - 1];
        let declared = [
            ("zeta".to_string(), "Z.".to_string()),
            (second.to_string(), "Second.".to_string()),
            ("acme".to_string(), "A.".to_string()),
            (first.to_string(), "First.".to_string()),
        ];
        let rows = providers(&declared);
        assert_eq!(
            rows,
            vec![
                (first.to_string(), "First.".to_string()),
                (second.to_string(), "Second.".to_string()),
                ("acme".to_string(), "A.".to_string()),
                ("zeta".to_string(), "Z.".to_string()),
            ]
        );
        assert!(providers(&[]).is_empty());
    }

    #[test]
    fn a_page_row_names_the_linked_providers_the_hub_asks_first() {
        let abouts = crate::wire::fixture::composed().abouts();
        let alone = to_wire(read(
            &[taji_edgar::provider(), taji_yahoo::provider()],
            &Grants::default(),
            &abouts,
        ));
        assert_eq!(
            serve(&alone, taji_yahoo::provider(), DataProduct::Bars)["ahead"],
            json!([])
        );
        assert_eq!(
            serve(&alone, taji_edgar::provider(), DataProduct::Fundamentals)["ahead"],
            json!([])
        );
        assert_eq!(
            serve(&alone, taji_yahoo::provider(), DataProduct::Fundamentals)["ahead"],
            json!(["edgar"])
        );
        let fred = serve(&alone, taji_fred::provider(), DataProduct::Economic);
        assert_eq!(
            (&fred["panel"], &fred["classes"], &fred["ahead"]),
            (&json!("calendar"), &json!([]), &json!([]))
        );
        assert_eq!(
            serve(&alone, taji_yahoo::provider(), DataProduct::Economic)["panel"],
            json!("calendar")
        );
        let linked = to_wire(read(
            &[
                taji_alpaca::provider(),
                taji_massive::provider(),
                taji_edgar::provider(),
                taji_yahoo::provider(),
            ],
            &covered(),
            &abouts,
        ));
        assert_eq!(
            serve(&linked, taji_yahoo::provider(), DataProduct::Bars)["ahead"],
            json!(["massive", "alpaca"])
        );
        assert_eq!(
            serve(&linked, taji_edgar::provider(), DataProduct::Fundamentals)["ahead"],
            json!([])
        );
        assert_eq!(
            serve(&linked, taji_yahoo::provider(), DataProduct::Fundamentals)["ahead"],
            json!(["edgar", "massive"])
        );
        let lines: Vec<&Value> = (linked["providers"].as_array().into_iter().flatten())
            .map(|row| &row["provider"])
            .collect();
        for (p, _) in capped() {
            assert!(
                lines.contains(&&json!(p.wire())),
                "{} has no line",
                p.wire()
            );
        }
    }

    /// With nothing linked a search answers off `listings`.
    #[test]
    fn a_search_with_nothing_linked_reads_listings() {
        let page = render_panels();
        let equity = page
            .lines()
            .find(|line| line.starts_with("| search | equity |"))
            .expect("the search/equity row");
        let default = equity.split(" | ").nth(2).expect("the Default cell");
        assert!(default.contains("listings"), "{equity}");
    }

    /// The probe judges what a provider declares, not what its window refuses now: Robinhood, which holds no chart in
    /// this process, is listed for a future's book.
    #[test]
    fn a_provider_is_judged_on_what_it_declares_not_on_its_refusals_now() {
        crate::wire::fixture::composed();
        let rh = taji_robinhood::provider();
        let now = taji_types::clock::now().as_second();
        let (classes, _) = served(rh, DataProduct::Depth, &[Future], &[rh], &covered(), now);
        assert_eq!(classes, [Future]);
    }

    /// A live crypto book asked `by_order` passes Coinbase and Kraken, ranked first, for
    /// Bitstamp; with Bitstamp off it is refused naming why; unasked, routing is as ranked.
    #[test]
    fn a_by_order_crypto_book_routes_to_bitstamp() {
        crate::wire::fixture::composed();
        let (coinbase, kraken, bitstamp) = (
            taji_coinbase::provider(),
            taji_kraken::provider(),
            taji_bitstamp::provider(),
        );
        let now = taji_types::clock::now().as_second();
        let (g, _) = ask(DataProduct::Depth, Crypto, now);
        let routed = |linked: Vec<ProviderId>, by_order| {
            let held = Held {
                ties: ties::build(),
                ..Held::linked(linked)
            };
            let policy = Policy {
                by_order,
                ..Policy::default()
            };
            source::order(&g, Span::Live, Crypto, &policy, &held)
        };
        let all = vec![coinbase, kraken, bitstamp];
        assert_eq!(routed(all.clone(), false), Ok(all.clone()));
        assert_eq!(routed(all, true), Ok(vec![bitstamp]));
        match routed(vec![coinbase, kraken], true) {
            Err(ReadError::NotServed { skipped, .. }) => {
                let why: Vec<_> = skipped
                    .iter()
                    .map(|s| (s.provider, s.reason.as_str()))
                    .collect();
                assert_eq!(
                    why,
                    [
                        (coinbase, "builds no crypto book by order"),
                        (kraken, "builds no crypto book by order")
                    ]
                );
            }
            other => panic!("not refused: {other:?}"),
        }
    }

    #[test]
    fn a_page_lists_only_what_its_panel_reads() {
        for panel in PANELS {
            for product in panel.page.map_or(&[][..], |(_, shown)| shown) {
                assert!(
                    panel.reads.iter().any(|(read, _)| read == product),
                    "panel {} puts {} on the page and does not read it",
                    panel.id,
                    product.wire()
                );
            }
        }
        let node = to_wire(read(&[], &covered(), &[]));
        for row in node["serves"].as_array().expect("serves") {
            let panel = PANELS.iter().find(|panel| row["panel"] == panel.id);
            assert!(
                panel.is_some_and(|panel| panel.page.is_some()),
                "a row for a panel off the page: {row}"
            );
        }
    }

    /// The page's First paint table holds one row per [`FIRST_PAINT`] case, in its order.
    #[test]
    fn the_page_has_the_first_paint_table() {
        let page = render_panels();
        let (_, section) = page
            .split_once("\n## First paint\n")
            .expect("a First paint section");
        let rows: Vec<&str> = section
            .trim_start()
            .lines()
            .take_while(|line| line.starts_with('|'))
            .filter_map(|line| line.strip_prefix("| `")?.split_once('`').map(|(id, _)| id))
            .collect();
        let ids: Vec<&str> = FIRST_PAINT.iter().map(|one| one.id).collect();
        assert_eq!(rows, ids);
    }

    /// The page and `first-paint.json` name each file from the repo root, never through `..`.
    #[test]
    fn every_named_file_is_a_repo_path() {
        let fixture = first_paint().to_string();
        for (name, out) in [
            ("panels.md", render_panels()),
            ("first-paint.json", fixture),
        ] {
            assert!(!out.contains("/../"), "{name} names a file through ..");
        }
    }

    #[test]
    fn every_panel_has_a_first_paint_and_every_first_paint_a_file() {
        let ids: Vec<&str> = FIRST_PAINT.iter().map(|one| one.id).collect();
        for id in PANELS
            .iter()
            .map(|panel| panel.id)
            .chain(SHELL_PANELS.iter().copied())
        {
            assert!(ids.contains(&id), "panel {id} has no FIRST_PAINT row");
        }
        let mut seen = BTreeSet::new();
        for one in FIRST_PAINT {
            assert!(seen.insert(one.id), "FIRST_PAINT holds {} twice", one.id);
            let text = std::fs::read_to_string(ui().join(one.file))
                .unwrap_or_else(|e| panic!("{}: ui/src/{} does not read: {e}", one.id, one.file));
            match (one.root_eid, one.root) {
                (Some(eid), None) => assert!(
                    text.contains(&format!("data-eid=\"{eid}\""))
                        || text.contains(&format!("eid=\"{eid}\"")),
                    "{}: no data-eid=\"{eid}\" in ui/src/{}",
                    one.id,
                    one.file
                ),
                (None, Some(class)) => assert!(
                    text.contains(&format!("className=\"{}", class.trim_start_matches('.'))),
                    "{}: no className {class} in ui/src/{}",
                    one.id,
                    one.file
                ),
                _ => panic!(
                    "{}: a root is its data-eid or, with none, its class",
                    one.id
                ),
            }
        }
    }

    #[test]
    fn every_panel_read_is_in_its_files_and_every_read_has_a_panel() {
        let root = ui();
        let read = |file: &str| {
            std::fs::read_to_string(root.join(file))
                .unwrap_or_else(|e| panic!("ui/src/{file} does not read: {e}"))
        };
        for panel in PANELS {
            for (product, _) in panel.reads {
                let file = panel
                    .files
                    .iter()
                    .find(|file| reads_in(&read(file)).contains(product));
                assert!(
                    file.is_some(),
                    "panel {}: no file of {:?} reads {}",
                    panel.id,
                    panel.files,
                    product.wire()
                );
            }
        }
        let mut files = Vec::new();
        walk(&root, &mut files);
        // Each plugin's UI, named as `files` names it, from `ui/src`.
        for plugin in std::fs::read_dir(root.join("../../plugins"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let ui = plugin.path().join("ui");
            if ui.is_dir() {
                walk(&ui, &mut files);
            }
        }
        for path in files {
            let file = path
                .strip_prefix(&root)
                .expect("under ui/src")
                .to_string_lossy()
                .replace('\\', "/");
            if READERS_OWN.contains(&file.as_str()) {
                continue;
            }
            for product in reads_in(&read(&file)) {
                let claimed = PANELS.iter().any(|panel| {
                    panel.files.contains(&file.as_str())
                        && panel.reads.iter().any(|(read, _)| *read == product)
                });
                assert!(
                    claimed,
                    "ui/src/{file} reads {} and no panel claims it",
                    product.wire()
                );
            }
        }
    }
}
