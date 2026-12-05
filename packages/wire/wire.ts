// Generated from schema/wire.json by `cargo test -p taji --lib wire::fixture::write_the_wire_fixture -- --ignored`: never edit by hand.

export interface paths {
    "/": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Root"] } } } } };
    "/app/": {};
    "/app/logo/{category}/{symbol}": {};
    "/app/{path}": {};
    "/describe/data/coverage": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Line"] } } } } };
    "/describe/desk/{id}/{path}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Line"] } } } } };
    "/describe/plugins": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Line"] } } } } };
    "/describe/trading/book": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Line"] } } } } };
    "/describe/trading/orders/{class}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Schema"] } } } } };
    "/describe/trading/{acct}/{path}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Line"] } } } } };
    "/describe/{path}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Line"] } } } } };
    "/fetch": {};
    "/get/bars": {};
    "/get/chains": {};
    "/get/constituents": {};
    "/get/corporate_actions": {};
    "/get/depth": {};
    "/get/details": {};
    "/get/earnings": {};
    "/get/economic": {};
    "/get/executive_comp": {};
    "/get/filing_sections": {};
    "/get/filings": {};
    "/get/fundamentals": {};
    "/get/holdings": {};
    "/get/imbalance": {};
    "/get/index_daily": {};
    "/get/indicators": {};
    "/get/insider_trades": {};
    "/get/instrument": {};
    "/get/ipos": {};
    "/get/news": {};
    "/get/option_flow": {};
    "/get/ownership_stakes": {};
    "/get/quotes": {};
    "/get/screener": {};
    "/get/search": {};
    "/get/series": {};
    "/get/statistics": {};
    "/get/status": {};
    "/get/trades": {};
    "/held": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Held"] } } } } };
    "/plugin/{id}/frame": {};
    "/plugin/{id}/layer/{name}": {};
    "/plugin/{id}/mark": {};
    "/plugin/{id}/shader/{word}": {};
    "/plugin/{id}/ui/{file}": {};
    "/read/agent": { get: { responses: { 200: { content: { "application/json": components["schemas"]["AgentSetup"] } } } } };
    "/read/agent/adapters": { get: { responses: { 200: { content: { "application/json": components["schemas"]["AgentOffers"] } } } } };
    "/read/agent/chats/{desk}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["ChatSessions"] } } } } };
    "/read/agent/clients/{desk}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["ClientSessions"] } } } } };
    "/read/agent/search": { get: { responses: { 200: { content: { "application/json": components["schemas"]["ChatMatches"] } } } } };
    "/read/approvals": { get: { responses: { 200: { content: { "application/json": components["schemas"]["ApprovalList"] } } } } };
    "/read/approvals/{id}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Approval"] } } } } };
    "/read/busy": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Running"] } } } } };
    "/read/calendar/{class}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Sessions"] } } } } };
    "/read/catalog": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Indicators"] } } } } };
    "/read/channels": { get: { responses: { 200: { content: { "application/json": components["schemas"]["ChannelList"] } } } } };
    "/read/data": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Data"] } } } } };
    "/read/data/cache": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Cache"] } } } } };
    "/read/data/coverage": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Coverage"] } } } } };
    "/read/data/coverage/{class}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["ClassCoverage"] } } } } };
    "/read/data/datasets": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Datasets"] } } } } };
    "/read/data/freshness": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Freshness"] } } } } };
    "/read/data/freshness/{class}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Freshness"] } } } } };
    "/read/data/hub": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Upstreams"] } } } } };
    "/read/data/liveness": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Liveness"] } } } } };
    "/read/data/panels": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Panels"] } } } } };
    "/read/desk/{id}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["DeskSummary"] } } } } };
    "/read/desk/{id}/catalog": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Indicators"] } } } } };
    "/read/desk/{id}/catalog/{definition}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Indicator"] } } } } };
    "/read/desk/{id}/chart/drawings/values": { get: { responses: { 200: { content: { "application/json": components["schemas"]["ComputedDrawings"] } } } } };
    "/read/desk/{id}/chart/indicators": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Bindings"] } } } } };
    "/read/desk/{id}/chart/indicators/{indicator}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["BoundIndicator"] } } } } };
    "/read/desk/{id}/chart/profile": { get: { responses: { 200: { content: { "application/json": components["schemas"]["RangeProfile"] } } } } };
    "/read/desk/{id}/chart/view": { get: { responses: { 200: { content: { "application/json": components["schemas"]["ChartView"] } } } } };
    "/read/desk/{id}/chart/{pane}/drawings/values": { get: { responses: { 200: { content: { "application/json": components["schemas"]["ComputedDrawings"] } } } } };
    "/read/desk/{id}/chart/{pane}/indicators": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Bindings"] } } } } };
    "/read/desk/{id}/chart/{pane}/indicators/{indicator}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["BoundIndicator"] } } } } };
    "/read/desk/{id}/chart/{pane}/profile": { get: { responses: { 200: { content: { "application/json": components["schemas"]["RangeProfile"] } } } } };
    "/read/desk/{id}/chart/{pane}/view": { get: { responses: { 200: { content: { "application/json": components["schemas"]["ChartView"] } } } } };
    "/read/desk/{id}/documents": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Documents"] } } } } };
    "/read/desk/{id}/documents/{name}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Document"] } } } } };
    "/read/desk/{id}/drawings/{oid}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["DrawingRead"] } } } } };
    "/read/desk/{id}/instructions": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Instructions"] } } } } };
    "/read/desk/{id}/layout": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Arrangement"] } } } } };
    "/read/desk/{id}/layouts": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Layouts"] } } } } };
    "/read/desk/{id}/layouts/{lid}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Layout"] } } } } };
    "/read/desk/{id}/meta": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Meta"] } } } } };
    "/read/desk/{id}/notes": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Notes"] } } } } };
    "/read/desk/{id}/series": { get: { responses: { 200: { content: { "application/json": components["schemas"]["SeriesBindings"] } } } } };
    "/read/desk/{id}/symbol_notes": { get: { responses: { 200: { content: { "application/json": components["schemas"]["SymbolNotes"] } } } } };
    "/read/desk/{id}/undo": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Undoable"] } } } } };
    "/read/desk/{id}/watches": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Watches"] } } } } };
    "/read/desk/{id}/watches/{watch}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["WatchRow"] } } } } };
    "/read/desk/{id}/watchlist": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Watchlist"] } } } } };
    "/read/desk/{id}/{path}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Node"] } } } } };
    "/read/desks": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Desks"] } } } } };
    "/read/events": { get: { responses: { 200: { content: { "application/json": components["schemas"]["EventLog"] } } } } };
    "/read/flows": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Flows"] } } } } };
    "/read/link": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Link"] } } } } };
    "/read/link/accounts": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Accounts"] } } } } };
    "/read/link/data": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Sources"] } } } } };
    "/read/link/forms": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Forms"] } } } } };
    "/read/link/last": { get: { responses: { 200: { content: { "application/json": components["schemas"]["LastLink"] } } } } };
    "/read/link/linking": { get: { responses: { 200: { content: { "application/json": components["schemas"]["LinkInFlight"] } } } } };
    "/read/link/rate_limits": { get: { responses: { 200: { content: { "application/json": components["schemas"]["RateLimits"] } } } } };
    "/read/link/vault": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Vault"] } } } } };
    "/read/link/venues": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Venues"] } } } } };
    "/read/openapi": {};
    "/read/options/finder": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Finding"] } } } } };
    "/read/options/payoff": { get: { responses: { 200: { content: { "application/json": components["schemas"]["PricedSpread"] } } } } };
    "/read/options/presets": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Presets"] } } } } };
    "/read/options/surface": { get: { responses: { 200: { content: { "application/json": components["schemas"]["VolatilitySurface"] } } } } };
    "/read/plugins": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Plugins"] } } } } };
    "/read/plugins/index": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Offers"] } } } } };
    "/read/remote": { get: { responses: { 200: { content: { "application/json": components["schemas"]["RemoteNode"] } } } } };
    "/read/reports": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Reports"] } } } } };
    "/read/reports/{id}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["ReportRecord"] } } } } };
    "/read/routes": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Catalog"] } } } } };
    "/read/seasonals": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Seasonals"] } } } } };
    "/read/trading/book": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Book"] } } } } };
    "/read/trading/book/fills": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Fills"] } } } } };
    "/read/trading/book/orders": { get: { responses: { 200: { content: { "application/json": components["schemas"]["BookOrders"] } } } } };
    "/read/trading/book/trades": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Trades"] } } } } };
    "/read/trading/exits": { get: { responses: { 200: { content: { "application/json": components["schemas"]["HeldExits"] } } } } };
    "/read/trading/{acct}/account": { get: { responses: { 200: { content: { "application/json": components["schemas"]["AccountBook"] } } } } };
    "/read/trading/{acct}/analytics": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Analytics"] } } } } };
    "/read/trading/{acct}/breaks": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Breaks"] } } } } };
    "/read/trading/{acct}/breaks/{break_id}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["BreakRow"] } } } } };
    "/read/trading/{acct}/capability": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Capability"] } } } } };
    "/read/trading/{acct}/fills": { get: { responses: { 200: { content: { "application/json": components["schemas"]["AccountFills"] } } } } };
    "/read/trading/{acct}/groups": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Groups"] } } } } };
    "/read/trading/{acct}/orders": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Orders"] } } } } };
    "/read/trading/{acct}/ticket": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Ticket"] } } } } };
    "/read/trading/{acct}/trades": { get: { responses: { 200: { content: { "application/json": components["schemas"]["RoundTrips"] } } } } };
    "/read/trading/{acct}/{path}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Node"] } } } } };
    "/read/ui": { get: { responses: { 200: { content: { "application/json": components["schemas"]["WindowState"] } } } } };
    "/read/ui/capture": {};
    "/read/ui/clients": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Clients"] } } } } };
    "/read/ui/cursor": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Crosshair"] } } } } };
    "/read/ui/point": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Pointer"] } } } } };
    "/read/ui/settings": { get: { responses: { 200: { content: { "application/json": components["schemas"]["SettingValues"] } } } } };
    "/read/ui/sounds": { get: { responses: { 200: { content: { "application/json": components["schemas"]["OwnSounds"] } } } } };
    "/read/voice": { get: { responses: { 200: { content: { "application/json": components["schemas"]["VoiceList"] } } } } };
    "/read/{path}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Node"] } } } } };
    "/verb/agent/answer": {};
    "/verb/agent/cancel": {};
    "/verb/agent/config": {};
    "/verb/agent/connect": {};
    "/verb/agent/delete": {};
    "/verb/agent/detect": {};
    "/verb/agent/disconnect": {};
    "/verb/agent/edit": {};
    "/verb/agent/move": {};
    "/verb/agent/pin": {};
    "/verb/agent/prompt": {};
    "/verb/agent/rename": {};
    "/verb/agent/start": {};
    "/verb/agent/stop": {};
    "/verb/agent/unqueue": {};
    "/verb/approvals/{id}/approve": {};
    "/verb/approvals/{id}/decline": {};
    "/verb/channels/link": {};
    "/verb/channels/send": {};
    "/verb/channels/unlink": {};
    "/verb/data/cache/set": {};
    "/verb/data/dump": {};
    "/verb/data/register": {};
    "/verb/desk/{id}/chart/add_annotation": {};
    "/verb/desk/{id}/chart/add_indicator": {};
    "/verb/desk/{id}/chart/delete_object": {};
    "/verb/desk/{id}/chart/redo": {};
    "/verb/desk/{id}/chart/remove_indicator": {};
    "/verb/desk/{id}/chart/set_anchors": {};
    "/verb/desk/{id}/chart/set_provider": {};
    "/verb/desk/{id}/chart/set_symbol": {};
    "/verb/desk/{id}/chart/set_timeframe": {};
    "/verb/desk/{id}/chart/set_view": {};
    "/verb/desk/{id}/chart/set_visible_range": {};
    "/verb/desk/{id}/chart/set_width": {};
    "/verb/desk/{id}/chart/undo": {};
    "/verb/desk/{id}/chart/update_annotation": {};
    "/verb/desk/{id}/chart/update_indicator": {};
    "/verb/desk/{id}/chart/{pane}/add_annotation": {};
    "/verb/desk/{id}/chart/{pane}/add_indicator": {};
    "/verb/desk/{id}/chart/{pane}/delete_object": {};
    "/verb/desk/{id}/chart/{pane}/remove_indicator": {};
    "/verb/desk/{id}/chart/{pane}/set_anchors": {};
    "/verb/desk/{id}/chart/{pane}/set_provider": {};
    "/verb/desk/{id}/chart/{pane}/set_symbol": {};
    "/verb/desk/{id}/chart/{pane}/set_timeframe": {};
    "/verb/desk/{id}/chart/{pane}/set_view": {};
    "/verb/desk/{id}/chart/{pane}/set_visible_range": {};
    "/verb/desk/{id}/chart/{pane}/set_width": {};
    "/verb/desk/{id}/chart/{pane}/update_annotation": {};
    "/verb/desk/{id}/chart/{pane}/update_indicator": {};
    "/verb/desk/{id}/delete": {};
    "/verb/desk/{id}/indicators/check": {};
    "/verb/desk/{id}/indicators/test": {};
    "/verb/desk/{id}/indicators/write": {};
    "/verb/desk/{id}/layout/add_pane": {};
    "/verb/desk/{id}/layout/close_pane": {};
    "/verb/desk/{id}/layout/focus_pane": {};
    "/verb/desk/{id}/layout/move_pane": {};
    "/verb/desk/{id}/layout/popup": {};
    "/verb/desk/{id}/layout/remove_pane": {};
    "/verb/desk/{id}/layout/resize": {};
    "/verb/desk/{id}/layout/set_kind": {};
    "/verb/desk/{id}/layout/set_layout": {};
    "/verb/desk/{id}/layout/set_link": {};
    "/verb/desk/{id}/layout/set_sync": {};
    "/verb/desk/{id}/layouts/add": {};
    "/verb/desk/{id}/layouts/copy": {};
    "/verb/desk/{id}/layouts/order": {};
    "/verb/desk/{id}/layouts/pick": {};
    "/verb/desk/{id}/layouts/remove": {};
    "/verb/desk/{id}/layouts/rename": {};
    "/verb/desk/{id}/notes/add": {};
    "/verb/desk/{id}/rename": {};
    "/verb/desk/{id}/series/add": {};
    "/verb/desk/{id}/series/remove": {};
    "/verb/desk/{id}/switch": {};
    "/verb/desk/{id}/symbol_notes/add": {};
    "/verb/desk/{id}/symbol_notes/edit": {};
    "/verb/desk/{id}/symbol_notes/remove": {};
    "/verb/desk/{id}/watches/add": {};
    "/verb/desk/{id}/watches/clear_log": {};
    "/verb/desk/{id}/watches/clone": {};
    "/verb/desk/{id}/watches/edit": {};
    "/verb/desk/{id}/watches/pause": {};
    "/verb/desk/{id}/watches/read": {};
    "/verb/desk/{id}/watches/remove": {};
    "/verb/desk/{id}/watchlist/add": {};
    "/verb/desk/{id}/watchlist/clear": {};
    "/verb/desk/{id}/watchlist/copy": {};
    "/verb/desk/{id}/watchlist/create": {};
    "/verb/desk/{id}/watchlist/delete": {};
    "/verb/desk/{id}/watchlist/flag": {};
    "/verb/desk/{id}/watchlist/pick": {};
    "/verb/desk/{id}/watchlist/remove": {};
    "/verb/desk/{id}/watchlist/rename": {};
    "/verb/desk/{id}/watchlist/set": {};
    "/verb/desk/{id}/watchlist/unflag_all": {};
    "/verb/desk/{id}/write": {};
    "/verb/desks/new": {};
    "/verb/desks/order": {};
    "/verb/flow/hand": {};
    "/verb/flow/mark": {};
    "/verb/flow/need": {};
    "/verb/flow/open": {};
    "/verb/flow/pass": {};
    "/verb/flow/secret": {};
    "/verb/flow/take": {};
    "/verb/link/account/alias": {};
    "/verb/link/accounts/{handle}/approvals": {};
    "/verb/link/accounts/{handle}/approve": {};
    "/verb/link/data/budget": {};
    "/verb/link/data/link": {};
    "/verb/link/data/unlink": {};
    "/verb/link/plugin/oauth": {};
    "/verb/link/prefer": {};
    "/verb/link/vault/enroll_device": {};
    "/verb/link/vault/forget": {};
    "/verb/link/vault/lock": {};
    "/verb/link/vault/mint": {};
    "/verb/link/vault/prove": {};
    "/verb/link/vault/rekey": {};
    "/verb/link/vault/ttl": {};
    "/verb/link/vault/unlock": {};
    "/verb/link/vault/unlock_device": {};
    "/verb/link/venue/cancel": {};
    "/verb/link/venue/link": {};
    "/verb/link/venue/oauth": {};
    "/verb/link/venue/redetect": {};
    "/verb/link/venue/redirect": {};
    "/verb/link/venue/start": {};
    "/verb/link/venue/unlink": {};
    "/verb/plugins/disable": {};
    "/verb/plugins/enable": {};
    "/verb/plugins/install": {};
    "/verb/plugins/uninstall": {};
    "/verb/remote/forget": {};
    "/verb/remote/link": {};
    "/verb/remote/sign_out": {};
    "/verb/remote/stop": {};
    "/verb/remote/unlink": {};
    "/verb/report/send": {};
    "/verb/report/write": {};
    "/verb/trading/orders/{class}/place": {};
    "/verb/trading/orders/{class}/preview": {};
    "/verb/trading/orders/{class}/route": {};
    "/verb/trading/{acct}/account/market": {};
    "/verb/trading/{acct}/breaks/{break_id}/adopt": {};
    "/verb/trading/{acct}/draft/clear": {};
    "/verb/trading/{acct}/draft/edit": {};
    "/verb/trading/{acct}/draft/place": {};
    "/verb/trading/{acct}/draft/stage": {};
    "/verb/trading/{acct}/groups/create": {};
    "/verb/trading/{acct}/groups/merge": {};
    "/verb/trading/{acct}/groups/split": {};
    "/verb/trading/{acct}/groups/update": {};
    "/verb/trading/{acct}/orders/cancel_all": {};
    "/verb/trading/{acct}/orders/{order}/cancel": {};
    "/verb/trading/{acct}/orders/{order}/reprice": {};
    "/verb/trading/{acct}/plans/arm": {};
    "/verb/trading/{acct}/plans/disarm": {};
    "/verb/trading/{acct}/plans/discard": {};
    "/verb/trading/{acct}/plans/draft": {};
    "/verb/trading/{acct}/plans/legs/create": {};
    "/verb/trading/{acct}/plans/open": {};
    "/verb/trading/{acct}/positions/{contract}/exercise": {};
    "/verb/trading/{acct}/positions/{symbol}/close": {};
    "/verb/trading/{acct}/positions/{symbol}/reverse": {};
    "/verb/ui/captured": {};
    "/verb/ui/cursor": {};
    "/verb/ui/display_tz": {};
    "/verb/ui/gone": {};
    "/verb/ui/open": {};
    "/verb/ui/point": {};
    "/verb/ui/quit": {};
    "/verb/ui/settings/set": {};
    "/verb/ui/sheet": {};
    "/verb/ui/snapshot": {};
    "/verb/ui/sounds/add": {};
    "/verb/ui/sounds/remove": {};
    "/verb/ui/stage": {};
    "/verb/ui/window": {};
    "/verb/voice/link": {};
    "/verb/voice/unlink": {};
    "/ws/agent": {};
    "/ws/live": {};
    "/ws/market": {};
    "/ws/voice": {};
}

export interface components {
    schemas: {
        /** What a plan lets a provider do with a class. */
        Access: (("realtime" | "refused") | "delayed" | "history");
        /** What the user reads an account as. */
        AccountAlias: {
            /** The new name: not blank, 64 characters at most, no other row's. */
            alias: string;
            /** The row's handle, as `link.accounts` reads it. */
            id: string;
        };
        /** One account's book, its day, and the venue's own money and state. */
        AccountBook: {
            /** The handle. */
            account: string;
            /** The environment the account's arm reaches. */
            arm: components["schemas"]["ArmWord"];
            /** When the last refresh pass listed and reconciled the venue, an ISO 8601 UTC time. */
            as_of: (string | null);
            /** Whether the venue is open, `null` from a venue that publishes no clock. */
            clock: (components["schemas"]["VenueClock"] | null);
            day: components["schemas"]["Day"];
            /** The human halt is on: nothing of ours sends. */
            halt: boolean;
            /** The venue's own margin and liquidation state, `null` from a venue that states none. */
            margin: (components["schemas"]["Margin"] | null);
            /** The venue's own money, `null` until the venue first answers and forever on an arm with none to ask. */
            money: (components["schemas"]["Money"] | null);
            /** The dollars the working stops put at risk on the rows of ours; `null` where no row of ours has both a basis and a stop. */
            open_risk: (string | null);
            /** Until when the venue rate limits the account's reads, an ISO 8601 UTC time. */
            paused_until: (string | null);
            /** One row per symbol held, ours and the venue's. */
            positions: components["schemas"]["Position"][];
            /** The failed venue reads since the last pass where every one answered; `null` while reads succeed. */
            refresh_failed: (components["schemas"]["RefreshFailure"] | null);
            /** The venue's route list, read once per bind; `null` elsewhere. */
            routes: (components["schemas"]["VenueRoute"][] | null);
        };
        /** What `link/accounts/<handle>/{approve,approvals}` answer: the row as `link.accounts` reads it, else the node when no trusted row lists it. */
        AccountChanged: (components["schemas"]["LinkedAccount"] | components["schemas"]["Changed"]);
        /** An account's day since ET midnight (a coin's from 16:00 ET of the previous NYSE session's date). */
        AccountDay: {
            /** `pnl` over the equity the day started on; `null` until the venue answers its equity. */
            pct: (string | null);
            /** Today's P&L: what closed, the open rows and the fees made together; `null` with no fill, fee or open row. */
            pnl: (string | null);
            /** What today's executions booked against the average cost each met, gross of fees. */
            realized: (string | null);
            /** Executions that closed a lot whose basis is not stated, plus held rows with no prior close. */
            unpriced: (number | null);
        };
        /** An account's fills, ascending by `at`. */
        AccountFills: components["schemas"]["Fill"][];
        /** Where a linked account stands. */
        AccountState: ("bound" | "connecting" | "locked" | "failed" | "unbound");
        /** The accounts this device has linked, in link order. */
        Accounts: components["schemas"]["LinkedAccount"][];
        /** Who holds an order's `activate` rule until it passes. */
        ActivateHolder: ("venue" | "taji");
        /**
         * Who holds an `activate` price rule until it passes, per orderable class:
         * `venue`, `taji` (fires only while Taji runs) or `null` (refused).
         */
        Activation: {
            crypto: (components["schemas"]["ActivateHolder"] | null);
            equity: (components["schemas"]["ActivateHolder"] | null);
            future: (components["schemas"]["ActivateHolder"] | null);
            future_option: (components["schemas"]["ActivateHolder"] | null);
            option: (components["schemas"]["ActivateHolder"] | null);
        };
        /** Where an order Taji holds for a price rule stands. */
        ActivationState: ("held" | "sending" | "cancelled" | "expired" | "rejected");
        /**
         * Who authored the draft. `Agent` carries the proposal's own provenance — the
         * session that proposed it and the reason it gave — which is what the ticket
         * shows and what [`Actor::compose`] routes on. It is NOT a routing identity:
         * the gate's source key is the fixed `taji-agent` row.
         */
        Actor: ("Human" | {
            Agent: {
                /** The reason the agent gave. */
                rationale: string;
                /** The proposing agent's session. */
                session_id: string;
            };
        });
        /** Once `at` trades, the stop leg becomes `to`. */
        Adjust: {
            /** The price that, once it trades, applies `to`. */
            at: string;
            /** What the stop leg becomes. */
            to: components["schemas"]["AdjustTo"];
        };
        /** Once `at` trades, the stop leg becomes `to`. */
        AdjustAsk: {
            /** The price that, once it trades, applies `to`. */
            at: (string | number);
            /** What the stop leg becomes. */
            to: components["schemas"]["AdjustToAsk"];
        };
        /** What an [`Adjust`]ed stop leg becomes. */
        AdjustTo: ({
            /** The stop price. */
            Stop: string;
        } | {
            StopLimit: {
                /** The limit it rests at once triggered. */
                limit: string;
                /** The price that triggers it. */
                stop: string;
            };
        } | {
            TrailingStop: {
                /** The stop price it starts from. */
                stop: string;
                trail: components["schemas"]["Trail"];
            };
        });
        /** What an [`Adjust`]ed stop leg becomes. */
        AdjustToAsk: ({
            /** The stop price. */
            Stop: (string | number);
        } | {
            StopLimit: {
                /** The limit it rests at once triggered. */
                limit: (string | number);
                /** The price that triggers it. */
                stop: (string | number);
            };
        } | {
            TrailingStop: {
                /** The stop price it starts from. */
                stop: (string | number);
                trail: components["schemas"]["TrailAsk"];
            };
        });
        /**
         * A confirmed break adopted: the book moved to the venue's quantity and
         * average entry price, as the last refresh pass read them.
         */
        Adoption: {
            /** `equity`, `option`, `future` or `crypto` (another word 400): required only when Taji holds no single filled key for the instrument, and never overriding one. */
            class: (string | null);
            /** As [`OneClick`]'s. */
            one_click: (boolean | null);
            /** Why, journaled; absent or empty 409 `reason_required`. */
            reason: (string | null);
        };
        /** A linked form's act: the `https://` page its button opens. */
        AfterOpen: {
            /** The button's words, at most 40 characters. */
            label: string;
            /** An `https://` URL. */
            to: string;
        };
        /** The changes to apply to an existing annotation. Set `style` to restyle it and/or `label` to edit its caption; omit a field to leave it unchanged. */
        AgentAnnotationPatch: {
            /** Put the drawing in a named group (`{"set": "<name>"}`), or take it out (`"clear"`). Omit to leave its group unchanged. */
            group?: (components["schemas"]["ClearableLabel"] | null);
            /** Edit the annotation's caption. Send a string to set it, or the value `"clear"`-shaped object to remove it. Omit to leave the label untouched. */
            label?: (components["schemas"]["ClearableLabel"] | null);
            /** Replace the annotation's full visual style (color, opacity, width, dash); a style without `text` keeps the annotation's text rows. Omit to leave styling unchanged. */
            style?: (components["schemas"]["AgentStyle"] | null);
            /** The drawing's paint order among the chart's drawings: a higher `z_index` draws over a lower one (the chart's Visual order). Omit to leave it unchanged. */
            z_index?: (number | null);
        };
        /** The layout's shape: `single` (1 pane), `two_col` (2 side-by-side), `two_row` (2 stacked), `three_col` (3 side-by-side), `left_major_right_stacked` (1 large left + 2 stacked right), `quad_grid` (2×2). Slots are its stacks in reading order from 0. */
        AgentLayoutPreset: ("single" | "two_col" | "two_row" | "three_col" | "left_major_right_stacked" | "quad_grid");
        /** How thick the line/border is drawn. `thin` is a 1px hairline, `medium` (the usual default) is 2px, `thick` is 3px. Choose by emphasis; there is no free-form pixel value. */
        AgentLineWidth: ("thin" | "medium" | "thick");
        /** An agent the Agent panel offers. */
        AgentOffer: {
            /** `claude`, `codex`, `antigravity`, `grok`, `cursor` or `muse`. */
            id: string;
            /** Whether the vendor's CLI is on `PATH`, and for the first two Node 22 or later. */
            installed: boolean;
            /** Whether it is the last Desk's agent (`false` on all before the Agent panel has opened). */
            last: boolean;
            /** The agent's name as the panel shows it. */
            name: string;
            /** The sentence when not `installed`, else `null`. */
            why: (string | null);
        };
        /** Every agent the Agent panel offers. */
        AgentOffers: components["schemas"]["AgentOffer"][];
        /** What the pane shows: `chart`, `ladder` (the focused chart's price ladder), `book` (the account's equity, positions and orders), `watchlist`, `details` (the watchlist's picked row), `alerts`, `notes`, `chain` (the option chain), `ticket` (the order ticket), `table` (the focused chart's bars and indicators as a table), `news` (headlines for a symbol), `financials` (statements, ratios and executives), `filings` (SEC filings, holdings, stakes and insiders), `calendar`, `screener`, `agent` (the conversation), or an enabled plugin's pane kind, `<plugin>.<word>`. Only a `chart` pane takes `symbol`, `timeframe` and `window`. */
        AgentPaneKind: (("chart" | "ladder" | "book" | "watchlist" | "alerts" | "notes" | "calendar" | "screener") | "details" | "chain" | "ticket" | "table" | "news" | "financials" | "filings" | "agent" | string);
        /** Where the pane lands against the anchor: `left`, `right`, `above` or `below` halves the anchor's stack, the pane on that side (a half under a pane's least size cannot split: `no_room`; in the canvas's 24 lines, columns by rows, a chart takes 6x6, a ladder 5x7, a book 7x4, a chain 9x7, any other kind 3x3); `tab` adds it to the anchor's stack as its active tab. */
        AgentPanePosition: ("left" | "right" | "above" | "below" | "tab");
        /** The MCP bridge beside this binary and the platforms registered with it. */
        AgentRegistration: {
            /** The absolute path of the `taji-mcp` beside this binary (`taji-mcp.exe` on Windows), `TAJI_BRIDGE` overriding. */
            bridge: string;
            /** The first request on the `agent` token, the MCP bridge's, to this state dir (RFC3339 UTC), `null` before one. */
            first_at: (string | null);
            /**
             * One row per platform `taji-register list` finds, read at boot, after each verb and on `detect`
             * and held between: a read never spawns. `null` where there is no `taji-register` beside this
             * binary (`TAJI_REGISTER` overriding).
             */
            platforms: (components["schemas"]["Platform"][] | null);
        };
        /** The bridge, its platforms and the chats open on the running agent. */
        AgentSetup: {
            /** The absolute path of the `taji-mcp` beside this binary (`taji-mcp.exe` on Windows), `TAJI_BRIDGE` overriding. */
            bridge: string;
            /** The first request on the `agent` token, the MCP bridge's, to this state dir (RFC3339 UTC), `null` before one. */
            first_at: (string | null);
            /**
             * Every chat open on the running adapter that was asked or loaded, highest precedence first,
             * then by session; `[]` while no agent runs.
             */
            hands: components["schemas"]["Hand"][];
            /**
             * One row per platform `taji-register list` finds, read at boot, after each verb and on `detect`
             * and held between: a read never spawns. `null` where there is no `taji-register` beside this
             * binary (`TAJI_REGISTER` overriding).
             */
            platforms: (components["schemas"]["Platform"][] | null);
        };
        /** The panel closed. */
        AgentStopped: {
            /** `false` when a channel's turn was left running: the phone is still waiting on its answer. */
            stopped: boolean;
        };
        /** The visual style of an annotation: its color, how opaque it is, how thick its line is, and its dash pattern. */
        AgentStyle: {
            /** The stroke/fill color as a CSS-style hex string `#RRGGBB` (e.g. `#3b82f6` for blue) or a basic color name (`red`, `green`, `blue`, `orange`, `yellow`, `purple`, `cyan`, `magenta`, `white`, `black`, `gray`). The leading `#` is optional for hex. Alpha is NOT part of the color — use the separate `opacity` field to fade the whole annotation. */
            color: string;
            /** Stroke dash pattern: `solid` (unbroken), `dashed` (long dashes), or `dotted` (short dots). */
            line_style: components["schemas"]["AnnotationLineStyle"];
            /** How opaque the whole annotation is, from 0.0 (invisible) to 1.0 (fully solid). Use a reduced value (e.g. 0.5) to de-emphasize a drawing. This fades the entire annotation uniformly; it is independent of the `color`. */
            opacity: number;
            /** A `note`'s or `callout`'s text settings: font, colors, border, wrap, name and the intervals it shows on. Omit for the tool's defaults. */
            text?: (components["schemas"]["TextStyle"] | null);
            /** Line/border thickness — `thin`, `medium`, or `thick`. See the width type for the pixel mapping. */
            width: components["schemas"]["AgentLineWidth"];
        };
        /** A frozen historical time window in UTC seconds (inclusive). The pane shows this range as a static exhibit: bars come from the historical corpus, nothing streams, the view is anchored to [start, end + one window-length of forward outcome], and a date-range badge marks it. The window must lie inside the symbol's available history — an out-of-range window is REJECTED with the available extent (`range_unavailable`), never clamped. */
        AgentWindow: {
            /** Window end in UTC seconds (inclusive). Must be after `start_utc`. */
            end_utc: number;
            /** Short outcome caption rendered on the pane's badge after the date range (≤48 chars). ALWAYS label evidence windows with what happened next, computed from the match's forward stats — e.g. "+1.3% in 80 bars" or "the bear case: −3.9%" — so each exhibit is self-describing at a glance. Omit for no caption. */
            label?: (string | null);
            /** Window start in UTC seconds (inclusive). */
            start_utc: number;
        };
        /**
         * One condition of an alert: a price level, a move, a drawing's level or an
         * indicator's, by the members it states.
         */
        AlertCondition: {
            /** A move's closed bars back, 1-300. */
            bars?: (number | null);
            /** An annotation's id on the Desk: the level is the drawing's, computed each poll. */
            drawing?: (string | null);
            /** An indicator's plot the condition reads in place of the price; absent, `"price"`. */
            of?: (components["schemas"]["OperandAsk"] | null);
            /** A level, or a channel's lower edge: a positive number, `"price"` or an indicator's plot. */
            price?: (components["schemas"]["OperandAsk"] | null);
            /** A channel's upper edge, as `price` is. */
            upper?: (components["schemas"]["OperandAsk"] | null);
            /** A move's size, in price or for `_pct` words in percent of the close `bars` back (at least 0.01). */
            value?: (number | null);
            /** `crosses`, `crosses_up`, `crosses_down`, `above`, `below`, `entering_channel`, `exiting_channel`, `inside_channel`, `outside_channel`, `moving_up`, `moving_down`, `moving_up_pct` or `moving_down_pct`. */
            when?: (components["schemas"]["When"] | null);
        };
        /** An edit of one watch: the members to change over its own. */
        AlertEdit: {
            /** One more condition, a price's or a move's, both holding on one poll. */
            and?: (components["schemas"]["AlertCondition"][] | null);
            /** A move's closed bars back, 1-300. */
            bars?: (number | null);
            /** The instant's calendar: `us-equities` (the default), `cme-equity-index-futures`, `cme-globex`, `cme-grains`, `cme-livestock` or `cme-crypto`. */
            calendar?: (components["schemas"]["SessionCalendar"] | null);
            /** An annotation's id on the Desk: the level is the drawing's, computed each poll. */
            drawing?: (string | null);
            /** A UTC second after now; `null` Open-ended. Past it the alert is `expired`. */
            expires_utc?: (number | null);
            /** An instant on a session calendar in place of a level: `{"kind": "et_wall", "hour", "minute"}`, `et_wall_repeating`, `before_session_end` or `before_session_end_repeating`. */
            fire?: (components["schemas"]["AlertFireAsk"] | null);
            /** The watch's id, a UUID. */
            id: string;
            /** The interval word a move, a drawing or an indicator is counted in; absent, the chart pane's. */
            interval?: (string | null);
            /** What a fire says; empty, the default. */
            message?: (string | null);
            /** The alert's name. */
            name?: (string | null);
            /** How the window tells the user. */
            notify?: (components["schemas"]["NotifyKeys"] | null);
            /** An indicator's plot the condition reads in place of the price; absent, `"price"`. */
            of?: (components["schemas"]["OperandAsk"] | null);
            /** A level, or a channel's lower edge: a positive number, `"price"` or an indicator's plot. */
            price?: (components["schemas"]["OperandAsk"] | null);
            /** The session its spot drains in and a drawing's or an indicator's bars are read in: `regular`, `extended` or `24h`; absent, the chart's. */
            session?: (components["schemas"]["BarSession"] | null);
            /** The item watched, `kind:key`; a drawing's absent is the symbol holding it. */
            symbol?: (string | null);
            /** `once` (the default: one fire, then `triggered`) or `every` (a level's alone: at most once a minute while the condition holds). */
            trigger?: (components["schemas"]["Repeat"] | null);
            /** A channel's upper edge, as `price` is. */
            upper?: (components["schemas"]["OperandAsk"] | null);
            /** A move's size, in price or for `_pct` words in percent of the close `bars` back (at least 0.01). */
            value?: (number | null);
            /** `crosses`, `crosses_up`, `crosses_down`, `above`, `below`, `entering_channel`, `exiting_channel`, `inside_channel`, `outside_channel`, `moving_up`, `moving_down`, `moving_up_pct` or `moving_down_pct`. */
            when?: (components["schemas"]["When"] | null);
        };
        /**
         * When an alert fires, on session days only.
         *
         * Four forms, and none reduces to another: an entry anchored to the CLOSE moves
         * on a half day, structurally; one anchored to a wall-clock ET time does not;
         * and a sweep that must re-fire while terminals are still arriving needs a
         * RECURRING one. A single "offset from open" form would silently mis-fire the
         * first two on every early close.
         *
         * Not a free-form cron: a schedule the venue cannot reason about is a schedule
         * it cannot half-day-adjust.
         */
        AlertFire: ({
            kind: "before_session_end";
            /** Minutes before the session's close; negative is after it. */
            minutes: number;
        } | {
            /** Minutes between fires, above 0. */
            every_minutes: number;
            kind: "before_session_end_repeating";
            /** Minutes before the session's close the first fire lands; negative is after it. */
            minutes: number;
            /** Minutes before the session's close the last fire is at or before; negative is after it. */
            until_before_session_end: number;
        } | {
            /** The ET wall-clock hour, 0 to 23. */
            hour: number;
            kind: "et_wall";
            /** The ET wall-clock minute, 0 to 59. */
            minute: number;
        } | {
            /** Minutes between fires, above 0. */
            every_minutes: number;
            /** The ET wall-clock hour of the first fire, 0 to 23. */
            hour: number;
            kind: "et_wall_repeating";
            /** The ET wall-clock minute of the first fire, 0 to 59. */
            minute: number;
            /** Minutes before the session's close the last fire is at or before; negative is after it. */
            until_before_session_end: number;
        });
        /**
         * When an alert fires, on session days only.
         *
         * Four forms, and none reduces to another: an entry anchored to the CLOSE moves
         * on a half day, structurally; one anchored to a wall-clock ET time does not;
         * and a sweep that must re-fire while terminals are still arriving needs a
         * RECURRING one. A single "offset from open" form would silently mis-fire the
         * first two on every early close.
         *
         * Not a free-form cron: a schedule the venue cannot reason about is a schedule
         * it cannot half-day-adjust.
         */
        AlertFireAsk: ({
            kind: "before_session_end";
            /** Minutes before the session's close; negative is after it. */
            minutes: number;
        } | {
            /** Minutes between fires, above 0. */
            every_minutes: number;
            kind: "before_session_end_repeating";
            /** Minutes before the session's close the first fire lands; negative is after it. */
            minutes: number;
            /** Minutes before the session's close the last fire is at or before; negative is after it. */
            until_before_session_end: number;
        } | {
            /** The ET wall-clock hour, 0 to 23. */
            hour: number;
            kind: "et_wall";
            /** The ET wall-clock minute, 0 to 59. */
            minute: number;
        } | {
            /** Minutes between fires, above 0. */
            every_minutes: number;
            /** The ET wall-clock hour of the first fire, 0 to 23. */
            hour: number;
            kind: "et_wall_repeating";
            /** The ET wall-clock minute of the first fire, 0 to 59. */
            minute: number;
            /** Minutes before the session's close the last fire is at or before; negative is after it. */
            until_before_session_end: number;
        });
        /**
         * An alert's members: what `watches/add` takes, and what `watches/edit` changes over the watch's own (`null` clears one).
         * A level states `symbol`, `when` and `price` (a channel's `upper` too); a move `when`, `value`, `bars` and `interval`; a
         * drawing `drawing` and `when`; an indicator's condition `of` or a plot for a bound; an instant `fire` and `calendar`.
         */
        AlertSpec: {
            /** One more condition, a price's or a move's, both holding on one poll. */
            and?: (components["schemas"]["AlertCondition"][] | null);
            /** A move's closed bars back, 1-300. */
            bars?: (number | null);
            /** The instant's calendar: `us-equities` (the default), `cme-equity-index-futures`, `cme-globex`, `cme-grains`, `cme-livestock` or `cme-crypto`. */
            calendar?: (components["schemas"]["SessionCalendar"] | null);
            /** An annotation's id on the Desk: the level is the drawing's, computed each poll. */
            drawing?: (string | null);
            /** A UTC second after now; `null` Open-ended. Past it the alert is `expired`. */
            expires_utc?: (number | null);
            /** An instant on a session calendar in place of a level: `{"kind": "et_wall", "hour", "minute"}`, `et_wall_repeating`, `before_session_end` or `before_session_end_repeating`. */
            fire?: (components["schemas"]["AlertFireAsk"] | null);
            /** The interval word a move, a drawing or an indicator is counted in; absent, the chart pane's. */
            interval?: (string | null);
            /** What a fire says; empty, the default. */
            message?: (string | null);
            /** The alert's name. */
            name?: (string | null);
            /** How the window tells the user. */
            notify?: (components["schemas"]["NotifyKeys"] | null);
            /** An indicator's plot the condition reads in place of the price; absent, `"price"`. */
            of?: (components["schemas"]["OperandAsk"] | null);
            /** A level, or a channel's lower edge: a positive number, `"price"` or an indicator's plot. */
            price?: (components["schemas"]["OperandAsk"] | null);
            /** The session its spot drains in and a drawing's or an indicator's bars are read in: `regular`, `extended` or `24h`; absent, the chart's. */
            session?: (components["schemas"]["BarSession"] | null);
            /** The item watched, `kind:key`; a drawing's absent is the symbol holding it. */
            symbol?: (string | null);
            /** `once` (the default: one fire, then `triggered`) or `every` (a level's alone: at most once a minute while the condition holds). */
            trigger?: (components["schemas"]["Repeat"] | null);
            /** A channel's upper edge, as `price` is. */
            upper?: (components["schemas"]["OperandAsk"] | null);
            /** A move's size, in price or for `_pct` words in percent of the close `bars` back (at least 0.01). */
            value?: (number | null);
            /** `crosses`, `crosses_up`, `crosses_down`, `above`, `below`, `entering_channel`, `exiting_channel`, `inside_channel`, `outside_channel`, `moving_up`, `moving_down`, `moving_up_pct` or `moving_down_pct`. */
            when?: (components["schemas"]["When"] | null);
        };
        /**
         * An algo working a limit, and its parameters. A member left out is the
         * venue's default. A time is a UTC second, today's where the venue takes a
         * time of day alone; a share of volume a fraction of the market's volume
         * (the venue validates its range); a size the order's
         * units.
         */
        Algo: ({
            priority?: (components["schemas"]["AlgoPriority"] | null);
            strategy: "adaptive";
        } | {
            /** It keeps working past `end_utc` until filled. */
            allow_past_end?: (boolean | null);
            /** When the algo ends, in Unix seconds (UTC). */
            end_utc?: (number | null);
            /** The most of the market's volume it takes, a fraction. */
            max_volume_share?: (string | null);
            /** It never takes liquidity. */
            no_take_liquidity?: (boolean | null);
            /** It speeds up when the market moves its way. */
            speed_up?: (boolean | null);
            /** When the algo starts, in Unix seconds (UTC). */
            start_utc?: (number | null);
            strategy: "vwap";
        } | {
            /** It keeps working past `end_utc` until filled. */
            allow_past_end?: (boolean | null);
            /** When the algo ends, in Unix seconds (UTC). */
            end_utc?: (number | null);
            pricing?: (components["schemas"]["TwapPricing"] | null);
            /** When the algo starts, in Unix seconds (UTC). */
            start_utc?: (number | null);
            strategy: "twap";
        } | {
            /** When the algo ends, in Unix seconds (UTC). */
            end_utc?: (number | null);
            /** It never takes liquidity. */
            no_take_liquidity?: (boolean | null);
            /** When the algo starts, in Unix seconds (UTC). */
            start_utc?: (number | null);
            strategy: "percent_of_volume";
            /** The share of the market's volume it works, a fraction. */
            volume_share?: (string | null);
        } | {
            /** It keeps working past `end_utc` until filled. */
            allow_past_end?: (boolean | null);
            /** When the algo ends, in Unix seconds (UTC). */
            end_utc?: (number | null);
            /** It tries to fill by the end of the day. */
            force_completion?: (boolean | null);
            /** The most of the market's volume it takes, a fraction. */
            max_volume_share?: (string | null);
            risk_aversion?: (components["schemas"]["RiskAversion"] | null);
            /** When the algo starts, in Unix seconds (UTC). */
            start_utc?: (number | null);
            strategy: "arrival_price";
        } | {
            /** It tries to fill by the end of the day. */
            force_completion?: (boolean | null);
            /** The most of the market's volume it takes, a fraction. */
            max_volume_share?: (string | null);
            risk_aversion?: (components["schemas"]["RiskAversion"] | null);
            /** When the algo starts, in Unix seconds (UTC). */
            start_utc?: (number | null);
            strategy: "close_price";
        } | {
            /** It keeps working past `end_utc` until filled. */
            allow_past_end?: (boolean | null);
            /** The size shown, randomized by the venue. */
            display_size?: (string | null);
            /** When the algo ends, in Unix seconds (UTC). */
            end_utc?: (number | null);
            /** When the algo starts, in Unix seconds (UTC). */
            start_utc?: (number | null);
            strategy: "dark_ice";
        } | {
            /** It catches up when behind its schedule. */
            catch_up?: (boolean | null);
            /** The size of each slice. */
            component_size?: (string | null);
            /** When the algo ends, in Unix seconds (UTC). */
            end_utc?: (number | null);
            /** The clearing's give-up number. */
            give_up?: (number | null);
            /** Seconds between slices. */
            interval_secs?: (number | null);
            /** The slice size varies by up to 55%. */
            randomize_size?: (boolean | null);
            /** The interval varies by up to 20%. */
            randomize_time?: (boolean | null);
            /** When the algo starts, in Unix seconds (UTC). */
            start_utc?: (number | null);
            strategy: "ad";
            /** Each slice waits for the last to fill. */
            wait_for_fill?: (boolean | null);
        } | {
            /** The size of each slice. */
            component_size?: (string | null);
            /** When the algo ends, in Unix seconds (UTC). */
            end_utc?: (number | null);
            /** Seconds between slices. */
            interval_secs?: (number | null);
            /** The order each slice goes out as. */
            slice_order?: (components["schemas"]["SliceOrder"] | null);
            /** When the algo starts, in Unix seconds (UTC). */
            start_utc?: (number | null);
            strategy: "accu_distr";
        } | {
            /** When the algo ends, in Unix seconds (UTC). */
            end_utc?: (number | null);
            /** The most of the market's volume it takes, a fraction. */
            max_volume_share?: (string | null);
            /** The least share of volume it works, a fraction. */
            min_volume_share?: (string | null);
            /** It never takes liquidity. */
            no_take_liquidity?: (boolean | null);
            /** When the algo starts, in Unix seconds (UTC). */
            start_utc?: (number | null);
            strategy: "pct_vol_px";
            /** The share of the market's volume it works, a fraction. */
            volume_share?: (string | null);
            /** How much `volume_share` changes as the price moves. */
            volume_share_change?: (string | null);
        } | {
            /** When the algo ends, in Unix seconds (UTC). */
            end_utc?: (number | null);
            /** The share of volume it ends at, a fraction. */
            end_volume_share?: (string | null);
            /** It never takes liquidity. */
            no_take_liquidity?: (boolean | null);
            /** When the algo starts, in Unix seconds (UTC). */
            start_utc?: (number | null);
            /** The share of volume it starts at, a fraction. */
            start_volume_share?: (string | null);
            strategy: "pct_vol_sz";
        } | {
            /** When the algo ends, in Unix seconds (UTC). */
            end_utc?: (number | null);
            /** The share of volume it ends at, a fraction. */
            end_volume_share?: (string | null);
            /** It never takes liquidity. */
            no_take_liquidity?: (boolean | null);
            /** When the algo starts, in Unix seconds (UTC). */
            start_utc?: (number | null);
            /** The share of volume it starts at, a fraction. */
            start_volume_share?: (string | null);
            strategy: "pct_vol_tm";
        } | {
            /** It tries to fill by the end of the day. */
            force_completion?: (boolean | null);
            /** The most of the market's volume it takes, a fraction. */
            max_volume_share?: (string | null);
            risk_aversion?: (components["schemas"]["RiskAversion"] | null);
            strategy: "balance_impact_risk";
        } | {
            /** The most of the market's volume it takes, a fraction. */
            max_volume_share?: (string | null);
            strategy: "min_impact";
        });
        /**
         * An algo working a limit, and its parameters. A member left out is the
         * venue's default. A time is a UTC second, today's where the venue takes a
         * time of day alone; a share of volume a fraction of the market's volume
         * (the venue validates its range); a size the order's
         * units.
         */
        AlgoAsk: ({
            priority?: (components["schemas"]["AlgoPriority"] | null);
            strategy: "adaptive";
        } | {
            /** It keeps working past `end_utc` until filled. */
            allow_past_end?: (boolean | null);
            /** When the algo ends, in Unix seconds (UTC). */
            end_utc?: (number | null);
            /** The most of the market's volume it takes, a fraction. */
            max_volume_share?: (string | number | null);
            /** It never takes liquidity. */
            no_take_liquidity?: (boolean | null);
            /** It speeds up when the market moves its way. */
            speed_up?: (boolean | null);
            /** When the algo starts, in Unix seconds (UTC). */
            start_utc?: (number | null);
            strategy: "vwap";
        } | {
            /** It keeps working past `end_utc` until filled. */
            allow_past_end?: (boolean | null);
            /** When the algo ends, in Unix seconds (UTC). */
            end_utc?: (number | null);
            pricing?: (components["schemas"]["TwapPricing"] | null);
            /** When the algo starts, in Unix seconds (UTC). */
            start_utc?: (number | null);
            strategy: "twap";
        } | {
            /** When the algo ends, in Unix seconds (UTC). */
            end_utc?: (number | null);
            /** It never takes liquidity. */
            no_take_liquidity?: (boolean | null);
            /** When the algo starts, in Unix seconds (UTC). */
            start_utc?: (number | null);
            strategy: "percent_of_volume";
            /** The share of the market's volume it works, a fraction. */
            volume_share?: (string | number | null);
        } | {
            /** It keeps working past `end_utc` until filled. */
            allow_past_end?: (boolean | null);
            /** When the algo ends, in Unix seconds (UTC). */
            end_utc?: (number | null);
            /** It tries to fill by the end of the day. */
            force_completion?: (boolean | null);
            /** The most of the market's volume it takes, a fraction. */
            max_volume_share?: (string | number | null);
            risk_aversion?: (components["schemas"]["RiskAversion"] | null);
            /** When the algo starts, in Unix seconds (UTC). */
            start_utc?: (number | null);
            strategy: "arrival_price";
        } | {
            /** It tries to fill by the end of the day. */
            force_completion?: (boolean | null);
            /** The most of the market's volume it takes, a fraction. */
            max_volume_share?: (string | number | null);
            risk_aversion?: (components["schemas"]["RiskAversion"] | null);
            /** When the algo starts, in Unix seconds (UTC). */
            start_utc?: (number | null);
            strategy: "close_price";
        } | {
            /** It keeps working past `end_utc` until filled. */
            allow_past_end?: (boolean | null);
            /** The size shown, randomized by the venue. */
            display_size?: (string | number | null);
            /** When the algo ends, in Unix seconds (UTC). */
            end_utc?: (number | null);
            /** When the algo starts, in Unix seconds (UTC). */
            start_utc?: (number | null);
            strategy: "dark_ice";
        } | {
            /** It catches up when behind its schedule. */
            catch_up?: (boolean | null);
            /** The size of each slice. */
            component_size?: (string | number | null);
            /** When the algo ends, in Unix seconds (UTC). */
            end_utc?: (number | null);
            /** The clearing's give-up number. */
            give_up?: (number | null);
            /** Seconds between slices. */
            interval_secs?: (number | null);
            /** The slice size varies by up to 55%. */
            randomize_size?: (boolean | null);
            /** The interval varies by up to 20%. */
            randomize_time?: (boolean | null);
            /** When the algo starts, in Unix seconds (UTC). */
            start_utc?: (number | null);
            strategy: "ad";
            /** Each slice waits for the last to fill. */
            wait_for_fill?: (boolean | null);
        } | {
            /** The size of each slice. */
            component_size?: (string | number | null);
            /** When the algo ends, in Unix seconds (UTC). */
            end_utc?: (number | null);
            /** Seconds between slices. */
            interval_secs?: (number | null);
            /** The order each slice goes out as. */
            slice_order?: (components["schemas"]["SliceOrder"] | null);
            /** When the algo starts, in Unix seconds (UTC). */
            start_utc?: (number | null);
            strategy: "accu_distr";
        } | {
            /** When the algo ends, in Unix seconds (UTC). */
            end_utc?: (number | null);
            /** The most of the market's volume it takes, a fraction. */
            max_volume_share?: (string | number | null);
            /** The least share of volume it works, a fraction. */
            min_volume_share?: (string | number | null);
            /** It never takes liquidity. */
            no_take_liquidity?: (boolean | null);
            /** When the algo starts, in Unix seconds (UTC). */
            start_utc?: (number | null);
            strategy: "pct_vol_px";
            /** The share of the market's volume it works, a fraction. */
            volume_share?: (string | number | null);
            /** How much `volume_share` changes as the price moves. */
            volume_share_change?: (string | number | null);
        } | {
            /** When the algo ends, in Unix seconds (UTC). */
            end_utc?: (number | null);
            /** The share of volume it ends at, a fraction. */
            end_volume_share?: (string | number | null);
            /** It never takes liquidity. */
            no_take_liquidity?: (boolean | null);
            /** When the algo starts, in Unix seconds (UTC). */
            start_utc?: (number | null);
            /** The share of volume it starts at, a fraction. */
            start_volume_share?: (string | number | null);
            strategy: "pct_vol_sz";
        } | {
            /** When the algo ends, in Unix seconds (UTC). */
            end_utc?: (number | null);
            /** The share of volume it ends at, a fraction. */
            end_volume_share?: (string | number | null);
            /** It never takes liquidity. */
            no_take_liquidity?: (boolean | null);
            /** When the algo starts, in Unix seconds (UTC). */
            start_utc?: (number | null);
            /** The share of volume it starts at, a fraction. */
            start_volume_share?: (string | number | null);
            strategy: "pct_vol_tm";
        } | {
            /** It tries to fill by the end of the day. */
            force_completion?: (boolean | null);
            /** The most of the market's volume it takes, a fraction. */
            max_volume_share?: (string | number | null);
            risk_aversion?: (components["schemas"]["RiskAversion"] | null);
            strategy: "balance_impact_risk";
        } | {
            /** The most of the market's volume it takes, a fraction. */
            max_volume_share?: (string | number | null);
            strategy: "min_impact";
        });
        /** An adaptive algo's urgency. */
        AlgoPriority: ("urgent" | "normal" | "patient");
        /**
         * The closed-trade analytics a seat report states. Decimals
         * as text, full precision.
         */
        Analytics: {
            /** The cumulative `pnl` after each closed trade, by `closed_at`, from 0. */
            curve: components["schemas"]["Point"][];
            drawdowns: components["schemas"]["Drawdown"][];
            /** `net / trades`, `null` without trades. */
            expectancy: (string | null);
            /** The sum of the closed trades' stated fees, a positive cost; `null` when none states one. */
            fees: (string | null);
            /** Negative or zero. */
            gross_loss: string;
            /** The sum of the winning trades' `pnl`. */
            gross_profit: string;
            /** Closed trades with a negative `pnl`. */
            losses: number;
            /** The deepest of `drawdowns`: `0` with trades and none, `null` with no trades. */
            max_drawdown: (string | null);
            /** `gross_profit` plus `gross_loss`. */
            net: string;
            /** `gross_profit / |gross_loss|`, `null` without a loss. */
            profit_factor: (string | null);
            /** The average win over the average loss, `null` without either. */
            reward_risk: (string | null);
            /** Closed trades with a `pnl`; `unpriced` the closed ones without. */
            trades: number;
            /** Closed trades with no `pnl`. */
            unpriced: number;
            /** `wins` over `trades`, percent profitable. */
            win_rate: (string | null);
            /** A zero `pnl` is neither a win nor a loss. */
            wins: number;
        };
        /** A point or interval the annotation is pinned to in chart space. Choose the variant by `kind`: `time_price` (a point at a time AND a price), `price_only` (a price level, any time), `time_only` (a moment in time, any price), or `time_range` (a time interval). `time` values are UTC seconds; `price` values are in the symbol's quote currency. */
        Anchor: ({
            kind: "time_price";
            /** Price component, in the symbol's quote currency. Bounded to [0, 1e12]; strictly-positive enforcement is applied by the ingest gate. */
            price: number;
            /** Time component, in UTC seconds since the Unix epoch. Bounded to roughly the years 1900..2200 — a finite window that blocks `f64` overflow, not a data-availability claim. */
            time: number;
        } | {
            kind: "time_only";
            /** Time, in UTC seconds since the Unix epoch (years ~1900..2200). */
            time: number;
        } | {
            kind: "price_only";
            /** Price, in the symbol's quote currency. Bounded to [0, 1e12]; strictly-positive enforcement is applied by the ingest gate. */
            price: number;
        } | {
            /** Interval end, in UTC seconds (years ~1900..2200). Must be later than `start`. */
            end: number;
            kind: "time_range";
            /** Interval start, in UTC seconds (years ~1900..2200). Must be earlier than `end` (checked by the ingest gate). */
            start: number;
        });
        /** A drawing's geometry set whole. */
        Anchoring: {
            /** The new anchor geometry. Its `kind` MUST match the target annotation's shape: `horizontal` (a price level), `trendline` (two endpoints), or `rectangle` (two opposite corners). */
            anchors: components["schemas"]["AnnotationAnchors"];
            /** The id of the annotation to move/reshape, as learned from the chart read model. Must be a live annotation whose shape matches `anchors`. */
            id: string;
            /** The numeric id of the chart pane the annotation lives on, as learned from the chart read model. This selects which pane (and thus which symbol's chart) the edit is resolved against. */
            pane_id?: number;
        };
        /** New absolute anchor geometry for an existing annotation, in chart {time, price} coordinates. The `kind` MUST match the target annotation's shape (each annotation kind takes the same-named anchors); a mismatch is rejected. Only the anchors change — a trendline's extend flags, a fib's levels, a position's side, plus style, label, scope, and z-order are left untouched. */
        AnnotationAnchors: ({
            kind: "horizontal";
            payload: {
                /** The new price level for the horizontal line (a `price_only` anchor). */
                anchor: components["schemas"]["Anchor"];
            };
        } | {
            kind: "trendline";
            payload: {
                /** The trendline's first endpoint (a `time_price` anchor with both a time and a price). */
                a: components["schemas"]["Anchor"];
                /** The trendline's second endpoint (a `time_price` anchor); must differ from `a`. */
                b: components["schemas"]["Anchor"];
            };
        } | {
            kind: "rectangle";
            payload: {
                /** One corner of the rectangle (a `time_price` anchor with both a time and a price). */
                a: components["schemas"]["Anchor"];
                /** The opposite corner (a `time_price` anchor); must differ from `a` on both axes. */
                b: components["schemas"]["Anchor"];
            };
        } | {
            kind: "vertical";
            payload: {
                /** The new moment for the vertical line (a `time_only` anchor). */
                anchor: components["schemas"]["Anchor"];
            };
        } | {
            kind: "fib_retracement";
            payload: {
                /** The swing's new start, ratio 0 (a `time_price` anchor). */
                a: components["schemas"]["Anchor"];
                /** The swing's new end, ratio 1 (a `time_price` anchor); its price must differ from `a`'s. */
                b: components["schemas"]["Anchor"];
            };
        } | {
            kind: "text";
            payload: {
                /** The note's new point (a `time_price` anchor). */
                anchor: components["schemas"]["Anchor"];
            };
        } | {
            kind: "position";
            payload: {
                /** The new right edge (a `time_only` anchor), later than `entry`'s time. */
                end: components["schemas"]["Anchor"];
                /** The new left edge and entry price (a `time_price` anchor). */
                entry: components["schemas"]["Anchor"];
                /** The new stop price, on the position's stop side of the entry. */
                stop: number;
                /** The new target price, on the position's target side of the entry. */
                target: number;
            };
        } | {
            kind: "drawing";
            payload: {
                /** The drawing's new points (`time_price` anchors), as many as its tool takes. */
                points: components["schemas"]["Anchor"][];
            };
        });
        /** A drawing's style or label changed. */
        AnnotationEdit: {
            /** The id of the annotation to change, as learned from the chart read model. Must be a live object. */
            id: string;
            /** The numeric id of the chart pane the annotation lives on, as learned from the chart read model. This selects which pane (and thus which symbol's chart) the edit is resolved against. */
            pane_id?: number;
            /** The fields to change: a new `style` and/or a `label` edit. Omit a field to leave it unchanged. */
            patch: components["schemas"]["AgentAnnotationPatch"];
        };
        /** How a line or border is stroked: `solid` (a continuous unbroken line), `dashed` (a long-dash pattern), or `dotted` (a short-dot pattern). */
        AnnotationLineStyle: ("solid" | "dashed" | "dotted");
        /** Which shape to draw on the chart. `horizontal` is a full-width price line at one price level. `trendline` is a segment between two time/price anchors, optionally extended to a viewport edge. `rectangle` is an axis-aligned box spanning two opposite time/price corners. `vertical` is a full-height line at one moment in time. `fib_retracement` is a Fibonacci retracement: price levels at ratios of the move between two time/price anchors. `text` is a note at one time/price point whose content is the top-level `label`. `position` is a long or short position: an entry with a stop and a target over a time span. `drawing` is any other drawing tool, named by `payload.tool`, over its time/price `points`. The shape-specific fields live under `payload`. */
        AnnotationPrimitive: ({
            kind: "horizontal";
            payload: components["schemas"]["HorizontalV1"];
        } | {
            kind: "trendline";
            payload: components["schemas"]["TrendlineV1"];
        } | {
            kind: "rectangle";
            payload: components["schemas"]["RectangleV1"];
        } | {
            kind: "vertical";
            payload: components["schemas"]["VerticalV1"];
        } | {
            kind: "fib_retracement";
            payload: components["schemas"]["FibRetracementV1"];
        } | {
            kind: "text";
            payload: components["schemas"]["TextV1"];
        } | {
            kind: "position";
            payload: components["schemas"]["PositionV1"];
        } | {
            kind: "drawing";
            payload: components["schemas"]["DrawingV1"];
        });
        /** How widely the annotation is shared. `desk` (the common choice) shows it on every chart pane in the current desk. `global` shows it across all desks. `pane` pins it to a single pane (supply that pane's numeric id). When unsure, use `desk`. */
        AnnotationScope: ({
            kind: "pane";
            /**
             * The pane's numeric id. The explicit `max` keeps the schema's admitted
             * range identical to the Rust `u32` serde admits — without it the schema
             * (`minimum: 0`, no max) would accept `> u32::MAX`, which then fails the
             * typed decode with an unlocatable error instead of a clean schema-layer
             * `/scope/pane_id` rejection.
             */
            pane_id: number;
        } | {
            kind: "desk";
        } | {
            kind: "global";
        });
        /**
         * What a verb answers: `direct`, its 200 holds the answer; `changes`, a 202
         * naming the node whose `changed` frame carries the outcome.
         */
        Answers: ("direct" | "changes");
        /** No bound on symbols at once. */
        Any: "any";
        /** An act the agent's token asked for that a row's gate holds for a person. */
        Approval: {
            /** The account handle it acts on, `null` for none. */
            account: (string | null);
            /** The chat that parked it, else `null`. */
            agent: (components["schemas"]["ChatRef"] | null);
            /** What the verb is sent with, any verb's body: a `link` verb's only its `venue`, `provider`, `env`, `live`, `hours` and `approved`, `link/prefer`'s its `kind`, `class` and `value`, `link/account/alias`'s its `id` and `alias`, every other field being sent on approval but never read back. */
            body: unknown;
            /** The scope that approved or declined it. */
            by: (components["schemas"]["Scope"] | null);
            /** The Unix second an hour after it parked. */
            expires_at: number;
            /** The approval's id, a UUID. */
            id: string;
            /** The Unix second it parked. */
            parked_at: number;
            /** An `orders/<class>/place`'s `preview` answer, any verb's answer; `null` for any other verb. */
            preview: unknown;
            /** The sent verb's answer. */
            result: (components["schemas"]["ApprovalResult"] | null);
            /** The held verb's target. */
            route: string;
            state: components["schemas"]["ApprovalState"];
            /** The act in the ticket's words then ` on <account>` for an order, a link verb's act and its venue or provider and env, `<act> on <account>` for any other verb, a withdrawal's then `: withdraws <exit>; …; leaves <n> <symbol> shares bare`. */
            summary: string;
            /** Why the act is the user's: [`why`]. */
            why: string;
        };
        /** Every approval pending and each that went final in the last hour, in the order they parked. */
        ApprovalList: components["schemas"]["Approval"][];
        /** What an approved verb answered. */
        ApprovalResult: {
            /** The verb's answer, any verb's: its JSON, else its text. */
            body: unknown;
            /** The verb's HTTP status. */
            status: number;
        };
        /** Where an approval stands. */
        ApprovalState: ("pending" | "approved" | "done" | "declined" | "expired");
        /** Whether the trading verbs that can send an order on a row wait for the user's approval. */
        ApprovalsSwitch: {
            /** Turning approvals off that are on is the by-hand token's alone. */
            on: boolean;
        };
        /** The chip's word for an arm. */
        ArmWord: ("sim" | "paper" | "live");
        /** A plan armed: that item's unarmed plan sent. */
        Arming: {
            /** The opt-in to the legs Taji holds itself (`trading/exits`); absent `false`, 409 `held_exits` naming them. */
            held: (boolean | null);
            /** The live-intent rule, per order: `true` acts on a live account, 409 `not_live` on a paper or sim one; absent or `null` is `false`, 409 `live_intent` on a live one. */
            live: (boolean | null);
            /** As [`OneClick`]'s. */
            one_click: (boolean | null);
            /** The plan node's `rev` as the sender read it: 409 `rev` when the plan reads another or none, nothing armed. */
            plan_rev: number;
            /** The staged draft's `rev`, exactly when the plan's entry is that draft, as `draft/place`'s. */
            rev: (string | null);
            /** An item as `draft/stage` takes it. */
            symbol: string;
        };
        /** One pane of an [`Arrangement`]: the store's own record of it. */
        ArrangedPane: {
            /**
             * Per-pane indicator bindings (`ChartEngine.chart_objects`), each as the
             * persistence-safe `IndicatorBindingSnapshot` + the live object's z/visible/
             * locked. Sorted by `definition` then `z_index` for a deterministic order.
             */
            indicators: components["schemas"]["IndicatorRecord"][];
            kind: components["schemas"]["PaneKindRecord"];
            /** The link group the pane is in, on any kind (`layout/set_link`); absent in none. A non-chart pane follows its group's first chart in tree order, the popup last. */
            link?: (components["schemas"]["SyncGroup"] | null);
            /** `u32` mirror of `PaneId`. */
            paneId: number;
            /** The `GET` routes the pane draws, as its plugin's `[[ui.panes]]` names them, `[]` for a core pane or a kind no plugin declares; absent where the tree embeds the layout (`GET /`), which holds no plugin. */
            reads?: (string[] | null);
            /**
             * Bound item (`ChartBinding::symbol`). Capture always writes `Some`; a
             * record without one is corrupt.
             */
            symbol?: (string | null);
            /**
             * Bound timeframe (`ChartBinding::timeframe`); `Some` whenever `symbol`
             * is. Already-serde pass-through.
             */
            timeframe?: (string | null);
            /**
             * The visible time range, UTC seconds — captured ONLY for frozen evidence
             * panes (static data, no liveness gate). Live panes re-anchor via the
             * reveal matrix on restore, so persisting their viewport
             * is wasted bytes AND viewport-dependent fixture flake — `None` for them.
             */
            visibleRange: (components["schemas"]["VisibleRangeRecord"] | null);
            /**
             * `Some` = a FROZEN historical-window pane (`ChartBinding::window`). Part
             * of the binding identity — restore must re-freeze faithfully, never
             * silently un-freeze. Already-serde pass-through.
             */
            window: (components["schemas"]["HistoricalWindow"] | null);
            /**
             * Frozen-window badge caption (`ChartBinding::window_label`); `Some`
             * only when `window` is.
             */
            windowLabel: (string | null);
        };
        /**
         * What a Desk's panes are arranged as: the record's own topology, and one
         * object per pane beside it, the window whole as data.
         */
        Arrangement: {
            /** The id of the Desk's chart pane, the chart focused last (else, once that closes, the first in slot order, then a chart popup), `null` with none. */
            chart_pane_id: (number | null);
            /** The split tree, or `empty` with no panes in it. */
            layout: components["schemas"]["DeskLayoutRecord"];
            /** One per pane, in the record's order. */
            panes: components["schemas"]["ArrangedPane"][];
            /** The pane floating over the canvas, `null` with none. */
            popup: (number | null);
            /** Where this layout's popup draws, as `layout/popup {rect}` last kept it; `null` until then. */
            popup_rect: (components["schemas"]["PopupRect"] | null);
            /** The active layout's pane sync. */
            sync: components["schemas"]["Sync"];
        };
        /** How a provider's live reads arrive: pushed, or asked every `every_s`. */
        Arrival: ("stream" | "poll");
        /** Per-asset-class capability flags. */
        AssetCapability: {
            /** Whether the adapter reads data in this class. */
            data: boolean;
            /** Whether options on an index underlying are sent. */
            index_underlyings: boolean;
            /** Whether the adapter sends multi-leg options. */
            multi_leg: boolean;
            orders: components["schemas"]["OrderCoverage"];
            /** Whether the adapter sends orders in this class. */
            trade: boolean;
        };
        /** Symbols one upstream holds: a count, or `any`. */
        AtOnce: (components["schemas"]["Any"] | number);
        /**
         * One expiry's at-the-money IV: the mean of the call's and put's IV at each
         * of the two strikes around spot, straight between them by strike.
         */
        Atm: {
            /** Calendar days from today to the expiry; 0 on the day. */
            dte: number;
            /** Expiry date, `YYYY-MM-DD`. */
            expiry: string;
            /** Implied volatility as a fraction (0.21 is 21%). */
            iv: string;
            /** The OCC series root (`SPX` beside `SPXW`). */
            root: string;
        };
        /** A client's first message on every socket. */
        Auth: {
            /** `/ws/live`'s only: `true` on the never-shown capture page, whose socket hears capture asks but is no window. */
            hidden: (boolean | null);
            /** `/ws/live`'s only: the last `seq` a reconnecting client heard, answered by `hello`'s `paths` or `resync`. */
            since: (number | null);
            /** One of this run's tokens. */
            token: string;
            /** `auth`. */
            type: "auth";
        };
        /**
         * The venue's auto-liquidation thresholds on an account, as the user set
         * them in the venue's own app.
         */
        AutoLiq: {
            /** The day's loss at which the venue liquidates the account. */
            daily_loss: (string | null);
            /** The day's loss at which the venue allows closing trades only. */
            daily_loss_liq_only: (string | null);
            /** The day's profit at which the venue liquidates the account. */
            daily_profit: (string | null);
            /** The margin percentage at which the venue liquidates the account. */
            margin_pct: (string | null);
            /** The margin percentage at which the venue allows closing trades only. */
            margin_pct_liq_only: (string | null);
            /** The trailing maximum drawdown at which the venue liquidates the account; `trailing_max_drawdown_mode` names how it trails. */
            trailing_max_drawdown: (string | null);
            /**
             * The venue's `trailingMaxDrawdownLimit`, in dollars; the venue documents
             * no more of it.
             */
            trailing_max_drawdown_limit: (string | null);
            /** `EOD` or `RealTime`, the venue's word. */
            trailing_max_drawdown_mode: (string | null);
            /** The week's loss at which the venue liquidates the account. */
            weekly_loss: (string | null);
            /** The week's profit at which the venue liquidates the account. */
            weekly_profit: (string | null);
        };
        /**
         * When a row becomes knowable — the one thing custom data must declare,
         * because it is where lookahead enters: a daily close stamped at midnight is
         * not readable at 10:00 of that day.
         */
        Available: ({
            /** The column's name. */
            column: string;
        } | {
            /** The wall time, `HH:MM`. */
            local_time: string;
            /** The IANA zone name. */
            zone: string;
        });
        /**
         * When a row becomes knowable — the one thing custom data must declare,
         * because it is where lookahead enters: a daily close stamped at midnight is
         * not readable at 10:00 of that day.
         */
        AvailableAsk: ({
            /** The column's name. */
            column: string;
        } | {
            /** The wall time, `HH:MM`. */
            local_time: string;
            /** The IANA zone name. */
            zone: string;
        });
        /** What a parked verb answers, 202. */
        Awaiting: {
            /** Its id at `read/approvals/<id>`. */
            approval: string;
            /** The Unix second an hour after it parked. */
            expires_at: number;
            /** What the card shows of it, the approval's `summary`. */
            summary: string;
            /** Whether a page holds `/ws/live` open to approve it in. */
            window: boolean;
        };
        /** The side the price axis draws on. */
        Axis: ("right" | "left");
        /**
         * The session an alert reads: an intraday equity's or future's view (an
         * equity's extended hours or `24h`, a future's Globex session), else the
         * regular session.
         */
        BarSession: ("regular" | "extended" | "24h");
        /** How far back a provider's bars reach. */
        BarsDepth: ({
            /** The first second. */
            since_utc: number;
        } | {
            /** Days back. */
            rolling_days: number;
        });
        /** `/ws/live`'s heartbeat, sent every 10 s so a client hearing nothing for 25 s may count the socket dead; no change, so no `seq`. */
        Beat: {
            /** `beat`. */
            type: "beat";
        };
        /** One indicator bound to a chart pane, never its values: those are `get/indicators`'. */
        Binding: {
            definition: components["schemas"]["BoundDefinition"];
            /** The binding's object id, a UUID. */
            id: string;
            /** The node it reads at. */
            node: string;
            /** The series it draws, by name. */
            series: string[];
        };
        /** What a binding's values were computed from. */
        BindingProvenance: {
            /** sha256 over the pane's bars, each row's little-endian `i64` time then five `f64` (o, h, l, c, v). */
            bars_sha: string;
            /** The definition, `name@version`. */
            definition: string;
            /** The binding's parameters, as `definition.params`. */
            params: unknown;
        };
        /** A chart pane's bindings in bind order. */
        Bindings: components["schemas"]["Binding"][];
        /** One book across every account of a stage. */
        Book: {
            /** One per row of the stage, in link order. */
            accounts: components["schemas"]["BookAccount"][];
            /** Who placed it: one group per seat owner, then `manual` (the user and every agent), then `venue`. */
            placed: components["schemas"]["Placed"][];
            /** One per item any row holds, by symbol. */
            positions: components["schemas"]["BookPosition"][];
            /** The ET midnight every "today" figure starts at: the first row's `day.since_utc`. A coin's day starts at 16:00 ET of the previous NYSE session's date. */
            since_utc: number;
            stage: components["schemas"]["Stage"];
            totals: components["schemas"]["BookTotals"];
        };
        /** One row of the book: its `link.accounts` members, then its own figures off its `account` node, each `null` on a row with no book here (unbound, connecting, locked, failed). */
        BookAccount: {
            /** What the user reads the account as. */
            alias: string;
            /** The capital allocated to seats on the row, whole dollars. */
            allocated_usd: string;
            /** Whether the router may choose the row for an order that names no account. */
            approved: boolean;
            arm: components["schemas"]["ArmWord"];
            /** When the node was read, an ISO 8601 UTC time. */
            as_of: (string | null);
            /** Whether `state` is `bound`. */
            bound: boolean;
            /** The venue's own word, `sim` for the in-process book. */
            brokerage: string;
            /** This account's alone: no one account can spend a sum. */
            buying_power: (string | null);
            /** The cash off the same `money`; `null` where the venue states none. */
            cash: (string | null);
            /** The classes the row's bound adapter declares it trades. */
            classes: string[];
            day: (components["schemas"]["AccountDay"] | null);
            /** The account's equity off its `account` node's `money`; `null` until the venue first answers. */
            equity: (string | null);
            /** The handle, `<venue>_<paper|live>_<last four>` lowercase (`taji_sim` for the in-process book). */
            id: string;
            /** The venue's own word for the kind of account, empty where it has none. */
            kind: string;
            /** Whether the account trades real money; `false` on a paper row and the sim. */
            live: boolean;
            /** The stalest of its positions' marks. */
            liveness: (components["schemas"]["MarkState"] | null);
            /** The venue's own, as the `account` node carries it. */
            margin: (components["schemas"]["Margin"] | null);
            /** `margin.used` over `equity` × 100, to two places. */
            margin_used_pct: (string | null);
            /** The dollars the working stops put at risk on the rows of ours; `null` where no row of ours has both a basis and a stop. */
            open_risk: (string | null);
            /** How many positions it holds. */
            positions: (number | null);
            /** Why the row is not bound, `null` when it is. */
            reason: (string | null);
            refresh_failed: (components["schemas"]["RefreshFailure"] | null);
            /** Its `equity` over `totals.equity` × 100, to two places. */
            share_pct: (string | null);
            state: components["schemas"]["AccountState"];
            /** The last four of the venue's own account number. */
            tail: string;
        };
        /** A fill and the account that took it. */
        BookFill: {
            /** The handle of the row that took it. */
            account: string;
            /** UTC seconds. */
            at: number;
            /** The average cost the closed quantity met, on a fill that closed; `null` on an unpriced lot. */
            basis_at_close: (string | null);
            /** The quantity it closed (a flip's opening residual not in it), `null` on a fill that closed none. */
            closed: (string | null);
            /** The venue's; with the broker, the journal's dedupe key. */
            execution_id: (string | null);
            /** The fee the venue stated; `null` where it states none. */
            fee: (string | null);
            /** Base units the venue withheld from the units received (a crypto buy's fee taken in the asset), stated or measured once the venue's position is adopted; absent where none. */
            fee_in_kind?: (string | null);
            /** The intent's, `null` on a fill of an order Taji did not place. */
            id: (string | null);
            /** The key its position folds under. */
            instrument: components["schemas"]["Instrument"];
            /** The instrument as an item, `<kind>:<key>`. */
            item: string;
            /** The composite member that executed, `null` off a composite. */
            leg: (components["schemas"]["LegRef"] | null);
            /** The dollars per unit of price `realized` was priced at, on a fill that closed; `null` where it is not known. */
            multiplier: (string | null);
            /** The venue's member order. */
            order_id: (string | null);
            /** Who placed the order: `human`, `agent:<id>` or `seat:<desk>/<name>`, an exit its owner's; `null` on the venue's own. */
            owner: (string | null);
            /** The price it executed at. */
            price: string;
            /** The quantity executed. */
            qty: string;
            /**
             * What it booked against the average cost it met, gross of money fees
             * (a buy's fee in kind is in that cost), in dollars: times 100 on a standard option, the venue's point value on a
             * future; `null` on a fill that opens or adds, that closed an unpriced lot,
             * or whose multiplier is not known.
             */
            realized: (string | null);
            /** The side of the execution. */
            side: components["schemas"]["Side"];
            source: components["schemas"]["FillSource"];
        };
        /**
         * A working order and the account it works in: an order of ours and one
         * Taji holds already name theirs.
         */
        BookOrder: (components["schemas"]["PlacedOrder"] | components["schemas"]["HeldOrder"] | components["schemas"]["BookVenueOrder"]);
        /** Every account's working orders, in link order. */
        BookOrders: {
            rows: components["schemas"]["BookOrder"][];
            /** How many there were. */
            rows_total: number;
        };
        /** One item held in any row of the book, its legs merged. */
        BookPosition: {
            /** How many legs. */
            accounts: number;
            /** The freshest leg's mark time, an ISO 8601 UTC time. */
            as_of: (string | null);
            /** The legs' quantity-weighted average; `null` where a leg states none or the legs are on opposite sides. */
            basis: (string | null);
            /** The legs' sum; `null` where any leg's is. */
            day_pnl: (string | null);
            /** The legs' sizes summed unsigned, what `stopped` is read against: opposite legs net below it. */
            gross: string;
            /** The item, `<kind>:<key>`. */
            item: string;
            /** One per row holding it, in link order. */
            legs: components["schemas"]["Holding"][];
            liveness: (components["schemas"]["MarkState"] | null);
            /** The freshest leg's mark. */
            mark: (string | null);
            /** The legs' signed sum. */
            net: string;
            /** What today's closing fills on it booked across the rows: `0` with none, `null` where one booked none. */
            realized_today: (string | null);
            /** The legs' sum. */
            stopped: string;
            /** The instrument's id, the book's key for marks and feeds. */
            symbol: string;
            /** The legs' sum; `null` where any leg's is: a partial sum would understate. */
            unrealized: (string | null);
        };
        /** Each figure the sum over the rows that state it, `null` where none does. */
        BookTotals: {
            /** How many rows the stage has. */
            accounts: number;
            /** The capital allocated to seats on the rows, whole dollars; `null` on a book with no rows. */
            capital_allocated_usd: (string | null);
            /** The rows' cash summed; the rows that state none are `unstated.cash`. */
            cash: (string | null);
            /** The `day_pnl` of the rows stating both over the equity their day started on. */
            day_pct: (string | null);
            /** Today's P&L of the rows that state it, summed; the others are `unstated.day_pnl`. */
            day_pnl: (string | null);
            /** The rows' equities summed; the rows that state none are `unstated.equity`. */
            equity: (string | null);
            /** The dollars the working stops put at risk, summed over the rows that state it; the others are `unstated.open_risk`. */
            open_risk: (string | null);
            /** How many items are held. */
            positions: number;
            /** What today's executions booked, summed over the rows that state it; the others are `unstated.realized_today`. */
            realized_today: (string | null);
            /** The rows' open P&L summed; the rows with a position that states none are `unstated.unrealized`. */
            unrealized: (string | null);
            unstated: components["schemas"]["Unstated"];
        };
        /** A round trip and the account it was made in. */
        BookTrade: {
            /** The handle of the row that made it. */
            account: string;
            /** `None` while open. */
            closed_at: (number | null);
            /** The desk of `owner`'s seat; `None` on any other owner. */
            desk_id: (string | null);
            /** Quantity-weighted, `None` when any part of the side is unpriced. */
            entry_price: (string | null);
            /** Quantity-weighted over the exit side; `null` while open or when any part of the side is unpriced. */
            exit_price: (string | null);
            /**
             * Σ the fills' stated fees, a positive cost, a flip's split by quantity
             * between its two trades; `None` when none states one.
             */
            fees: (string | null);
            /** Execution ids, oldest first; a flip's fill is in both trades. */
            fills: string[];
            /**
             * The first fill's execution id; `seed:<instrument>:<at>` for a trade
             * that opened on a lot no fill moved (the anchor's seed, an adoption).
             */
            id: string;
            instrument: components["schemas"]["Instrument"];
            /** The instrument as an item, `<kind>:<key>`. */
            item: string;
            /** UTC seconds of the last write to the trade's lot. */
            last_at: number;
            /** `None` on a trade opened by a lot older than the journal. */
            opened_at: (number | null);
            /**
             * Who placed the first of its fills an owner is known for, as
             * `projection::source_key` spells one (`human`, `agent:<id>`,
             * `seat:<desk>/<name>`); `None` on a trade the venue's own fills
             * alone make (placed outside Taji) and on a seed's.
             */
            owner: (string | null);
            /** Its `owner`, else `venue` (Taji did not place it). */
            placed_by: string;
            /** Gross, as `realized` is; `None` when a closing fill booked none. */
            pnl: (string | null);
            /** The entry side's quantity. */
            qty: string;
            /** Percent move from `entry_price` to `exit_price`, signed so a profit is positive on a `short` too; `null` without either price. */
            return_pct: (string | null);
            /** `long` or `short`. */
            side: string;
            /** The instrument's id: the symbol, or the OCC-21 compact id of an option. */
            symbol: string;
        };
        /** An order the venue holds that Taji did not place, and the account it works in. */
        BookVenueOrder: {
            /** The handle of the row it works in. */
            account: string;
            /** Whether the venue still holds it to cancel. */
            cancelable: boolean;
            /** A stop limit's `STP LMT`, its `price` its stop. */
            exec: (components["schemas"]["Glyph"] | null);
            /** The other orders of its venue group, `[]` for a plain order. */
            group: components["schemas"]["GroupLink"][];
            /** `symbol` as an item. */
            item: (string | null);
            /** A stop limit's limit price. */
            limit: (string | null);
            /** The venue's own id: no intent names it. */
            order_id: string;
            /** The price it rests at; a stop limit's its stop. */
            price: (string | null);
            /** The quantity it was asked for. */
            qty: (string | null);
            /** The side it was asked on. */
            side: (components["schemas"]["Side"] | null);
            /** The venue's own word. */
            state: string;
            /** A stop limit's stop price. */
            stop: (string | null);
            /** The venue's symbol for it. */
            symbol: (string | null);
            /** Its time in force as Taji spells a `Tif`'s variant. */
            tif: (string | null);
            /** Always `true`: the flag a reader forks on. */
            venue_held: boolean;
        };
        /** A bars buy of one item, written into the store. Members in name order, as [`PricedProduct`]'s. */
        BoughtBars: {
            /** Always `false`: it was bought, not read off the store. */
            cached: boolean;
            /** What its group's price was. */
            cost_usd: string;
            /** The series written. */
            dataset_id: string;
            /** When it was bought. */
            fetched_at_utc: number;
            /** The provider that answered. */
            provider: string;
            /** Set when the vendor rate limited a later piece of the ask: the rest is askable from then. */
            rest_after: (number | null);
            /** Bars the vendor sent, `0` for a range it holds none of. */
            rows: number;
            /** The price tier the written series came off, `plan` or `usage`. */
            tier: (string | null);
        };
        /** What a binding computes and where it draws. */
        BoundDefinition: {
            /** The definition, `name@version`. */
            id: string;
            /** `overlay` or `subplot`. */
            pane: string;
            /** The binding's parameters, as its catalog row's `schema` takes them. */
            params: unknown;
            /** The legend's short name, or a bound registered column's dataset. */
            source: string;
        };
        /** One binding read on its own node: the row and what it was computed from. */
        BoundIndicator: {
            definition: components["schemas"]["BoundDefinition"];
            /** The binding's object id, a UUID. */
            id: string;
            /** The node it reads at. */
            node: string;
            provenance: components["schemas"]["BindingProvenance"];
            /** The series it draws, by name. */
            series: string[];
        };
        /** How a boxed style's box was sized. */
        BoxMethod: ("traditional" | "percent" | "atr");
        /** What `breaks/<break_id>/adopt` answers once the journal has. */
        BreakAdopted: {
            /** `ADOPTED <instrument> <expected> -> <actual>`. */
            answer: string;
            /** The path of the node the verb acted on. */
            node: string;
            /** The `/ws/live` number of the last frame the verb sent, absent where it sent none: a frame at or past it covers the change. */
            seq?: number;
        };
        /** The reconciler's word for a break, [`DiscrepancyKind`]'s. */
        BreakKind: (("SignFlipped" | "PositionMissing" | "QuantityShort" | "QuantityExcess" | "UnconfirmedQuantity") | "OrderMissing" | "CryptoFee" | "UnspelledLeg");
        /**
         * One open break between this account's book and its venue, as
         * `stadium::discrepancy::open_breaks` folds it; decimals as text.
         */
        BreakRow: {
            /** The venue's net. */
            actual: string;
            /** The break's id, the same across its sightings. */
            break_id: string;
            /** Seen identically twice: only a confirmed break can be adopted. */
            confirmed: boolean;
            /** The journal's net. */
            expected: string;
            /** The instrument the break is on, as the reconciler names it. */
            instrument: string;
            kind: components["schemas"]["BreakKind"];
            /** An RFC 3339 instant. */
            opened_at: string;
            /** How many times the reconciler has sighted it. */
            sightings: number;
        };
        /** What `GET /read/trading/<acct>/breaks` answers: every open break, `[]` with none. */
        Breaks: components["schemas"]["BreakRow"][];
        /** A form's panel: why link it, its act, and the fields typed on its `type` step. */
        Brief: {
            /** The act's words, whose press in the sheet seals the link. */
            act: string;
            /** The fields typed on `type`, in the manifest's order; none asked aside on a step. */
            fields: components["schemas"]["BriefField"][];
            /** Why link it, the manifest's `brief.why`. */
            why: string;
        };
        /** A field typed on a form's `type` step. */
        BriefField: {
            /** What the sheet calls it. */
            label: string;
            /** The name its value is posted under. */
            name: string;
            /** Whether it is a secret: one an agent made goes to `flow/secret`. */
            secret: boolean;
        };
        /** One risk budget chip. */
        BudgetChip: {
            /** The budget in dollars as drawn, `$<n>`. */
            label: string;
            /** Whether the draft's risk budget is this one. */
            on: boolean;
            /** The budget in dollars, the number the chip posts back. */
            value: string;
        };
        /** What `link/data/budget` answers: the budget as written. */
        BudgetSet: {
            /** The device's data budget in USD, a decimal string. */
            data_budget: string;
        };
        /** What this device keeps: one handle per class and interval of bars. */
        Cache: {
            rows: components["schemas"]["Handle"][];
        };
        /**
         * A bars ask a stored series already covers: it bought nothing and cost nothing.
         * Members in name order, as [`PricedProduct`]'s.
         */
        CachedBars: {
            /** Always `true`. */
            cached: boolean;
            /** The series that covers the ask. */
            dataset_id: string;
            /** Where the series' rows came from. */
            provenance: components["schemas"]["ProvenanceRow"];
            /** Always `cache`. */
            source: string;
        };
        /** A chat's running turn, or one of its subagents, cancelled. */
        Cancellation: {
            /** The chat's id. */
            session: string;
            /** One of the chat's subagents' sessions, cancelled alone. */
            task: (string | null);
        };
        /** What `orders/cancel_all` answers once every cancel resolved. */
        Cancellations: {
            /** `CANCELLED <c> of <n>`: `n` the orders asked, `c` how many the venue confirmed. */
            answer: string;
            /** The ids the venue confirmed cancelled. */
            cancelled: string[];
            /** The ids filled before the cancel landed. */
            filled: string[];
            /** The path of the node the verb acted on. */
            node: string;
            /** The venue's or the book's words. */
            refused: components["schemas"]["NotCancelled"][];
            /** The `/ws/live` number of the last frame the verb sent, absent where it sent none: a frame at or past it covers the change. */
            seq?: number;
            /** No terminal within the cancel's wait: the order may still rest; reconcile reads the venue. */
            unresolved: components["schemas"]["NotCancelled"][];
        };
        Candidate: {
            /** The combo's ask per share, signed (a credit negative). */
            ask: string;
            /** The combo's bid per share, signed (a credit negative). */
            bid: string;
            /** The underlying prices at which the expiry dollars cross zero. */
            breakevens: string[];
            /** Whole days from the session's New York date to `expiry`. */
            days: number;
            /** The mean expiry dollars over the asked price range, sampled at 41 evenly spaced points. */
            expected_payoff: string;
            /** The legs' expiry date, `yyyy-mm-dd`. */
            expiry: string;
            /** Each leg as a chip spells it, `790C` (`2×800C` at ratio 2). */
            formula: string[];
            legs: components["schemas"]["Leg"][];
            /** Dollars per combo at expiry, as a positive figure; `null` where unbounded. */
            max_loss: (string | null);
            /** The worst expiry dollars across the central 90% of the lognormal at the legs' mean IV, as a positive loss; `0` where none loses. */
            max_loss_90: string;
            /** The worst expiry dollars across the central 99% of the lognormal at the legs' mean IV, as a positive loss; `0` where none loses. */
            max_loss_99: string;
            /** Dollars per combo at expiry; `null` where unbounded. */
            max_profit: (string | null);
            moneyness: components["schemas"]["Moneyness"];
            /** The preset's display name. */
            name: string;
            /** `max_profit` over `max_loss` to two places; `null` where either is unbounded or the loss is not above zero. */
            reward_risk: (string | null);
            /** The legs' mean (ask - bid) / mid, in percent. */
            spread_pct: string;
            /** The legs' summed theoretical value per share, signed (a credit negative): each row's `theo`, else Taji's model at its IV. */
            theo: string;
            /** The preset's id, one of the finder's types. */
            type: string;
            /** The expiry payoff curve as `[underlying, dollars]` points, ascending; straight lines between them are exact. */
            vertices: [string, string][];
            /** The chance the expiry dollars are above zero, as a fraction, lognormal at the legs' mean IV. */
            win_rate: string;
        };
        /**
         * What the account's BOUND adapter declares for equities, serialized in the
         * adapter's own types: a venue that excludes something excludes it here with no
         * code of ours. The MCP bridge describes its trading tools from this.
         */
        Capability: {
            /** Who holds an order's `constraints.activate` price rule, per class. */
            activate: components["schemas"]["Activation"];
            /** What the adapter trades and serves for equities, and the orders it sends. */
            capabilities: components["schemas"]["AssetCapability"];
            /** What the venue holds of a protective order over equities. */
            protection: components["schemas"]["ProtectionCapability"];
            /** Whether the venue re-prices a working order in place. */
            replace: components["schemas"]["Replace"];
        };
        /** `/ws/live`'s `changed ui/capture` to a page socket: take a capture and post it to `ui/captured`. No `seq`: it changes no node a `since` would reread. */
        CaptureAsk: {
            /** `ui/capture`. */
            path: "ui/capture";
            /** What to capture. */
            record: components["schemas"]["CaptureRecord"];
            /** `changed`. */
            type: "changed";
        };
        /** Why the page took no capture. */
        CaptureFailure: ("no_window" | "no_pane");
        /** What a capture takes: the whole window or one pane. */
        CaptureOf: ("window" | "pane");
        /** What to capture, and the id the page's post names. */
        CaptureRecord: {
            /** The capture's id, which `ui/captured`'s `id` names. */
            id: string;
            /** The window or one pane. */
            of: components["schemas"]["CaptureOf"];
            /** The pane to capture, `null` for the active one or the window. */
            pane: (string | null);
        };
        /** The page's answer to `changed ui/capture`: a PNG, or why there is none. */
        Captured: {
            /** Why there is no PNG; exactly one of `png` and `error` is sent. */
            error?: (components["schemas"]["CaptureFailure"] | null);
            /** The `id` the `changed` frame's `record` carried. */
            id: string;
            /** The PNG in base64. */
            png: (string | null);
        };
        /** A card's pick, or a question's answer. */
        CardAnswer: {
            /** A question's answer. */
            action: (components["schemas"]["QuestionAction"] | null);
            /** With `accept` alone: the answer, keyed by the question's properties. */
            content: ({ [key: string]: unknown } | null);
            /** A permission card's pick: an `optionId` the card offered. */
            option: (string | null);
            /** The card's request id. */
            request: string;
            /** The chat's id. */
            session: string;
        };
        /** The pick a permission card was answered with. */
        CardPicked: {
            /** The `optionId` sent. */
            option: string;
            /** The card's request id. */
            request: string;
        };
        /** A secret field an agent carries for a flow's next post. */
        Carried: {
            /** A `brief.fields` name of the flow that is `secret` and not `held`. */
            field: string;
            /** The flow's id, as `GET /read/flows` serves it. */
            flow: string;
            /** The secret, never echoed; `null` drops the field. Blank text is 400 `value`. */
            value: (string | null);
        };
        /** Every route an agent can find, as `GET /read/routes` answers. */
        Catalog: {
            /** The wire's version ([`API`]). */
            api: string;
            /** The refusals every route may answer besides those its row names. */
            refusals: components["schemas"]["RefusalCode"][];
            /** One row per `GET` and per `POST` the header table documents, then each enabled plugin's verbs and products. */
            rows: components["schemas"]["Route"][];
            /** This kernel's version. */
            version: string;
        };
        /**
         * A `chains` buy's answer: the read's `Answer`, each part's `rows` its chain
         * `{expiries, rows, spot, feed}`.
         */
        ChainAnswer: { [key: string]: unknown };
        /**
         * One contract of a chain. `contract` is [`Instrument::id`] (OCC-21 compact),
         * `root` its OCC series (`SPX` beside `SPXW`). Every figure the vendor does
         * not state is absent: `facts` holds what the vendor states alone (its
         * `multiplier` never assumed 100), and `ts: None` is a listing with no quote.
         */
        ChainRow: {
            /** The best ask per share. */
            ask?: (string | null);
            /** σ solved from the ask, as `bid_iv` is from the bid. */
            ask_iv?: (string | null);
            /** The best bid per share. */
            bid?: (string | null);
            /**
             * σ solved from the bid and from the ask, always Taji's (`computed`): no
             * vendor states them.
             */
            bid_iv?: (string | null);
            /**
             * The figures [`crate::option_model::complete`] filled; empty, every
             * present figure is the vendor's. Not persisted.
             */
            computed?: string[];
            /** The contract's OCC-21 compact id. */
            contract: string;
            /** Per share: the option's price change for a 1.00 move in the underlying. */
            delta?: (string | null);
            /** The expiry date, `yyyy-mm-dd`. */
            expiry: string;
            facts: components["schemas"]["Facts"];
            /** Per share: delta's change for a 1.00 move in the underlying. */
            gamma?: (string | null);
            /** Implied volatility as a fraction: `0.2` is 20%. */
            iv?: (string | null);
            /** The last trade's price per share. */
            last?: (string | null);
            /**
             * The last print's vendor time where the vendor dates only that.
             * In a row's JSON where set; no Arrow
             * column, so the wire's chain and legs rows omit it.
             */
            last_ts?: (string | null);
            /** `(bid + ask) / 2`, absent unless both sides are above zero. */
            mid?: (string | null);
            /** Contracts open, as the vendor states it. */
            open_interest?: (number | null);
            /** The vendor's, off its streams only, else Taji's model. */
            probability?: (components["schemas"]["Probability"] | null);
            /** Per share, per 1.00 point of the rate in Taji's model. */
            rho?: (string | null);
            /** `Call` or `Put`. */
            right: components["schemas"]["OptionRight"];
            /** The contract's OCC root: `SPXW` for an SPX weekly. */
            root: string;
            /** The underlying's one-standard-deviation move to expiry, as a fraction of its price. */
            std_dev?: (string | null);
            /** The strike price. */
            strike: string;
            /** The vendor's, else Taji's model (`computed`). */
            theo?: (string | null);
            /** Per share, per calendar day in Taji's model. */
            theta?: (string | null);
            /** Whether the vendor lists the contract as tradable; absent where it states nothing. */
            tradable?: (boolean | null);
            /** When the vendor quoted the row; absent for a listing with no quote. */
            ts?: (string | null);
            /** The underlying's bare symbol: `SPX`, never `$SPX.X`. */
            underlying: string;
            /** Per share, per 1.00 point of volatility in Taji's model. */
            vega?: (string | null);
            /** Contracts traded, as the vendor states it. */
            volume?: (number | null);
        };
        /** The symbol's percent change since the last close against `percent`. */
        ChangeRule: {
            join: components["schemas"]["Join"];
            /** What the symbol's percent change is compared with, `2` for 2 %. */
            percent: string;
            predicate: components["schemas"]["Predicate"];
            /** The symbol whose change is watched. */
            symbol: string;
        };
        /** The symbol's percent change since the last close against `percent`. */
        ChangeRuleAsk: {
            join: components["schemas"]["Join"];
            /** What the symbol's percent change is compared with, `2` for 2 %. */
            percent: (string | number);
            predicate: components["schemas"]["Predicate"];
            /** The symbol whose change is watched. */
            symbol: string;
        };
        /** What a plain verb answers: the node it acted on. */
        Changed: {
            /** The path of the node the verb acted on. */
            node: string;
            /** The `/ws/live` number of the last frame the verb sent, absent where it sent none: a frame at or past it covers the change. */
            seq?: number;
        };
        /**
         * A parkable verb's 202, as a schema: the verb's own answer when sent, else
         * [`Awaiting`]. Each half is serialized by its own builder.
         */
        ChangedOrAwaiting: (components["schemas"]["Changed"] | components["schemas"]["Awaiting"]);
        /** A `changed` frame: the changes since the last frame, a link ceremony's verdict, or a page's capture ask. */
        Changes: (components["schemas"]["Envelope"] | components["schemas"]["Linked"] | components["schemas"]["CaptureAsk"]);
        /** A messaging channel. */
        Channel: {
            /** The code the user may type on their phone instead of scanning `qr`, when its arm has shown one. */
            code: (string | null);
            /** The arm's last sentence (a run that ended, a failed send), `null` once a send lands. */
            error: (string | null);
            /** The secret fields its link takes. */
            fields: string[];
            /** The wire word (`discord`), what `channels/*` verbs name it by. */
            id: string;
            /** Whether the owner is heard on it. */
            inbound: boolean;
            /** UTC seconds of the last send. */
            last_sent_utc: (number | null);
            /** The platform as a person writes it (`Discord`). */
            name: string;
            /** The bound owner's handle as the channel reports it; `null` when unbound or outside the local and sheet tokens. */
            owner: (string | null);
            /** The pending pairing code the owner sends the bot while `pairing` and unexpired; `null` but to the local and sheet tokens. */
            pair: (string | null);
            /** The pending link's QR payload when its arm has shown one, dropped when the link settles or fails. */
            qr: (string | null);
            state: components["schemas"]["ChannelState"];
        };
        /**
         * A channel linked by its row's fields, or paired again off its sealed
         * record when none is given. Beside `channel`: the row's `fields`, each a
         * non-empty string (all or none), and any of its form's optional `on` fields
         * (handed to the arm's `link`, never sealed; a blank one none), and no other key.
         */
        ChannelLink: ({
            /** The channel's id, as `GET /read/channels` serves it. */
            channel: string;
        } & { [key: string]: string });
        /** What `channels/link` answers: the channel linked. */
        ChannelLinked: {
            /** The channel's id. */
            channel: string;
            /** The code to send from the owner's account while an inbound channel waits for its owner; absent where the channel is linked at once. */
            pair?: (string | null);
        };
        /** What `GET /read/channels` answers: one [`Channel`] per messaging channel this build holds. */
        ChannelList: components["schemas"]["Channel"][];
        /** A message sent to a channel: a caption, a chart pane's picture, or both. */
        ChannelMessage: {
            /** A linked channel's id; else the oldest unfinished phone question's channel, else every linked one. */
            channel: (string | null);
            /** A chart pane's id: the picture `GET /read/ui/capture?pane=<pane>` answers. */
            pane: (number | null);
            /** The text, the picture's caption when `pane` is given. */
            text: (string | null);
        };
        /** A channel, by its id. */
        ChannelName: {
            /** The channel's id, as `GET /read/channels` serves it. */
            channel: string;
        };
        /** What `channels/send` answers: the platforms' ids of each message sent. */
        ChannelSent: {
            /** The platform's id of each message, channel by channel in the linked order. */
            sent: string[];
        };
        /**
         * Where a channel's link stands: `unlinked`; `locked` (linked, its secret sealed under vault record
         * `channel_<id>` in a vault this session has not opened); `pairing` (linked, waiting on the code); `linked`.
         */
        ChannelState: ("unlinked" | "locked" | "pairing" | "linked");
        /** What `channels/unlink` answers: the channel unlinked. */
        ChannelUnlinked: {
            /** The channel's id. */
            channel: string;
        };
        ChartSettings: {
            /** A paused, triggered or expired alert's line is hidden. */
            alert_active_only: boolean;
            alert_color: components["schemas"]["Hex"];
            /** A fire's toast closes itself after 20 s. */
            alert_hide_toasts: boolean;
            /** The alerts' lines on the chart; `alert_color` colours them. */
            alert_lines: boolean;
            /** Whether an alert's fire plays its sound; `alert_volume` sets the level. */
            alert_sound: boolean;
            /** Percent; above 100 plays at 100. */
            alert_volume: number;
            /** Area's line; its fill is the line's colour fading down. */
            area_line: components["schemas"]["Hex"];
            /** The rungs, finest first, each an interval word. */
            auto_ladder: string[];
            /** Pixels; a bar wider than this moves the pane to the next finer rung. Over twice `auto_min_px`. */
            auto_max_px: number;
            /** Pixels; a bar narrower than this moves the pane to the next coarser rung. At least 0.5. */
            auto_min_px: number;
            /**
             * The timeframe follows the zoom: a bar narrower than `auto_min_px` moves the pane to the ladder's next coarser
             * rung, one wider than `auto_max_px` to its next finer.
             */
            auto_timeframe: boolean;
            /** The solid colour, and a gradient's bottom. */
            background: components["schemas"]["Hex"];
            background_top: components["schemas"]["Hex"];
            /** Whether the canvas is one colour or a vertical gradient. */
            background_type: components["schemas"]["Ground"];
            /** The bar's change values on the legend's series line. */
            bar_change: boolean;
            bar_down: components["schemas"]["Hex"];
            bar_up: components["schemas"]["Hex"];
            baseline_bottom: components["schemas"]["Hex"];
            /** Baseline's base, percent of the shown price range from its bottom. */
            baseline_level: number;
            baseline_top: components["schemas"]["Hex"];
            /** The bid and ask lines across the plot; `bid_ask_value` is their tags. */
            bid_ask_line: boolean;
            /** The quote's bid and ask: their tags and lines. */
            bid_ask_value: boolean;
            /** Whether candle bodies are drawn; `body_up` and `body_down` colour them. */
            body: boolean;
            body_down: components["schemas"]["Hex"];
            body_up: components["schemas"]["Hex"];
            /** Whether candle borders are drawn; `border_up` and `border_down` colour them. */
            border: boolean;
            border_down: components["schemas"]["Hex"];
            border_up: components["schemas"]["Hex"];
            /** Renko's, Kagi's and point & figure's Percentage LTP box, percent of the last price; `None` is the view's box. */
            box_percent: (number | null);
            brick_down: components["schemas"]["Hex"];
            /** Renko, Line break, Kagi, Point & figure and Range. */
            brick_up: components["schemas"]["Hex"];
            column_down: components["schemas"]["Hex"];
            /** Columns are coloured by the close against the previous bar's close, not by the bar's own open and close. */
            column_prev_close: boolean;
            column_up: components["schemas"]["Hex"];
            /** The countdown to the bar's close on the price axis. */
            countdown: boolean;
            crosshair_color: components["schemas"]["Hex"];
            /** The crosshair's stroke. */
            crosshair_style: components["schemas"]["LineStyle"];
            /** Last day change values: the symbol's change on the day, after the bar's, not following the crosshair. */
            day_change: boolean;
            /** The weekday in the time axis's and crosshair's date labels. */
            day_of_week: boolean;
            /** Badges on the price pane's floor: the Events rows. */
            events_dividends: boolean;
            /** Earnings badges on the price pane's floor. */
            events_earnings: boolean;
            /**
             * A vertical line at each served earnings date: the Earnings
             * breaks.
             */
            events_earnings_breaks: boolean;
            /** 8-K filings at their filed date. */
            events_filings: boolean;
            /** Open-market insider buys and sells at their trade date. */
            events_insiders: boolean;
            /** Latest-news badges on the price pane's floor. */
            events_news: boolean;
            /** Split badges on the price pane's floor. */
            events_splits: boolean;
            /** An arrow at each fill's bar. */
            executions: boolean;
            /** The extended-hours last trade's line across the plot; `ext_value` is its tag. */
            ext_line: boolean;
            /** The pre-market, post-market or overnight last trade's tag on the price axis, and its line across the plot. */
            ext_value: boolean;
            /** Horizontal grid lines. */
            grid_h: boolean;
            grid_h_color: components["schemas"]["Hex"];
            /** The horizontal grid lines' stroke. */
            grid_h_style: components["schemas"]["LineStyle"];
            /** Vertical grid lines. */
            grid_v: boolean;
            grid_v_color: components["schemas"]["Hex"];
            /** The vertical grid lines' stroke. */
            grid_v_style: components["schemas"]["LineStyle"];
            high_low_color: components["schemas"]["Hex"];
            /** The visible range's high and low price lines across the plot. */
            high_low_line: boolean;
            /** The visible range's high and low price tags on the price axis. */
            high_low_value: boolean;
            /** Bars without the open tick. */
            hlc_bars: boolean;
            hlc_close: components["schemas"]["Hex"];
            hlc_high: components["schemas"]["Hex"];
            hlc_low: components["schemas"]["Hex"];
            /** Each indicator's inputs in the legend. */
            indicator_inputs: boolean;
            /** Indicators' names beside their value tags, and the value tags themselves. */
            indicator_labels: boolean;
            /** Each indicator's title in the legend. */
            indicator_titles: boolean;
            /** Each indicator's value tag on the price axis. */
            indicator_value_labels: boolean;
            /** Each indicator's values in the legend. */
            indicator_values: boolean;
            /** The last price's line across the plot. */
            last_line: boolean;
            /** The last price's tag on the price axis. */
            last_value: boolean;
            /** Line break's number of lines a reversal must take out. */
            line_break_lines: number;
            /** Line, Line with markers and Step line. */
            line_color: components["schemas"]["Hex"];
            /** The symbol's logo in the legend. */
            logo: boolean;
            nav_buttons: components["schemas"]["Shown"];
            /** Tags stack clear of one another rather than overlapping at their prices. */
            no_overlap: boolean;
            /** The open, high, low and close values on the legend's series line. */
            ohlc: boolean;
            /** The account's positions and working orders on the chart. */
            orders: boolean;
            /** The plus button on the price axis. */
            plus_button: boolean;
            /** Point & figure's One step back building: at a reversal of 1, a one-figure column takes the turn's figure. */
            pnf_one_step_back: boolean;
            /** Point & figure's reversal, in boxes. */
            pnf_reversal: number;
            /** Decimals the price scale prints; `None` is the instrument's own. */
            precision: (number | null);
            /** Candle, Heikin-Ashi, volume-candle and bar styles colour a bar by its close against the previous bar's close, not by its own open and close. */
            prev_close_colors: boolean;
            /** The previous close's line across the plot; `prev_close_value` is its tag. */
            prev_close_line: boolean;
            /** The previous session's close: its tag on the price axis and its line across the plot. */
            prev_close_value: boolean;
            scale_modes: components["schemas"]["Shown"];
            /** The price scale fits the bars alone, not the compared lines. */
            scale_price_only: boolean;
            scale_text: components["schemas"]["Hex"];
            separator_color: components["schemas"]["Hex"];
            /** A dashed line at each new session on an intraday chart. */
            session_breaks: boolean;
            /** The symbol's name beside its last price tag. */
            symbol_label: boolean;
            /** The symbol's title in the legend, as `title_source` says. */
            title: boolean;
            title_source: components["schemas"]["TitleSource"];
            /** The bar's volume, `Vol`, on the series line. */
            volume: boolean;
            /** Whether candle wicks are drawn; `wick_up` and `wick_down` colour them. */
            wick: boolean;
            wick_down: components["schemas"]["Hex"];
            wick_up: components["schemas"]["Hex"];
        };
        ChartStyle: ("candles" | "bars" | "hollow_candles" | "volume_candles" | "line" | "line_markers" | "step_line" | "area" | "hlc_area" | "baseline" | "columns" | "high_low" | "heikin" | "renko" | "line_break" | "kagi" | "point_figure" | "range");
        /** A chart pane's view: what it draws and how, as the verbs and the window's picks left it. */
        ChartView: {
            /** ADJ: the serving provider's cash-dividend adjustment. */
            adjust_dividends: boolean;
            axis: components["schemas"]["Axis"];
            /** The bars in the visible range, else in the loaded extent. */
            bar_count: number;
            /** The renko, range, Kagi reversal and point & figure box picked, `null` for the computed one. */
            box: (number | null);
            box_method: (components["schemas"]["BoxMethod"] | null);
            /** The box those styles draw with, a tick multiple; `null` off them or with no bars. */
            box_size: (string | null);
            /** The items drawn in percent over the pane's, at most 3. */
            compare: string[];
            /** What the symbol is and trades by, `null` with no symbol. */
            instrument: (components["schemas"]["InstrumentSpec"] | null);
            /** The price axis drawn top to bottom. */
            invert: boolean;
            /** A spread pane's legs drawn in dollars beside its net. */
            legs: boolean;
            /** The pane's chart-syncing group, `null` in none. */
            link: (components["schemas"]["SyncGroup"] | null);
            /** The chart's stack top to bottom; `[]` the window's default. */
            panes: components["schemas"]["ViewPane"][];
            /** The provider the pane's bars are pinned to, `null` the hub's ranking. */
            pin: (string | null);
            /** The low and high over the same bars, `null` with none. */
            price_range: (components["schemas"]["PriceRange"] | null);
            /** The volume profile on. */
            profile: boolean;
            /** Price units per bar width while the price is locked to the bars, `null` unlocked. */
            ratio: (number | null);
            /** How the price axis maps price to height: `linear`, `log`, `percent`, or `indexed` (the first visible bar's close is 100). */
            scale: components["schemas"]["PriceScale"];
            /** The hours an intraday stock's or future's bars cover; `null` on any other pane and on a frozen window. */
            session: (components["schemas"]["EquitySession"] | null);
            /** The pane's appearance settings: colours per style, the status line, the scales and lines drawn. */
            settings: components["schemas"]["ChartSettings"];
            /** How the bars are drawn: `candles`, `bars`, `hollow_candles`, `volume_candles`, `line`, `line_markers`, `step_line`, `area`, `hlc_area`, `baseline`, `columns`, `high_low`, `heikin`, `renko`, `line_break`, `kagi`, `point_figure` or `range`. */
            style: components["schemas"]["ChartStyle"];
            /** The pane's item, `null` with none. */
            symbol: (string | null);
            /** The bar timeframe, `null` with none. */
            timeframe: (string | null);
            /** `null` until a verb sets one, and again after a symbol or timeframe change. */
            visible_range: (components["schemas"]["VisibleRange"] | null);
            /** A frozen window's load, `null` on a live pane. */
            window: (components["schemas"]["FrozenSpan"] | null);
        };
        /**
         * A bounded reprice walk the kernel runs on a working limit or spread: every
         * `every_secs` the price moves `step` toward `cap`, both in the order's own
         * words (a buy's or a debit's cap above the start, a sell's or a credit's
         * below; an even spread walks into a debit), then `then`.
         */
        Chase: {
            /**
             * The price the walk stops at: above the start for a buy or a debit,
             * below for a sell or a credit.
             */
            cap: string;
            /** Seconds between reprices. */
            every_secs: number;
            /** How far each reprice moves the price toward `cap`. */
            step: string;
            then: components["schemas"]["ChaseEnd"];
        };
        /**
         * A bounded reprice walk the kernel runs on a working limit or spread: every
         * `every_secs` the price moves `step` toward `cap`, both in the order's own
         * words (a buy's or a debit's cap above the start, a sell's or a credit's
         * below; an even spread walks into a debit), then `then`.
         */
        ChaseAsk: {
            /**
             * The price the walk stops at: above the start for a buy or a debit,
             * below for a sell or a credit.
             */
            cap: (string | number);
            /** Seconds between reprices. */
            every_secs: number;
            /** How far each reprice moves the price toward `cap`. */
            step: (string | number);
            then: components["schemas"]["ChaseEnd"];
        };
        /**
         * What a chase does at its cap: rest there, cancel one interval later, or
         * cross: one interval past the cap, reprice to its legs' natural (a
         * debit pays the asks and takes the bids, a credit the reverse) until it fills.
         */
        ChaseEnd: ("hold" | "cancel" | "cross");
        /** Where a chase stands: walking toward its cap, resting at it, or ended. */
        ChaseStage: ("chasing" | "at_cap" | "ended");
        /**
         * One chase as `orders/<id>` shows it: `price` and `cap` in the order's
         * own words.
         */
        ChaseState: {
            /** The price the walk stops at. */
            cap: string;
            /** When the next step is asked, an RFC 3339 instant. */
            next_at: (string | null);
            /** Why the walk ended or holds, `null` while it walks. */
            note: (string | null);
            /** Where the walk has the order now. */
            price: string;
            state: components["schemas"]["ChaseStage"];
            /** How many steps it has taken. */
            steps: number;
        };
        /** What `agent/answer` sent the agent: a card's pick or a question's answer. */
        ChatAnswered: (components["schemas"]["CardPicked"] | components["schemas"]["QuestionAnswered"]);
        /** A chat's running turn, or one of its subagents, cancelled. */
        ChatCancelled: {
            /** The messages the cancel removed from the chat's queue, as the `queue` frame's rows name them: the window puts them back in the composer. Empty for a subagent's cancel. */
            queued: {
                /** Its id, as `prompt` named it. */
                id: string;
                /** The images it carried. */
                images: {
                    /** Its bytes in base64. */
                    data: string;
                    /** Its media type. */
                    mimeType: string;
                }[];
                /** The things it named. */
                mentions: {
                    /** What the chip showed. */
                    name: string;
                    /** `taji://<tree path>`. */
                    uri: string;
                }[];
                /** Its text. */
                text: string;
            }[];
            /** The chat's id. */
            session: string;
            /** The subagent's session, when one was cancelled alone. */
            task?: (string | null);
        };
        /** A chat's options after a set. */
        ChatConfigured: {
            /** The session's options as the agent names them (ACP's `configOptions`), a select's groups flattened. */
            config: unknown[];
            /** The chat's id. */
            session: string;
        };
        /** A chat event's payload, shaped by the event named beside it. */
        ChatData: unknown;
        /** A chat deleted. */
        ChatDeleted: {
            /** The desk's id. */
            desk: string;
            /** The chat's id. */
            session: string;
        };
        /** A `subscribe` the kernel refused, said on an open socket. */
        ChatError: {
            /** `session`. */
            error: string;
            /** The client's id for the refused `subscribe`. */
            id: string;
            /** This frame's number on the socket, counting from 1. */
            seq: number;
            /** `404`: no such session. */
            status: number;
            /** `error`. */
            type: "error";
        };
        /** One frame of a subscribed chat, kept ones first and then live. */
        ChatEvent: {
            /** The event's payload as the adapter gave it; `null` when it was not JSON. */
            data: components["schemas"]["ChatData"];
            /** The chat's event name as the adapter frames it (`prompt`, `update`, `question`, `done`, `turn`, `closed`, ...), whose payload `data` is. */
            event: string;
            /** The client's own id for the subscription this frame belongs to. */
            id: string;
            /** This frame's number on the socket, counting from 1. */
            seq: number;
            /** `agent`. */
            type: "agent";
        };
        /** A kept chat whose prompts or replies hold the search's `q`. */
        ChatMatch: {
            /** The adapter's id. */
            agent: string;
            /** The desk it is filed under. */
            desk: string;
            /** The chat's id. */
            session: string;
            /** Its text around the first match, whitespace runs one space, `…` where cut. */
            snippet: string;
            /** The one `agent/rename` gave, else the agent's. */
            title: (string | null);
        };
        /** The kept chats whose transcripts hold `q`, newest first, at most 50. */
        ChatMatches: components["schemas"]["ChatMatch"][];
        /** One of a desk's chats filed under another desk. */
        ChatMove: {
            /** The desk's id. */
            desk: string;
            /** The chat's id. */
            session: string;
            /** The desk it moves to. */
            to: string;
        };
        /** A chat filed under another desk. */
        ChatMoved: {
            /** The desk it is now filed under. */
            desk: string;
            /** The chat's id. */
            session: string;
        };
        /** The chat a question or a hand-off opened a turn on. */
        ChatOpened: {
            /** The chat's id. */
            session: string;
        };
        /** A chat opened on a desk: the desk's current one, one the agent lists, or a new one. */
        ChatOpening: {
            /** The agent's id, one `GET /read/agent/adapters` lists. */
            agent: string;
            /** The user's picks among the session's `configOptions`, by option id: `mode` first, then the rest in the session's own order. */
            config?: ({ [key: string]: components["schemas"]["OptionValue"] } | null);
            /** The desk's id. */
            desk: string;
            /** `true` opens a new chat. */
            new: (boolean | null);
            /** One of the chats the agent lists for `desk`; absent, the desk's current chat. */
            session: (string | null);
        };
        /** One of a desk's chats pinned, re-ranked or unpinned. */
        ChatPin: {
            /** The desk's id. */
            desk: string;
            /**
             * Its place among the desk's pinned chats, 0 the first; past the last
             * puts it last; null or absent unpins.
             */
            rank?: (number | null);
            /** The chat's id. */
            session: string;
        };
        /** A chat pinned at a rank among its desk's pinned chats, or unpinned. */
        ChatPinned: {
            /** Its place among the desk's pinned chats, 0 the first; `null` when unpinned. */
            rank: (number | null);
            /** The chat's id. */
            session: string;
        };
        /** A question asked on a chat: a turn, a steer of the running one, or queued for its end. */
        ChatQuestion: {
            /** Four at most, each 5 MiB decoded and 10 MiB together, sent as ACP `image` blocks. */
            images?: (components["schemas"]["Picture"][] | null);
            /** The desk's things it names, five at most and 64 KiB together, each sent as an embedded text `resource`. */
            mentions?: (components["schemas"]["Mention"][] | null);
            /** The chat's id. */
            session: string;
            /** The question; blank only beside `images`. */
            text: string;
            /** While a turn runs: `now` (the default) steers it, `next` queues the question for its end. */
            when?: (components["schemas"]["QuestionTiming"] | null);
        };
        /** A chat of the running agent: the session, its adapter's id and name. */
        ChatRef: {
            /** The adapter's id. */
            agent: string;
            /** The adapter's name. */
            name: string;
            /** The chat's id. */
            session: string;
        };
        /** A chat's title as the desk's history shows it. */
        ChatRenamed: {
            /** The chat's id. */
            session: string;
            /** The title kept; `null` when it was cleared. */
            title: (string | null);
        };
        /** One of the running agent's own sessions of a desk's cwd (ACP's `session/list`). */
        ChatSession: {
            /** The adapter's id. */
            agent: string;
            /** Its last update (RFC 3339). */
            at: (string | null);
            /** Pinned by the user: pinned rows come first, in their rank order. */
            pinned: boolean;
            /** The chat's id. */
            session: string;
            /** The one `agent/rename` gave, else the agent's. */
            title: (string | null);
        };
        /**
         * A desk's chats as the kernel keeps them, each running agent's own listing merged in, pinned
         * ones first in their rank order, then newest first.
         */
        ChatSessions: components["schemas"]["ChatSession"][];
        /** A chat `agent/start` opened or showed again. */
        ChatStarted: {
            /** The adapter's id. */
            agent: string;
            /** The session's options as the agent names them (ACP's `configOptions`), a select's groups flattened. */
            config: unknown[];
            /** Why editing a question is refused on this agent; `null` where it is not. */
            edit: (string | null);
            /** Whether the agent takes images. */
            images: boolean;
            /** The chat's id. */
            session: string;
        };
        /** A chat client's `subscribe`: the chat of an Agent session, framed under the client's `id`; one `id` holds one subscription, which a second `subscribe` of it replaces. */
        ChatSubscribe: {
            /** The Agent session whose chat to follow; an unknown one is answered with an `error` frame. */
            agent: string;
            /** The client's own name for this subscription, on every frame of it. */
            id: string;
            /** `subscribe`. */
            type: "subscribe";
        };
        /** The title the desk's history shows for one of its chats. */
        ChatTitle: {
            /** The desk's id. */
            desk: string;
            /** The chat's id. */
            session: string;
            /** Shown over the agent's own; empty clears it. */
            title: string;
        };
        /** A chat client's `unsubscribe`: the chat under `id` is no longer sent; no answer. */
        ChatUnsubscribe: {
            /** The `id` the chat was subscribed under. */
            id: string;
            /** `unsubscribe`. */
            type: "unsubscribe";
        };
        /** What a script's check found over the fixture history. */
        CheckReport: {
            /** Bars in the fixture history. */
            bars: number;
            /** What the run holds at its end. */
            drawings: components["schemas"]["Drawn"];
            /** Why the run stopped, `null` when it ran to the end. */
            fault: (string | null);
            /** The model's invariants against the run. */
            invariants: components["schemas"]["Invariant"][];
            /** What the script logged. */
            logs: string[];
            /** How long the run took, in milliseconds. */
            ms: number;
            /** One row per plot the script draws. */
            plots: components["schemas"]["PlotStats"][];
            /** The author's tests. */
            tests: components["schemas"]["TestResult"][];
        };
        /** One control chip: `value` is the word it posts back on change. */
        Chip: {
            /** Whether the chip cannot be picked; `reason` says why when it is the session's. */
            disabled: boolean;
            /** The chip's face. */
            label: string;
            /** Whether the draft currently has this value. */
            on: boolean;
            /** Why it is disabled, where the session and pairs would meet. */
            reason?: (string | null);
            /** The word it posts back on change. */
            value: string;
        };
        /** How far back each history read reaches for one class, one row per product and granularity some provider serves. */
        ClassCoverage: {
            /** One of `classes` on `data/coverage`. */
            class: string;
            /** The session an intraday chart of the class is born on and an alert naming none reads: the last chosen on a chart of the class (`chart.session.<class>`), else a future's `extended` and any other class's `regular`. */
            default_session: components["schemas"]["EquitySession"];
            rows: components["schemas"]["HistoryRow"][];
        };
        /** An item of a class. */
        Classed: {
            /**
             * The contract a chart view's continuous future draws where no provider serves the roll's bars; absent
             * otherwise.
             */
            charted?: (components["schemas"]["Instrument"] | null);
            /** The class word: `equity`, `option`, `future`, `future_option`, `crypto`, `forex` or `index`. */
            class: string;
            /** What the contract trades by: the facts known, no others. */
            facts: components["schemas"]["Facts"];
            /** The item, `kind:key`. */
            item: string;
            /** A spread's legs, absent on any other. */
            legs?: (components["schemas"]["SpreadLeg"][] | null);
            /** How a price is written: `32nds` for a rates future quoted in them, else `decimal`. */
            price_format: string;
            /**
             * The instrument an order on the item names, `null` for one that takes none (an index, a forex pair, a spread)
             * and a continuous future, whose chart view states its own: there, absent while the kernel reads it.
             */
            trades_as?: (components["schemas"]["Instrument"] | null);
            /**
             * Why a chart view's continuous future or future option trades as none, beside `trades_as` `null`; absent
             * otherwise.
             */
            trades_as_why?: (string | null);
            /** An option's underlying as an item, absent on any other. */
            underlying?: (string | null);
        };
        /**
         * Tri-state label edit for [`AnnotationPatch::label`]: `Set` writes a label,
         * `Clear` removes it. The third state — "leave the label untouched" — is the
         * ABSENCE of a `ClearableLabel` (i.e. the patch field is `None`), NOT a variant
         * here. So `label: None` = no change; `label: Some(Clear)` = remove the label;
         * `label: Some(Set(s))` = set the label to `s`.
         */
        ClearableLabel: ({
            /** The label to write. */
            set: string;
        } | "clear");
        /** One `acted` event of a client session. */
        ClientAct: {
            /** The Unix second it acted. */
            at_utc: number;
            /** The node it changed, when it names one. */
            node: (string | null);
            /** The event's `seq`. */
            seq: number;
            /** The act in words, as the event's. */
            title: string;
            /** The event's `undo` while its frame is still the desk's newest `desk/<desk>/undo`. */
            undo: (components["schemas"]["Undo"] | null);
        };
        /** What an outside MCP client calls itself, told as `x-taji-client`: a label, never a grant. */
        ClientRef: {
            /** The first agent id of the Agent panel's adapters that the lowercased `name` holds. */
            mark: (string | null);
            /** The client's own name (`clientInfo.name`). */
            name: string;
            /** One per bridge connection. */
            session: string;
            /** The client's title for this session, when it told one. */
            title: (string | null);
            /** The client's version, when it told one. */
            version: (string | null);
        };
        /** One outside MCP client session on a desk: the client as its newest act told it, its acts newest first. */
        ClientSession: {
            acts: components["schemas"]["ClientAct"][];
            /** Its first act on the desk, a Unix second. */
            first_at_utc: number;
            /** Its newest act on the desk, a Unix second. */
            last_at_utc: number;
            /** The Agent panel adapter's id its name holds, for the mark beside it. */
            mark: (string | null);
            /** The client's own name. */
            name: string;
            /** One per bridge connection. */
            session: string;
            /** The client's title for this session, when it told one. */
            title: (string | null);
            /** The client's version, when it told one. */
            version: (string | null);
        };
        /** The outside MCP client sessions that acted on a desk, newest `last_at_utc` first. */
        ClientSessions: components["schemas"]["ClientSession"][];
        /** The windows that hold a page token. */
        Clients: {
            /** How many pages bought the `page` token through `/app/token`, a sheet counting none: how a script knows a window loaded. */
            clients: number;
        };
        /** What `watches/clone` answers: the copies made. */
        ClonedWatches: {
            /** The copies' ids, in the order of the ids asked. */
            ids: string[];
            /** The path of the Desk's watches. */
            node: string;
        };
        /** A refusal's code: one condition, answered with one status. */
        Code: ("action" | "alias" | "approved" | "at_utc" | "bad_agent" | "bad_args" | "bad_ask" | "bad_config" | "bad_desk" | "bad_device" | "bad_session" | "class" | "content" | "continuous" | "current" | "data_budget" | "env" | "fields" | "hours" | "id" | "ids" | "images" | "kind" | "lookahead" | "mentions" | "name" | "on" | "option" | "password" | "q" | "reads" | "source" | "target_from" | "test" | "text" | "title" | "upgrade" | "url" | "value" | "venue" | "wrong_class" | "code" | "login" | "passkey" | "token" | "unauthorized" | "budget" | "hand" | "origin" | "plugin_disabled" | "reports_off" | "scope" | "secret" | "state_dir" | "account" | "chat" | "definition" | "desk" | "device" | "field" | "flow" | "layout" | "list" | "no_approval" | "no_binding" | "no_capture" | "no_channel" | "no_code" | "no_dataset" | "no_expiry" | "no_group" | "no_node" | "no_pane" | "no_plan" | "no_product" | "no_verb" | "not_found" | "not_listed" | "note" | "pane" | "provider" | "queued" | "report" | "request" | "series" | "session" | "sound" | "step" | "symbol" | "task" | "unknown" | "unknown_pane" | "unknown_route" | "unknown_split" | "watch" | "not_a_proxy" | "account_required" | "already_sealed" | "ambiguous" | "arming" | "budget_unset" | "busy" | "callback" | "cancelled" | "captcha" | "claim" | "class_required" | "class_unsupported" | "client_id" | "closing" | "consent" | "declined" | "denied" | "device_invalid" | "device_unavailable" | "duplicate" | "editing" | "env_mismatch" | "exchange" | "expired" | "extended_bracket" | "fetch_first" | "fetching" | "flat" | "gateway" | "halted" | "held" | "held_exits" | "history_loading" | "holds_exits" | "holds_secret" | "idle" | "in_flight" | "incapable" | "installed" | "invalid_key" | "key" | "last_layout" | "linking" | "list_full" | "list_shown" | "live_intent" | "locked" | "manifest" | "many_agentic" | "method" | "move_first" | "moved" | "no_accounts" | "no_agent" | "no_agentic" | "no_basis" | "no_desk" | "no_device" | "no_feed" | "no_images" | "no_multiplier" | "no_room" | "no_route" | "no_source" | "no_spot" | "no_window" | "node" | "not_active" | "not_adoptable" | "not_bound" | "not_by_hand" | "not_confirmed" | "not_installed" | "not_live" | "not_open" | "not_running" | "not_sealed" | "not_sighted" | "not_working" | "partly_filled" | "nothing_staged" | "one_click_off" | "penalized" | "popup_open" | "port" | "queue" | "reach" | "reason_required" | "record" | "redirect" | "refused" | "register_refused" | "rejected" | "report_url" | "rev" | "seam" | "sent" | "settling" | "stale_draft" | "starting" | "state" | "stateless" | "stopped" | "storage_failed" | "superseded" | "through_market" | "unlinked" | "unsealed" | "unsupported" | "vault" | "vault_busy" | "vault_locked" | "venue_closed" | "write" | "wrong_agent" | "wrong_password" | "agent_quit" | "cursor_expired" | "lapsed" | "image" | "mention" | "too_large" | "not_text" | "host" | "check" | "compile" | "intent_id_reused" | "no_replay" | "not_linked" | "not_macos" | "too_many_rows" | "approvals_full" | "rate_limited" | "head_too_large" | "desk_failed" | "internal" | "io" | "no_window_build" | "panicked" | "registration" | "restore" | "rows" | "spawn" | "store" | "unknowable" | "unsaved" | "no_bundle" | "no_register" | "not_served" | "agent" | "artifact" | "channel" | "config" | "mode" | "no_chain" | "register" | "registry" | "remote" | "send_failed" | "signature" | "start" | "unreachable" | "vendor" | "voice" | "app_gone" | "no_answer" | "no_registry" | "not_ready" | "capture" | "start_timeout" | "timeout");
        /** One key of a product's row objects. */
        ColumnDecl: {
            /** One sentence on what the column holds. */
            doc?: (string | null);
            /** Computed under the product's `model`, not observed. */
            estimated?: boolean;
            /**
             * How the kernel folds the column over a time slice; a `cells` column
             * alone. `sum`: summed per price (a list) or over the slice (a scalar);
             * absent: the shape's fold.
             */
            fold?: (components["schemas"]["ColumnFold"] | null);
            /** The key in each row object. */
            name: string;
            /** Whether a row may hold `null`; false when absent. */
            nullable: boolean;
            /** The key's type. */
            type: components["schemas"]["ColumnType"];
            /** What its numbers count; an int, float, decimal or list column's alone. */
            unit?: (components["schemas"]["Unit"] | null);
        };
        /** How the kernel folds a `cells` column over a time slice, its manifest word. */
        ColumnFold: "sum";
        /**
         * A column's type, each its one JSON form in a row: a string, an integer, a
         * number, a decimal string, a boolean, a `YYYY-MM-DD` string, or an array of
         * its item's form.
         */
        ColumnType: ("string" | "int" | "float" | "decimal" | "bool" | "date" | "list<float>" | "list<decimal>" | "list<int>");
        /** One computed drawing over its span of the pane's bars. */
        ComputedDrawing: ({
            /**
             * The first bar time of the span, UTC seconds; `null` with every figure when the latest anchor precedes
             * the bars.
             */
            from: (number | null);
            /** The drawing's id, `null` for an unsaved one. */
            id: (string | null);
            /** The last bar time of the span, UTC seconds. */
            to: (number | null);
        } & ({
            /** The closes' least-squares line. */
            base: ((string | null)[] | null);
            /** The base less 2 standard errors. */
            lower: ((string | null)[] | null);
            /** 0 on a flat series. */
            pearson_r: (number | null);
            tool: "regression_trend";
            /** The base plus 2 standard errors. */
            upper: ((string | null)[] | null);
        } | {
            /** Each bar's time, UTC seconds. */
            t: (number[] | null);
            tool: "anchored_vwap";
            /** Each bar's VWAP, `null` until volume trades. */
            v: ((string | null)[] | null);
        } | {
            profile: (components["schemas"]["VolumeProfile"] | null);
            tool: "fixed_range_volume_profile";
        } | {
            profile: (components["schemas"]["VolumeProfile"] | null);
            tool: "anchored_volume_profile";
        }));
        /** The drawings the kernel computes off a pane's bars. */
        ComputedDrawings: {
            drawings: components["schemas"]["ComputedDrawing"][];
        };
        /**
         * One condition on the spot: against a price (a channel's second price is
         * `upper`), a move over the last `bars` closed bars, `value` in price
         * units, or percent of the close `bars` back for a `_pct` word; or against
         * the annotation `drawing` on the watch's symbol, its level computed each
         * poll; or, `Indicator`, one whose source (`of`) or a bound is a built-in
         * indicator's plot, computed each poll over its chart's bars. First, so a
         * row holding `of` is never read as a price or a move.
         */
        Condition: ({
            /** Closed bars back the move is measured from, for a moving `when`; `None` otherwise. */
            bars?: (number | null);
            of: components["schemas"]["Operand"];
            price?: (components["schemas"]["Operand"] | null);
            upper?: (components["schemas"]["Operand"] | null);
            /** The size of the move, for a moving `when`; `None` otherwise. */
            value?: (number | null);
            when: components["schemas"]["When"];
        } | {
            /** The price compared with; a channel's one bound, `upper` its other. */
            price: number;
            /** A channel's second price; `None` for a level. */
            upper?: (number | null);
            when: components["schemas"]["When"];
        } | {
            /** Closed bars back the move is measured from, 1 to 300. */
            bars: number;
            /** The move that trips it: price units, or percent of the close `bars` back for a `_pct` `when`. */
            value: number;
            when: components["schemas"]["When"];
        } | {
            /** The annotation's id, a UUID. */
            drawing: string;
            /** The drawing's kind, as its extend flags now make it. */
            shape: components["schemas"]["Shape"];
            when: components["schemas"]["When"];
        });
        /**
         * One [`Constraints`] field, or one kind of `activate` rule: the word an
         * adapter's `OrderCoverage.constraints` declares and a refusal names.
         */
        ConstraintWord: (("all_or_none" | "activate" | "activate_volume" | "activate_change" | "activate_margin" | "activate_fill" | "activate_at" | "trigger" | "rules_cancel" | "rules_outside_rth" | "route" | "peg" | "peg_offset" | "peg_offset_half" | "peg_min_qty" | "peg_compete_size" | "show_only" | "non_display" | "add_liquidity" | "book_only" | "discretionary_price" | "discretionary_to_limit" | "min_qty" | "sweep_to_fill" | "not_held" | "active" | "inactive" | "randomize_size" | "randomize_price" | "price_mgmt" | "marketable_to_bbo" | "imbalance_only" | "post_to_ats" | "duration_secs" | "scale" | "algo" | "block" | "delta_hedge" | "do_not_reduce" | "tax_lot" | "activation_price" | "stop_link" | "limit_link" | "all_shares") | "adjust" | "oca" | "cross_expiry");
        /**
         * The fill, activation, routing and pricing conditions a venue holds on an
         * order. Each field set is a [`ConstraintWord`]; the stadium actor refuses
         * one the account's adapter does not declare. A time the order is good until
         * is `Tif::Gtd(GoodTill::At)`, not a constraint.
         */
        Constraints: {
            /**
             * The order activates once these rules hold, each joined to the next by
             * its `join`.
             */
            activate?: components["schemas"]["Rule"][];
            /** The order activates at this instant. */
            activate_at?: (string | null);
            /** The price at which the order activates, > 0. */
            activation_price?: (string | null);
            /**
             * A good-till-cancelled scale or `ad` algo order works only inside this
             * window.
             */
            active?: (components["schemas"]["Window"] | null);
            /** Only adds liquidity on the route; needs `book_only`. */
            add_liquidity?: boolean;
            /** A venue execution algorithm works the limit. */
            algo?: (components["schemas"]["Algo"] | null);
            /** Fills whole or not at all. */
            all_or_none: boolean;
            /** A closing order for the whole position, whatever `qty` says. */
            all_shares?: boolean;
            /** An option order of 50 contracts or more sent as a block; an option alone. */
            block?: boolean;
            /** Never re-routed off the route named. */
            book_only?: boolean;
            /**
             * The venue delta-hedges each fill with a market order on the
             * underlying; a single-leg option alone.
             */
            delta_hedge?: boolean;
            /** Shown this far inside the price actually willing to pay. */
            discretionary_price?: (string | null);
            /** A primary-peg order takes its discretion up to its limit. */
            discretionary_to_limit?: boolean;
            /** Not reduced for an ex-dividend date. */
            do_not_reduce?: boolean;
            /** Seconds the order works, > 0, on a Gtd, whose date it replaces. */
            duration_secs?: (number | null);
            /** An auction order that only offsets the imbalance; a Moc, Loc, Moo or Loo. */
            imbalance_only?: boolean;
            /** Placed deactivated: held at the venue, not worked. */
            inactive?: boolean;
            /**
             * What a trailing stop limit's `limit_offset` is offset from, and in
             * what unit.
             */
            limit_link?: (components["schemas"]["PriceLink"] | null);
            /** A marketable order routes to the best bid or offer. */
            marketable_to_bbo?: boolean;
            /** No fill smaller than this many shares, 1 up to `qty`; a whole `qty`. */
            min_qty?: (number | null);
            /** Shown to no one. */
            non_display?: boolean;
            /** The venue works it at its own discretion in time and price. */
            not_held?: boolean;
            /** What the order's price is pegged to. */
            peg?: (components["schemas"]["Peg"] | null);
            /**
             * The least size a `best` peg competes against, on an alternative
             * trading system route.
             */
            peg_compete_size?: (number | null);
            /**
             * The least a pegged order trades at once, on an alternative trading
             * system route.
             */
            peg_min_qty?: (number | null);
            /**
             * The peg's offset: an amount, or a percent on a `best` peg on an
             * alternative trading system route.
             */
            peg_offset?: (components["schemas"]["Offset"] | null);
            /**
             * A `mid` peg's offset when the spread is an odd number of cents wide, on
             * an alternative trading system route.
             */
            peg_offset_half?: (string | null);
            /** Seconds parked on the venue's own ATS before it routes out, > 0. */
            post_to_ats?: (number | null);
            /** The venue's price-management algorithm prices it. */
            price_mgmt?: boolean;
            /** The venue randomizes the order's price; a volatility order alone takes it. */
            randomize_price?: boolean;
            /** The venue randomizes the order's size; a volatility order alone takes it. */
            randomize_size?: boolean;
            /**
             * A venue route id off `trading/<acct>/account.routes`; `None` is the
             * venue's default.
             */
            route?: (string | null);
            /**
             * The rules, `activate_at` among them (a cancel-at), cancel the order
             * instead of activating it.
             */
            rules_cancel?: boolean;
            /** The rules are also watched outside regular hours. */
            rules_outside_rth?: boolean;
            /**
             * A ladder of limits below (a buy) or above (a sell) the first; a limit
             * alone.
             */
            scale?: (components["schemas"]["Scale"] | null);
            /**
             * Shares shown of the order, a positive whole number; a limit or
             * stop-limit only.
             */
            show_only?: (string | null);
            /** What a trailing stop's trail is offset from. */
            stop_link?: (components["schemas"]["LinkBasis"] | null);
            /** Takes every price on the book at once rather than routing. */
            sweep_to_fill?: boolean;
            /** Which lots a closing order sells. */
            tax_lot?: (components["schemas"]["TaxLot"] | null);
            /** What prices the order's own stop. */
            trigger?: (components["schemas"]["Trigger"] | null);
        };
        /**
         * The fill, activation, routing and pricing conditions a venue holds on an
         * order. Each field set is a [`ConstraintWord`]; the stadium actor refuses
         * one the account's adapter does not declare. A time the order is good until
         * is `Tif::Gtd(GoodTill::At)`, not a constraint.
         */
        ConstraintsAsk: {
            /**
             * The order activates once these rules hold, each joined to the next by
             * its `join`.
             */
            activate?: components["schemas"]["RuleAsk"][];
            /** The order activates at this instant. */
            activate_at?: (string | null);
            /** The price at which the order activates, > 0. */
            activation_price?: (string | number | null);
            /**
             * A good-till-cancelled scale or `ad` algo order works only inside this
             * window.
             */
            active?: (components["schemas"]["WindowAsk"] | null);
            /** Only adds liquidity on the route; needs `book_only`. */
            add_liquidity?: boolean;
            /** A venue execution algorithm works the limit. */
            algo?: (components["schemas"]["AlgoAsk"] | null);
            /** Fills whole or not at all. */
            all_or_none: boolean;
            /** A closing order for the whole position, whatever `qty` says. */
            all_shares?: boolean;
            /** An option order of 50 contracts or more sent as a block; an option alone. */
            block?: boolean;
            /** Never re-routed off the route named. */
            book_only?: boolean;
            /**
             * The venue delta-hedges each fill with a market order on the
             * underlying; a single-leg option alone.
             */
            delta_hedge?: boolean;
            /** Shown this far inside the price actually willing to pay. */
            discretionary_price?: (string | number | null);
            /** A primary-peg order takes its discretion up to its limit. */
            discretionary_to_limit?: boolean;
            /** Not reduced for an ex-dividend date. */
            do_not_reduce?: boolean;
            /** Seconds the order works, > 0, on a Gtd, whose date it replaces. */
            duration_secs?: (number | null);
            /** An auction order that only offsets the imbalance; a Moc, Loc, Moo or Loo. */
            imbalance_only?: boolean;
            /** Placed deactivated: held at the venue, not worked. */
            inactive?: boolean;
            /**
             * What a trailing stop limit's `limit_offset` is offset from, and in
             * what unit.
             */
            limit_link?: (components["schemas"]["PriceLinkAsk"] | null);
            /** A marketable order routes to the best bid or offer. */
            marketable_to_bbo?: boolean;
            /** No fill smaller than this many shares, 1 up to `qty`; a whole `qty`. */
            min_qty?: (number | null);
            /** Shown to no one. */
            non_display?: boolean;
            /** The venue works it at its own discretion in time and price. */
            not_held?: boolean;
            /** What the order's price is pegged to. */
            peg?: (components["schemas"]["PegAsk"] | null);
            /**
             * The least size a `best` peg competes against, on an alternative
             * trading system route.
             */
            peg_compete_size?: (number | null);
            /**
             * The least a pegged order trades at once, on an alternative trading
             * system route.
             */
            peg_min_qty?: (number | null);
            /**
             * The peg's offset: an amount, or a percent on a `best` peg on an
             * alternative trading system route.
             */
            peg_offset?: (components["schemas"]["OffsetAsk"] | null);
            /**
             * A `mid` peg's offset when the spread is an odd number of cents wide, on
             * an alternative trading system route.
             */
            peg_offset_half?: (string | number | null);
            /** Seconds parked on the venue's own ATS before it routes out, > 0. */
            post_to_ats?: (number | null);
            /** The venue's price-management algorithm prices it. */
            price_mgmt?: boolean;
            /** The venue randomizes the order's price; a volatility order alone takes it. */
            randomize_price?: boolean;
            /** The venue randomizes the order's size; a volatility order alone takes it. */
            randomize_size?: boolean;
            /**
             * A venue route id off `trading/<acct>/account.routes`; `None` is the
             * venue's default.
             */
            route?: (string | null);
            /**
             * The rules, `activate_at` among them (a cancel-at), cancel the order
             * instead of activating it.
             */
            rules_cancel?: boolean;
            /** The rules are also watched outside regular hours. */
            rules_outside_rth?: boolean;
            /**
             * A ladder of limits below (a buy) or above (a sell) the first; a limit
             * alone.
             */
            scale?: (components["schemas"]["ScaleAsk"] | null);
            /**
             * Shares shown of the order, a positive whole number; a limit or
             * stop-limit only.
             */
            show_only?: (string | number | null);
            /** What a trailing stop's trail is offset from. */
            stop_link?: (components["schemas"]["LinkBasis"] | null);
            /** Takes every price on the book at once rather than routing. */
            sweep_to_fill?: boolean;
            /** Which lots a closing order sells. */
            tax_lot?: (components["schemas"]["TaxLot"] | null);
            /** What prices the order's own stop. */
            trigger?: (components["schemas"]["Trigger"] | null);
        };
        /** The ticket's chips. */
        Controls: {
            /** The draft's risk budget, `""` with none. */
            budget: string;
            budgets: components["schemas"]["BudgetChip"][];
            /** The take and stop toggles. */
            exits: components["schemas"]["Toggle"];
            /** The session "Fill order outside RTH" sends: `24h` at night, else `extended`. */
            outside_rth: components["schemas"]["EquitySession"];
            /** `REGULAR`, `EXTENDED`, `24H`, posting the lower-case word. */
            session: components["schemas"]["Chip"][];
            /** `DAY`, `GTC`, and `IOC` always disabled. */
            tif: components["schemas"]["Chip"][];
        };
        /** What a provider's bars cost to ask. */
        Cost: ("free" | "metered");
        /** Where each source serves and where each venue trades, linked or not. */
        Coverage: {
            /** Every instrument class, in order: `equity`, `index`, `future`, `option`, `crypto`, `future_option`, `forex`. */
            classes: string[];
            /** One row per provider and class. */
            data: components["schemas"]["SourceCoverage"][];
            /** The one read with no class, `null` where no source holds the role. */
            economic: (components["schemas"]["EconomicCoverage"] | null);
            /** One row per venue and class. */
            execution: components["schemas"]["VenueCoverage"][];
            /** Vendors the build audits and has no adapter for. */
            no_adapter: components["schemas"]["UnadaptedCoverage"];
            /** Classes `classes` has no word for (`cfd`), per vendor. */
            unclassed: components["schemas"]["UnwordedClass"][];
        };
        /** Where the user's crosshair rests and what they selected, as the window last posted it: every member `null` until it posts one, always headless, and once its Desk is deleted. Never recorded. */
        Crosshair: {
            /** When it was posted, UTC seconds. */
            at_utc: (number | null);
            /** The Desk's id. */
            desk: (string | null);
            /** The pane the pointer last rested on. */
            pane: (number | null);
            /** The price under the crosshair; `null` off every plot. */
            price: (number | null);
            /** The ids of the selected chart objects. */
            selection: (string[] | null);
            /** The bar's `t`, UTC seconds; `null` off every plot. */
            time: (number | null);
        };
        /**
         * Where the window's crosshair rests. The window posts it once the crosshair
         * rests 250 ms and on every selection change; it replaces the node whole.
         */
        Cursor: {
            /** The Desk's id. */
            desk: string;
            /** The pane's id. */
            pane: number;
            /** The price under the crosshair; `null` off the chart. */
            price: (number | null);
            /** The ids of the selected chart objects. */
            selection: (string[] | null);
            /** UTC seconds; `null` off the chart. */
            time: (number | null);
        };
        /** A TypeScript indicator and its optional tests, checked and stored on a Desk. */
        CustomIndicator: {
            /** `[a-z][a-z0-9_]`, 64 at most, and no registered indicator's. */
            name: string;
            /** The TypeScript indicator source (`@taji/indicators`), 256 KiB at most. */
            source: string;
            /** Optional test module for the indicator, 256 KiB at most. */
            test: (string | null);
        };
        /**
         * The `data` node itself: what `get/bars` can answer from, the words it takes,
         * the reads under it, and the hub's own open upstreams. Above every Session,
         * like `link` — a key belongs to the device.
         *
         * `vendor` is the LINKED venue's own word, so a client reads which venue would
         * answer a bars fetch rather than a venue this node named by habit. `cache` is
         * the dataset cache's directory, and the ONE local store these reads have.
         * `hub` is one row per LIVE upstream, which is state rather than
         * configuration: it is empty until something subscribes.
         */
        Data: {
            /** The store's directory (`TAJI_STORE_DIR`, else `~/.local/share/taji/store`), the ONE local store these reads have. */
            cache: string;
            /** The open vendor upstreams (`data/hub`). */
            hub: components["schemas"]["Upstreams"];
            /** The reads under the node: the data products, then the node's own. */
            reads: string[];
            /** The named words of the `timeframe` `get/bars` takes. */
            timeframes: string[];
            /** The linked venue's own word, `null` when no venue key is linked. */
            vendor: (string | null);
        };
        /** The device's data budget, which holds every fetch. */
        DataBudget: {
            /** USD, a decimal string ≥ 0; 0 counts as set. */
            data_budget: string;
        };
        /** A data provider's key into the vault. */
        DataKey: {
            /** The provider's API key; a captured sign-in's refresh token. Blank is 400. */
            key: string;
            /**
             * The provider's wire word: a metered, keyed or series source, a captured
             * sign-in, or a plugin whose `[sign_in]` is a key.
             */
            provider: string;
            /** A captured sign-in's device token, beside its refresh token; refused for any other provider. */
            secret?: (string | null);
        };
        /** What `link/data/link` answers: the node, and for a keyed source its plan per class. */
        DataLinked: {
            /** The path of the node the verb acted on. */
            node: string;
            /** The `/ws/live` number of the last frame the verb sent, absent where it sent none: a frame at or past it covers the change. */
            seq?: number;
            /** Per class `realtime`, `delayed`, `history`, `refused` or `null`; absent for a source that is not keyed. */
            tier?: ({ [key: string]: (components["schemas"]["Access"] | null) } | null);
        };
        /**
         * One data product a provider may serve, in the words `data/coverage` renders.
         * Account reads (fills, balances, watchlists, alerts) are not data products.
         */
        DataProduct: (("bars" | "trades" | "quotes" | "depth" | "chains" | "corporate_actions" | "news" | "screener" | "fundamentals" | "earnings") | "filings" | "filing_sections" | "insider_trades" | "holdings" | "ownership_stakes" | "executive_comp" | "search" | "statistics" | "imbalance" | "status" | "instrument" | "details" | "series" | "economic" | "ipos" | "index_daily" | "constituents" | "option_flow" | components["schemas"]["ProductSlot"]);
        /** The data provider whose key, or plugin sign-in, leaves the vault. */
        DataSource: {
            /** The provider's wire word, as `link/data/link` takes it. */
            provider: string;
        };
        /** What the device's data pulls have cost. */
        DataSpend: {
            /** The pull log's sum, what a 402 counts, the buys under way included; dollars as a decimal string. */
            spent_usd: string;
        };
        /** What `link/data/unlink` answers. */
        DataUnlinked: {
            /** Always `null`: the key has left the vault. */
            provider: null;
        };
        /** One dataset off the store's catalog, by where its rows came from. */
        Dataset: ({
            /** The basis the held rows are on. */
            adjustment: ("raw" | "split" | "split-spinoff" | "split-dividend-spinoff");
            /** What the pulls cost, dollars as a decimal string. */
            cost_usd: string;
            /** The catalog id: `bars:<provider>:<SYMBOL>:<1m|D>:<adjustment>` or `chains:<provider>:<UNDERLYING>`. */
            dataset_id: string;
            /** The Desk that ran the read, empty for none. */
            desk_id: string;
            /** The newest pull's UTC second. */
            fetched_at_utc: number;
            /** Each answered pull, with its cost. */
            fetches: components["schemas"]["Fetch"][];
            /** The widest span held, `[from_utc, to_utc)`; `null` where none is. */
            from_utc: (number | null);
            origin: "provider";
            /** The provider's wire word. */
            provider: string;
            /** Rows held. */
            rows: number;
            /** The item as a read spells it. */
            symbol: string;
            /** Which tier the price came off, `plan` or `usage`; `null` where the provider has none or its probe never answered. */
            tier: (string | null);
            /** The bar timeframe held, `1m` or `D`. */
            timeframe: ("1m" | "5m" | "15m" | "30m" | "1h" | "4h" | "D" | "W" | "M" | "Y");
            /** The span's exclusive end, UTC seconds; `null` where none is held. */
            to_utc: (number | null);
            /** The provider's own name for the dataset, `null` where it has none. */
            vendor_dataset: (string | null);
        } | {
            /** When a row becomes knowable, `null` for a `file`. */
            available: (components["schemas"]["Available"] | null);
            /** The value columns in the input's order; empty for a `file`. */
            columns: string[];
            /** Zero: a registration costs nothing, as a decimal string. */
            cost_usd: string;
            /** `series:<name>@<N>`. */
            dataset_id: string;
            /** The Desk the registration was made against. */
            desk_id: string;
            /** The UTC second it was registered. */
            fetched_at_utc: number;
            /** The first row's time, UTC seconds; `null` for a `file`. */
            from_utc: (number | null);
            /** How it was made, a word recorded and never executed; `null` where not given. */
            how: (string | null);
            kind: components["schemas"]["DatasetKind"];
            /** The name it was registered under, the `<name>` of `series:<name>`. */
            name: string;
            origin: "custom";
            /** Rows held; zero for a `file`. */
            rows: number;
            /** The input file's own hash. */
            sha256: string;
            /** Where the data came from, a word recorded and never executed. */
            source: string;
            /** `series:<name>`. */
            symbol: string;
            /** The last row's time, UTC seconds; `null` for a `file`. */
            to_utc: (number | null);
            /** Where it was fetched from, a word recorded and never executed; `null` where not given. */
            url: (string | null);
            /** The registration's version; the same bytes re-declared are the next. */
            version: number;
        });
        /** A dataset, named as `data/datasets` lists it. */
        DatasetKey: (string | number);
        /**
         * What a registered dataset is. A `File` is hashed and declarable and nothing
         * more: it is never served to a reader.
         */
        DatasetKind: ("bars" | "series" | "file");
        /** The datasets this device holds, bought and registered alike, newest first. */
        Datasets: {
            datasets: components["schemas"]["Dataset"][];
        };
        /** Today's P&L, the ET day the clock is in (a coin's part from 16:00 ET of the previous NYSE session's date, a stock's prior close). */
        Day: {
            /** What the same executions made today as a brokerage's day P&L states it: a part held into the day (today's reductions take it first) from its prior close, a lot opened today from its entry, never from an older one. The prior close is the daily bar's close of the trading day before the day's date exactly as the vendor serves it (`quotes::prior_close`, the quote's `prev_close` rule), read for each day until it is served, then fixed until the next; a read of another day (a Mac that slept through midnight) is none. An equity's or index's is its last regular session's (never a minute's close), a future's its last trade date's (a lot held from Friday is measured from Friday's on Saturday, Sunday and Monday, and the 18:00 Globex roll changes nothing), a coin's the close of its last 1-minute bar before its day starts; each is unpriced until that bar is served, and an option has none. */
            closed: string;
            /** The fees the venue charged since, booked against the day and never a fill (the key-and-secret venue's `FEE` and `CFEE` activities, posted end of day, asked every ten minutes); `[]` and `fees` `"0"` when it charged none, both `null` from a venue that states none. */
            fee_rows: (components["schemas"]["FeeRow"][] | null);
            /** The sum of `fee_rows`; `null` from a venue that states none. */
            fees: (string | null);
            /** How many executions `…/fills` lists since, whoever placed them. */
            fills: number;
            /** `pnl` over the equity the day started on (the venue's equity less `pnl`); `null` until the venue answers its equity. */
            pct: (string | null);
            /** `closed`, `unrealized` and `fees` together; `null` with no fill, fee or open row. */
            pnl: (string | null);
            /** What the executions booked against the average cost each met, the journal's fills and the venue's own folded in time order by one rule, gross of money fees (a buy's fee in kind is in the cost). */
            realized: string;
            /** Midnight America/New_York. */
            since_utc: number;
            /** How many of today's executions closed a lot whose basis Taji cannot state (opened outside Taji before today, or added to since midnight), which book no `realized`, or closed a part held into the day with no prior close, which adds nothing to `closed`; plus how many open rows hold a part into the day with no prior close, which adds no `unrealized`. */
            unpriced: number;
            /** What the open rows made today by the same rule: the part held into the day from its prior close, the rest from today's entry. `null` where no row has one. */
            unrealized: (string | null);
            /** How many of those the venue reports of an order no journal of ours names (placed outside Taji). */
            venue_fills: number;
        };
        /** The exit pair a switched-on exit starts at. */
        DefaultPair: {
            /** The stop price, 25 ticks off the anchor and snapped to the instrument's tick. */
            stop: string;
            stop_by: components["schemas"]["ExitBy"];
            /** The take price, 75 ticks off the anchor and snapped to the instrument's tick. */
            take: (string | null);
            take_by: (components["schemas"]["ExitBy"] | null);
        };
        /** What `report/send` answers once the site took the report. */
        Delivered: {
            /** The report's id. */
            id: string;
            /** The site's receipt, as `sent.json` now holds it. */
            receipt: string;
            /** When the site took it, RFC 3339 UTC to the millisecond. */
            sent_at: string;
        };
        /** A closed window's leases ended. */
        Departed: {
            /** The indicator bindings reverted off the window's previews. */
            reverted: number;
        };
        /** A closed window, by its `/ws/live` hello's client id. */
        Departure: {
            /** The `client` of the socket's hello: that window's indicator preview leases end and their bindings revert. */
            client: string;
        };
        /** One of a desk's chats, as the agent lists it. */
        DeskChat: {
            /** The desk's id. */
            desk: string;
            /** The chat's id. */
            session: string;
        };
        /** A file written under a Desk's directory. */
        DeskFile: {
            /** The file's whole UTF-8 text. */
            body: string;
            /** `DESK.md` (64 KiB at most), `documents/<name>` (256 KiB; one plain name on every OS: not `.`/`..`, no `/`, `\` or `:`, no trailing `.` or space, no device name such as `CON` or `NUL`, 251 bytes at most). */
            file: string;
        };
        /** A Desk founded. */
        DeskFounded: {
            /** The new Desk's id. */
            desk: string;
            /** Its directory; `null` where the kernel holds no state directory. */
            path: (string | null);
        };
        /**
         * The canvas a layout record names: no tree (an empty canvas, which may
         * still hold a popup), or the split tree. Adjacently tagged on
         * `kind`/`value` so a variant is self-describing.
         */
        DeskLayoutRecord: ({
            kind: "empty";
        } | {
            kind: "tree";
            value: components["schemas"]["Tree"];
        });
        /** A Desk's new name. */
        DeskName: {
            /** The Desk's name; blank is 400. */
            name: string;
        };
        /** A note written on a Desk, persisting across a relaunch. */
        DeskNote: {
            /** Who wrote it, named on the `local` token alone (a seat runner's `seat:<name>`); absent or blank is `wire`. Another token's note is its own, `agent` on the `agent` token and `user` on the window's, and naming another author is 400. */
            author: (string | null);
            /** The note's text; blank is 400. */
            text: string;
        };
        /** The Desks in the order the window set. */
        DeskOrdering: {
            /** Every Desk's id once, in the new order; else 400 and nothing moves. */
            ids: string[];
        };
        /** The Desk a verb acted on. */
        DeskRef: {
            /** The Desk's id. */
            desk: string;
        };
        /** One Desk as the list reads it, and as `desks?q=` ranks it. */
        DeskRow: ({
            /** Whether it is the Desk the window shows. */
            active: boolean;
            /** When it was made, UTC seconds. */
            created_at: number;
            /** `DESK.md`'s first non-empty line, 200 chars at most; absent from the unranked list. */
            first_line?: (string | null);
            /** The Desk's id. */
            id: string;
            /** Its last genuine activity, UTC seconds. */
            last_active: number;
            /** The name the user gave it, `null` until one is given. */
            name: (string | null);
            /** How many notes it holds. */
            notes: number;
            /** What `desks?q=` scored it: 3 per query word in its name, 1 per query word in `DESK.md`, in its document names, in its notes and in each text a plugin searches on it; absent from the unranked list. */
            score?: (number | null);
        } & { [key: string]: string });
        /** A Desk at a glance, capped: what `desk/<id>` answers. */
        DeskSummary: ({
            /** Whether it is the active Desk. */
            active: boolean;
            /** The risk the Desk may take, dollars as a decimal string. */
            capital_allocation: string;
            /** When the Desk was made, UTC seconds; `null` without its record. */
            created_at: (number | null);
            /** The device's data ceiling (`link/data/budget`), dollars as a decimal string, "0" with none. */
            data_budget: string;
            data_spend: components["schemas"]["DataSpend"];
            /** The first 100 documents. */
            documents: components["schemas"]["DocumentRow"][];
            /** The Desk's id. */
            id: string;
            /** The first 12 KiB of `DESK.md`. */
            instructions: string;
            /** Its last genuine activity, UTC seconds; `null` without its record. */
            last_active: (number | null);
            layout: components["schemas"]["LayoutSummary"];
            /** The name the user gave it, `null` until one is given. */
            name: (string | null);
            /** The last 20 notes. */
            notes: components["schemas"]["Note"][];
            /** The Desk's directory, `null` with none (`TAJI_STATELESS=1`, a snapshot). */
            path: (string | null);
            /** Whether `instructions` was cut. */
            truncated: boolean;
        } & { [key: string]: unknown });
        /** A file written under a Desk. */
        DeskWritten: {
            /** Its size. */
            bytes: number;
            /** The Desk's id. */
            desk: string;
            /** The file, as sent. */
            file: string;
        };
        /** The Desks the list holds, in its own order, or those `desks?q=` ranks best first. */
        Desks: components["schemas"]["DeskRow"][];
        /** `line` and `column` are 1-based, `column` in characters; line 0 means no position. */
        Diagnostic: {
            /** The column of the fault, 1-based, in characters. */
            column: number;
            /** The line of the fault, 1-based; 0 is no position. */
            line: number;
            /** What the stripper found wrong. */
            message: string;
        };
        /** `Row`: `a` left of `b`. `Col`: `a` above `b`. */
        Dir: ("row" | "col");
        /** Which side's protectives the venue will hold. */
        DirectionScope: ("Any" | "SellToCloseOnly");
        /** The zone the window shows times in. */
        DisplayZone: {
            /** An IANA zone name. */
            display_tz: string;
        };
        /** The zone now set. */
        DisplayZoneSet: {
            /** An IANA zone name. */
            display_tz: string;
        };
        /** The gate's chip. */
        Disposition: {
            /** The chip's words: `REFUSED · <reason>` (the gate's, else the route's refusal), `ADVISORY · ASKING`, `ADVISORY · UNANSWERED` or `ADVISORY · CLEAR`. */
            chip: string;
            /** What the gate's answer means for the click. */
            note: string;
            tone: components["schemas"]["Tone"];
        };
        /** One document of a Desk, read whole. */
        Document: {
            /** The file's text. */
            body: string;
            /** Its size. */
            bytes: number;
            /** When it was last modified, UTC seconds. */
            modified_at: number;
            /** The file's name. */
            name: string;
        };
        /** One file under a Desk's `documents/`. */
        DocumentRow: {
            /** Its size. */
            bytes: number;
            /** When it was last modified, UTC seconds. */
            modified_at: number;
            /** The file's name, which `documents/<name>` reads it by. */
            name: string;
        };
        /** A Desk's documents by name, every file under its `documents/` including ones added by hand. */
        Documents: components["schemas"]["DocumentRow"][];
        /** The staged draft's fields written onto it, naming the `rev` the editor read. */
        DraftEdit: {
            /** A reprice walk on a limit without pairs or `replaces`, as `orders/<class>/place` takes it. */
            chase: (components["schemas"]["ChaseAsk"] | null);
            /** A spread's net-priced exits, positive amounts in the net's word, Taji supervising them from the entry's first fill. */
            exits?: (components["schemas"]["PairPoints"][] | null);
            /** `qty` as this percent of the row's buying power for the class at the anchor, floored to the lot; `null` is none. */
            funds_pct: (string | number | null);
            /** 1 to 4 legs, `kind.Spread.legs`' own spelling, options on `symbol`: the draft one spread at `net`; `null` is 400. */
            legs: (components["schemas"]["LegAsk"][] | null);
            /** A `stop_limit`'s limit price, on the instrument's tick; unstated or `null` it rests at the stop. An `edit` of `price` carries it by the entry's delta. */
            limit: (string | number | null);
            /** The live-intent rule, per order: `true` acts on a live account, 409 `not_live` on a paper or sim one; absent or `null` is `false`, 409 `live_intent` on a live one. */
            live: (boolean | null);
            /** A spread's net price; `null` sets it at the legs' mid once quoted. */
            net: (components["schemas"]["NetPriceAsk"] | null);
            /** A crypto pair's size in dollars, floor(notional ÷ price) to the pair's step. */
            notional: (string | number | null);
            /** As [`OneClick`]'s. */
            one_click: (boolean | null);
            /** The entry's shape, overruling the quadrant; `null` infers it. */
            order_type: (components["schemas"]["OrderType"] | null);
            /** The exit pairs, the quantity split evenly over them, the remainder on the first; beside `stop` or `takes` 400 `pairs or stop and takes`. */
            pairs?: (components["schemas"]["PairPoints"][] | null);
            /** The entry price, on the instrument's tick; `null` is 400 `price is a price`. An `edit` of it carries every pair by the entry's delta. */
            price: (string | number | null);
            /** Shares, contracts, or a spread's combos (default 1); above zero. */
            qty: (string | number | null);
            /** The draft's `rev` as the editor read it (the ticket's or the draft node's, or its own last `stage` or `edit` answer's): 409 `stale_draft` once another seat replaced it, nothing edited. */
            rev: string;
            /** Sizes floor(budget ÷ the mean per-share distance to the stops). */
            risk_budget: (string | number | null);
            /** The budget as a percent of the row's equity, to the cent toward zero; `null` is none. */
            risk_pct: (string | number | null);
            /** The sugar's stop-only runner beside the takes; absent or `null` `true`. */
            runner: (boolean | null);
            /** `null` returns it to the default: the clock's for a limit, regular otherwise. */
            session?: (components["schemas"]["DraftSession"] | null);
            /** On `stage` the draft's side, which `legs` makes a spread's; on `edit` a flip, the pairs mirrored about the price unless `pairs` restates them. */
            side?: (components["schemas"]["SideWord"] | null);
            /** A spread's contracts per leg, one whole count ≥ 1 each: the legs' ratios their quotient by the greatest common divisor and `qty` that divisor; `null` is none. */
            sizes: (number[] | null);
            /** Sugar in prices: one pair per take at this stop plus a stop-only runner unless `runner: false`, alone one stop-only pair, `null` none. */
            stop?: (components["schemas"]["StopPoint"] | null);
            /** The sugar's takes, prices; without `stop` 400 `takes need a stop`. */
            takes: ((string | number)[] | null);
            /** `DAY`, `GTC`, `IOC` or `FOK`. */
            tif?: (components["schemas"]["TifChip"] | null);
            /** A `trailing_stop`'s trail. */
            trail?: (components["schemas"]["DraftTrail"] | null);
        };
        /** The staged draft placed, as its sender was shown it. */
        DraftPlacing: {
            /** The sender's Unix millisecond past which the act is not sent: reaching the kernel later, 409 `expired`, `expired at <hh:mm:ss>, arrived <n> s late; nothing was sent`. Judged as it arrives, so an act held for approval is sent when approved, however late. */
            expires_at: (number | null);
            /** The opt-in to the legs Taji holds itself (`trading/exits`): the draft's `exits`, or pairs its row would not seat on the entry; absent `false`, 409 `held_exits` naming them, as `plans/arm`'s. */
            held: (boolean | null);
            /** A UUIDv7 the sender mints (RFC 9562 §5.7): the order goes out under it, and a repeat places nothing. Omitted, the kernel mints one. */
            intent_id: (string | null);
            /** The live-intent rule, per order: `true` acts on a live account, 409 `not_live` on a paper or sim one; absent or `null` is `false`, 409 `live_intent` on a live one. */
            live: (boolean | null);
            /** As [`OneClick`]'s. */
            one_click: (boolean | null);
            /** The staged draft's `rev` as the sender was shown it (the ticket's, or a `stage`/`edit` answer's): 400 `bad_ask` `draft/place names the draft's rev` without one, read after 409 `nothing_staged`. */
            rev: (string | null);
        };
        /** What `draft/stage` and `draft/edit` answer: the draft's node and the `rev` it was seated under. */
        DraftSeated: {
            /** The path of the node the verb acted on. */
            node: string;
            /** The uuid naming the draft's terms, which the draft node and the ticket carry: a seat that changes no field keeps it, any other mints a new one, and none outlives a restart. */
            rev: string;
            /** The `/ws/live` number of the last frame the verb sent, absent where it sent none: a frame at or past it covers the change. */
            seq?: number;
        };
        /** A draft's session, the three the ticket's chips show. */
        DraftSession: ("regular" | "extended" | "24h");
        /**
         * A draft staged: `{symbol, spot, side}` and an entry `price` beside the
         * draft's own fields. With `legs` neither `price` nor `side` is read.
         */
        DraftStaging: {
            /** A reprice walk on a limit without pairs or `replaces`, as `orders/<class>/place` takes it. */
            chase: (components["schemas"]["ChaseAsk"] | null);
            /** A spread's net-priced exits, positive amounts in the net's word, Taji supervising them from the entry's first fill. */
            exits?: (components["schemas"]["PairPoints"][] | null);
            /** `qty` as this percent of the row's buying power for the class at the anchor, floored to the lot; `null` is none. */
            funds_pct: (string | number | null);
            /** 1 to 4 legs, `kind.Spread.legs`' own spelling, options on `symbol`: the draft one spread at `net`; `null` is 400. */
            legs: (components["schemas"]["LegAsk"][] | null);
            /** A `stop_limit`'s limit price, on the instrument's tick; unstated or `null` it rests at the stop. An `edit` of `price` carries it by the entry's delta. */
            limit: (string | number | null);
            /** The live-intent rule, per order: `true` acts on a live account, 409 `not_live` on a paper or sim one; absent or `null` is `false`, 409 `live_intent` on a live one. */
            live: (boolean | null);
            /** A spread's net price; `null` sets it at the legs' mid once quoted. */
            net: (components["schemas"]["NetPriceAsk"] | null);
            /** A crypto pair's size in dollars, floor(notional ÷ price) to the pair's step. */
            notional: (string | number | null);
            /** The id of the chart drawing the draft came from, carried on the draft node until the next stage. */
            object: (string | null);
            /** As [`OneClick`]'s. */
            one_click: (boolean | null);
            /** The entry's shape, overruling the quadrant; `null` infers it. */
            order_type: (components["schemas"]["OrderType"] | null);
            /** The exit pairs, the quantity split evenly over them, the remainder on the first; beside `stop` or `takes` 400 `pairs or stop and takes`. */
            pairs?: (components["schemas"]["PairPoints"][] | null);
            /** The entry price, on the instrument's tick; `null` is 400 `price is a price`. An `edit` of it carries every pair by the entry's delta. */
            price: (string | number | null);
            /** Shares, contracts, or a spread's combos (default 1); above zero. */
            qty: (string | number | null);
            /** A working order's `intent_id` that `place` cancels first (the node's `replaces`). */
            replaces: (string | null);
            /** Sizes floor(budget ÷ the mean per-share distance to the stops). */
            risk_budget: (string | number | null);
            /** The budget as a percent of the row's equity, to the cent toward zero; `null` is none. */
            risk_pct: (string | number | null);
            /** The sugar's stop-only runner beside the takes; absent or `null` `true`. */
            runner: (boolean | null);
            /** `null` returns it to the default: the clock's for a limit, regular otherwise. */
            session?: (components["schemas"]["DraftSession"] | null);
            /** On `stage` the draft's side, which `legs` makes a spread's; on `edit` a flip, the pairs mirrored about the price unless `pairs` restates them. */
            side?: (components["schemas"]["SideWord"] | null);
            /** A spread's contracts per leg, one whole count ≥ 1 each: the legs' ratios their quotient by the greatest common divisor and `qty` that divisor; `null` is none. */
            sizes: (number[] | null);
            /** The last trade the sender read: a market entry's anchor. */
            spot: (string | number);
            /** Sugar in prices: one pair per take at this stop plus a stop-only runner unless `runner: false`, alone one stop-only pair, `null` none. */
            stop?: (components["schemas"]["StopPoint"] | null);
            /** An item (`equity:RKLB`; bare text 400 naming `equity:<it>`), which the draft node's `symbol` echoes. */
            symbol: string;
            /** The sugar's takes, prices; without `stop` 400 `takes need a stop`. */
            takes: ((string | number)[] | null);
            /** `DAY`, `GTC`, `IOC` or `FOK`. */
            tif?: (components["schemas"]["TifChip"] | null);
            /** A `trailing_stop`'s trail. */
            trail?: (components["schemas"]["DraftTrail"] | null);
        };
        /** A trailing stop's trail: exactly one of the two, above zero. */
        DraftTrail: {
            /** In price. */
            amount: (string | number | null);
            /** In percent of the price. */
            percent: (string | number | null);
        };
        /**
         * The scopes a read of `product` on an item of `class` (`None`: any) off
         * each of `providers` spends, as the route names them:
         * `{provider, login, limit}`.
         * A rate scope a bars series spends, as `GET /read/link/rate_limits` names it.
         */
        Draw: {
            /** The scope's name. */
            limit: string;
            /** The login whose scope it spends, as the scope's row names it. */
            login: string;
            /** The provider that answered the series. */
            provider: string;
        };
        /** One run of `curve` under its peak. */
        Drawdown: {
            /** The peak less the lowest point of the run, a positive amount. */
            depth: string;
            /** `None` when the peak is the curve's start, 0. */
            peak_at: (number | null);
            /** `None` while still under. */
            recovered_at: (number | null);
            /** UTC seconds of the lowest point of the run. */
            trough_at: number;
        };
        /** One annotation on the Desk, on any symbol. */
        DrawingRead: {
            annotation: components["schemas"]["DrawnAnnotation"];
            /** The ids of the layouts whose panes show `symbol`: the one to open to see it. */
            layouts: number[];
            /** The symbol it is drawn on. */
            symbol: string;
        };
        /** A drawing tool, each over its `points` (all `time_price`, in drawing order). Lines: `info_line` (2), `trend_angle` (2), `horizontal_ray` (1, rightward), `cross_line` (1). Channels: `parallel_channel` (3: line 0→1 and its parallel through 2), `regression_trend` (2: the closes' regression between the two times, ±2 standard deviations), `flat_top_bottom` (3: line 0→1 and a level at 2's price), `disjoint_channel` (3). Pitchforks (3: handle 0, prongs 1 and 2; levels): `pitchfork`, `schiff_pitchfork`, `modified_schiff_pitchfork`, `inside_pitchfork`. Fibonacci (levels): `trend_based_fib_extension` (3), `fib_channel` (3), `fib_time_zone` (2: verticals at each ratio of the 0→1 bars, ratios to 100), `fib_speed_resistance_fan` (2), `trend_based_fib_time` (3), `fib_circles` (2: centre 0, radius to 1), `fib_spiral` (2, no levels), `fib_speed_resistance_arcs` (2), `fib_wedge` (3), `pitchfan` (3). Gann: `gann_box` (2, levels), `gann_square_fixed` (2), `gann_square` (2), `gann_fan` (2). Patterns, each point a pivot: `xabcd_pattern` (5), `cypher_pattern` (5), `head_and_shoulders` (7), `abcd_pattern` (4), `triangle_pattern` (4), `three_drives_pattern` (7), `elliott_impulse_wave` (6), `elliott_correction_wave` (4), `elliott_triangle_wave` (6), `elliott_double_combo_wave` (4), `elliott_triple_combo_wave` (6). Cycles (2: one period from 0 to 1): `cyclic_lines`, `time_cycles`, `sine_line`. Forecasting: `position_forecast` (2), `bars_pattern` (2: the bars between the times, copied from point 1 on), `ghost_feed` (2 or more), `sector` (3: centre 0, arc from 1 to 2). Volume, computed from the bars: `anchored_vwap` (1), `fixed_range_volume_profile` (2), `anchored_volume_profile` (1). Measures: `price_range`, `date_range`, `date_and_price_range` (2). Shapes: `brush` and `highlighter` (2 or more, the stroke), `arrow_marker` and `arrow` (2: tail, head), `arrow_mark_up` and `arrow_mark_down` (1), `rotated_rectangle` (3), `path` (2 or more, open), `circle` (2: centre, rim), `ellipse` (3: the axis 0→1, 2 on the other), `polyline` (3 or more, closed), `triangle` (3), `arc` (3), `curve` (3: end, control, end), `double_curve` (4: end, control, control, end). Annotation, the text the top-level `label`: `note` (1, label required), `price_note` (2), `pin` (1), `table` (1, label required: rows by newline, cells by tab), `callout` (2: target, box; label required), `comment` (1, label required), `price_label` (1), `signpost` (1, label required), `flag_mark` (1). Icons, the symbol the `label`: `emoji` (1: one emoji), `sticker` (1) and `icon` (1), each a name from Taji's sticker or icon set. */
        DrawingTool: ("info_line" | "trend_angle" | "horizontal_ray" | "cross_line" | "parallel_channel" | "regression_trend" | "flat_top_bottom" | "disjoint_channel" | "pitchfork" | "schiff_pitchfork" | "modified_schiff_pitchfork" | "inside_pitchfork" | "trend_based_fib_extension" | "fib_channel" | "fib_time_zone" | "fib_speed_resistance_fan" | "trend_based_fib_time" | "fib_circles" | "fib_spiral" | "fib_speed_resistance_arcs" | "fib_wedge" | "pitchfan" | "gann_box" | "gann_square_fixed" | "gann_square" | "gann_fan" | "xabcd_pattern" | "cypher_pattern" | "head_and_shoulders" | "abcd_pattern" | "triangle_pattern" | "three_drives_pattern" | "elliott_impulse_wave" | "elliott_correction_wave" | "elliott_triangle_wave" | "elliott_double_combo_wave" | "elliott_triple_combo_wave" | "cyclic_lines" | "time_cycles" | "sine_line" | "position_forecast" | "bars_pattern" | "ghost_feed" | "sector" | "anchored_vwap" | "fixed_range_volume_profile" | "anchored_volume_profile" | "price_range" | "date_range" | "date_and_price_range" | "brush" | "highlighter" | "arrow_marker" | "arrow" | "arrow_mark_up" | "arrow_mark_down" | "rotated_rectangle" | "path" | "circle" | "ellipse" | "polyline" | "triangle" | "arc" | "curve" | "double_curve" | "note" | "price_note" | "pin" | "table" | "callout" | "comment" | "price_label" | "signpost" | "flag_mark" | "emoji" | "sticker" | "icon");
        /** A drawing tool: which, its points in order, and a levelled tool's ratios. */
        DrawingV1: {
            /** A levelled tool's ratios (the fib tools but the spiral, the pitchforks, the pitchfan, the Gann box), at least one, each in [-5, 5] (`fib_time_zone` [-100, 100]); the default for the extension and the fib channel is [0, 0.236, 0.382, 0.5, 0.618, 0.786, 1, 1.618, 2.618, 3.618, 4.236]. Absent, or empty, for every other tool. */
            levels?: number[];
            /** The tool's points in drawing order, each a time/price anchor (`{"kind":"time_price","time":<utc_seconds>,"price":<price>}`); as many as the tool takes. */
            points: components["schemas"]["Anchor"][];
            tool: components["schemas"]["DrawingTool"];
        };
        /** The drawings, tables, cards and bars panel a run holds at its end, by kind. */
        Drawn: {
            /** Count of categories in the bars panel, 0 with no panel. */
            bar_categories: number;
            /** Count of box drawings. */
            boxes: number;
            /** Count of cards. */
            cards: number;
            /** Count of label drawings. */
            labels: number;
            /** Count of line drawings. */
            lines: number;
            /** Count of polyline drawings. */
            polylines: number;
            /** Count of tables. */
            tables: number;
        };
        /**
         * One drawn annotation — a manipulable, serializable
         * [`ChartObject`](crate::object::ChartObject) wrapping one of its
         * primitives.
         *
         * `PartialEq` (NOT `Eq`) — the primitives hold `f64` anchors, matching the
         * `PartialEq`-only discipline of every other f64-bearing type in the crate
         * ([`ChartPoint`](crate::geometry::ChartPoint), [`AnnotationStyle`]).
         *
         * **No `created_at` / `modified_at`**:
         * [`translate`](crate::object::ChartObject::translate) is clockless (no HLC
         * in scope), so a `modified_at` stamped here would be stale after every edit.
         */
        DrawnAnnotation: {
            /** The named group of drawings it sits in. */
            group?: (string | null);
            /** Globally-unique identity (UUID v7). */
            id: string;
            /** Optional caption rendered near the annotation (display layer). */
            label?: (string | null);
            /** Manipulation guard. */
            locked: boolean;
            /** Which primitive shape this annotation draws. */
            primitive: ({
                kind: "horizontal";
                /**
                 * Horizontal price line — spans the full visible time range at a fixed price.
                 * `anchor` is an [`Anchor::PriceOnly`].
                 */
                payload: {
                    /** The price level the line sits at, as a price-only anchor (`{"kind":"price_only","price":123.45}`). The price is in the symbol's quote currency. The line spans the full visible time range. */
                    anchor: ({
                        kind: "time_price";
                        /** The price as a decimal string, `null` where it is not finite. */
                        price: (string | null);
                        /** Time component, in UTC seconds since the Unix epoch. Bounded to roughly the years 1900..2200 — a finite window that blocks `f64` overflow, not a data-availability claim. */
                        time: number;
                    } | {
                        kind: "time_only";
                        /** Time, in UTC seconds since the Unix epoch (years ~1900..2200). */
                        time: number;
                    } | {
                        kind: "price_only";
                        /** The price as a decimal string, `null` where it is not finite. */
                        price: (string | null);
                    } | {
                        /** Interval end, in UTC seconds (years ~1900..2200). Must be later than `start`. */
                        end: number;
                        kind: "time_range";
                        /** Interval start, in UTC seconds (years ~1900..2200). Must be earlier than `end` (checked by the ingest gate). */
                        start: number;
                    });
                };
            } | {
                kind: "trendline";
                /**
                 * Trendline — a segment between two anchors, optionally extended past either
                 * endpoint to the viewport edge. `a` / `b` are [`Anchor::TimePrice`].
                 */
                payload: {
                    /** The first endpoint, as a time/price anchor (`{"kind":"time_price","time":<utc_seconds>,"price":<price>}`). `time` is UTC seconds; `price` is in the symbol's quote currency. */
                    a: ({
                        kind: "time_price";
                        /** The price as a decimal string, `null` where it is not finite. */
                        price: (string | null);
                        /** Time component, in UTC seconds since the Unix epoch. Bounded to roughly the years 1900..2200 — a finite window that blocks `f64` overflow, not a data-availability claim. */
                        time: number;
                    } | {
                        kind: "time_only";
                        /** Time, in UTC seconds since the Unix epoch (years ~1900..2200). */
                        time: number;
                    } | {
                        kind: "price_only";
                        /** The price as a decimal string, `null` where it is not finite. */
                        price: (string | null);
                    } | {
                        /** Interval end, in UTC seconds (years ~1900..2200). Must be later than `start`. */
                        end: number;
                        kind: "time_range";
                        /** Interval start, in UTC seconds (years ~1900..2200). Must be earlier than `end` (checked by the ingest gate). */
                        start: number;
                    });
                    /** The second endpoint, as a time/price anchor (same shape as `a`). */
                    b: ({
                        kind: "time_price";
                        /** The price as a decimal string, `null` where it is not finite. */
                        price: (string | null);
                        /** Time component, in UTC seconds since the Unix epoch. Bounded to roughly the years 1900..2200 — a finite window that blocks `f64` overflow, not a data-availability claim. */
                        time: number;
                    } | {
                        kind: "time_only";
                        /** Time, in UTC seconds since the Unix epoch (years ~1900..2200). */
                        time: number;
                    } | {
                        kind: "price_only";
                        /** The price as a decimal string, `null` where it is not finite. */
                        price: (string | null);
                    } | {
                        /** Interval end, in UTC seconds (years ~1900..2200). Must be later than `start`. */
                        end: number;
                        kind: "time_range";
                        /** Interval start, in UTC seconds (years ~1900..2200). Must be earlier than `end` (checked by the ingest gate). */
                        start: number;
                    });
                    /** When true, project the line past the earlier-time endpoint to the left chart edge. Default false (segment stops at the anchor). */
                    extend_left: boolean;
                    /** When true, project the line past the later-time endpoint to the right chart edge. Default false. */
                    extend_right: boolean;
                };
            } | {
                kind: "rectangle";
                /**
                 * Rectangle — an axis-aligned box spanning two opposite corners. `a` / `b` are
                 * [`Anchor::TimePrice`]; the box is the min/max bounds of the two.
                 */
                payload: {
                    /** One corner, as a time/price anchor (`{"kind":"time_price","time":<utc_seconds>,"price":<price>}`). The rectangle is the axis-aligned bounding box of the two corners, so corner order does not matter. */
                    a: ({
                        kind: "time_price";
                        /** The price as a decimal string, `null` where it is not finite. */
                        price: (string | null);
                        /** Time component, in UTC seconds since the Unix epoch. Bounded to roughly the years 1900..2200 — a finite window that blocks `f64` overflow, not a data-availability claim. */
                        time: number;
                    } | {
                        kind: "time_only";
                        /** Time, in UTC seconds since the Unix epoch (years ~1900..2200). */
                        time: number;
                    } | {
                        kind: "price_only";
                        /** The price as a decimal string, `null` where it is not finite. */
                        price: (string | null);
                    } | {
                        /** Interval end, in UTC seconds (years ~1900..2200). Must be later than `start`. */
                        end: number;
                        kind: "time_range";
                        /** Interval start, in UTC seconds (years ~1900..2200). Must be earlier than `end` (checked by the ingest gate). */
                        start: number;
                    });
                    /** The opposite corner, as a time/price anchor (same shape as `a`). */
                    b: ({
                        kind: "time_price";
                        /** The price as a decimal string, `null` where it is not finite. */
                        price: (string | null);
                        /** Time component, in UTC seconds since the Unix epoch. Bounded to roughly the years 1900..2200 — a finite window that blocks `f64` overflow, not a data-availability claim. */
                        time: number;
                    } | {
                        kind: "time_only";
                        /** Time, in UTC seconds since the Unix epoch (years ~1900..2200). */
                        time: number;
                    } | {
                        kind: "price_only";
                        /** The price as a decimal string, `null` where it is not finite. */
                        price: (string | null);
                    } | {
                        /** Interval end, in UTC seconds (years ~1900..2200). Must be later than `start`. */
                        end: number;
                        kind: "time_range";
                        /** Interval start, in UTC seconds (years ~1900..2200). Must be earlier than `end` (checked by the ingest gate). */
                        start: number;
                    });
                };
            } | {
                kind: "vertical";
                /**
                 * Vertical time line — spans the full visible price range at a fixed time.
                 * `anchor` is an [`Anchor::TimeOnly`].
                 */
                payload: {
                    /** The moment the line sits at, as a time-only anchor (`{"kind":"time_only","time":<utc_seconds>}`). The line spans the full visible price range. */
                    anchor: ({
                        kind: "time_price";
                        /** The price as a decimal string, `null` where it is not finite. */
                        price: (string | null);
                        /** Time component, in UTC seconds since the Unix epoch. Bounded to roughly the years 1900..2200 — a finite window that blocks `f64` overflow, not a data-availability claim. */
                        time: number;
                    } | {
                        kind: "time_only";
                        /** Time, in UTC seconds since the Unix epoch (years ~1900..2200). */
                        time: number;
                    } | {
                        kind: "price_only";
                        /** The price as a decimal string, `null` where it is not finite. */
                        price: (string | null);
                    } | {
                        /** Interval end, in UTC seconds (years ~1900..2200). Must be later than `start`. */
                        end: number;
                        kind: "time_range";
                        /** Interval start, in UTC seconds (years ~1900..2200). Must be earlier than `end` (checked by the ingest gate). */
                        start: number;
                    });
                };
            } | {
                kind: "fib_retracement";
                /**
                 * Fibonacci retracement — levels at ratios of the `a`→`b` price move. `a` / `b`
                 * are [`Anchor::TimePrice`].
                 */
                payload: {
                    /** The swing's start, ratio 0, as a time/price anchor (`{"kind":"time_price","time":<utc_seconds>,"price":<price>}`). */
                    a: ({
                        kind: "time_price";
                        /** The price as a decimal string, `null` where it is not finite. */
                        price: (string | null);
                        /** Time component, in UTC seconds since the Unix epoch. Bounded to roughly the years 1900..2200 — a finite window that blocks `f64` overflow, not a data-availability claim. */
                        time: number;
                    } | {
                        kind: "time_only";
                        /** Time, in UTC seconds since the Unix epoch (years ~1900..2200). */
                        time: number;
                    } | {
                        kind: "price_only";
                        /** The price as a decimal string, `null` where it is not finite. */
                        price: (string | null);
                    } | {
                        /** Interval end, in UTC seconds (years ~1900..2200). Must be later than `start`. */
                        end: number;
                        kind: "time_range";
                        /** Interval start, in UTC seconds (years ~1900..2200). Must be earlier than `end` (checked by the ingest gate). */
                        start: number;
                    });
                    /** The swing's end, ratio 1, as a time/price anchor; its price must differ from `a`'s. */
                    b: ({
                        kind: "time_price";
                        /** The price as a decimal string, `null` where it is not finite. */
                        price: (string | null);
                        /** Time component, in UTC seconds since the Unix epoch. Bounded to roughly the years 1900..2200 — a finite window that blocks `f64` overflow, not a data-availability claim. */
                        time: number;
                    } | {
                        kind: "time_only";
                        /** Time, in UTC seconds since the Unix epoch (years ~1900..2200). */
                        time: number;
                    } | {
                        kind: "price_only";
                        /** The price as a decimal string, `null` where it is not finite. */
                        price: (string | null);
                    } | {
                        /** Interval end, in UTC seconds (years ~1900..2200). Must be later than `start`. */
                        end: number;
                        kind: "time_range";
                        /** Interval start, in UTC seconds (years ~1900..2200). Must be earlier than `end` (checked by the ingest gate). */
                        start: number;
                    });
                    /** When true, the levels run from the swing to the right chart edge; false stops them at the swing's later end. */
                    extend_right: boolean;
                    /** The ratios to draw a level at, each in [-5, 5], at least one. The usual set is [0, 0.236, 0.382, 0.5, 0.618, 0.786, 1]. */
                    levels: number[];
                };
            } | {
                kind: "text";
                /** Text note — one point; the content is [`Annotation::label`]. */
                payload: {
                    /** Where the note sits, as a time/price anchor (`{"kind":"time_price","time":<utc_seconds>,"price":<price>}`). */
                    anchor: ({
                        kind: "time_price";
                        /** The price as a decimal string, `null` where it is not finite. */
                        price: (string | null);
                        /** Time component, in UTC seconds since the Unix epoch. Bounded to roughly the years 1900..2200 — a finite window that blocks `f64` overflow, not a data-availability claim. */
                        time: number;
                    } | {
                        kind: "time_only";
                        /** Time, in UTC seconds since the Unix epoch (years ~1900..2200). */
                        time: number;
                    } | {
                        kind: "price_only";
                        /** The price as a decimal string, `null` where it is not finite. */
                        price: (string | null);
                    } | {
                        /** Interval end, in UTC seconds (years ~1900..2200). Must be later than `start`. */
                        end: number;
                        kind: "time_range";
                        /** Interval start, in UTC seconds (years ~1900..2200). Must be earlier than `end` (checked by the ingest gate). */
                        start: number;
                    });
                };
            } | {
                kind: "position";
                /**
                 * Long or short position — `entry` is [`Anchor::TimePrice`], `end` is
                 * [`Anchor::TimeOnly`] (the box's right edge).
                 */
                payload: {
                    /** The box's right edge, as a time-only anchor (`{"kind":"time_only","time":<utc_seconds>}`), later than `entry`'s time. */
                    end: ({
                        kind: "time_price";
                        /** The price as a decimal string, `null` where it is not finite. */
                        price: (string | null);
                        /** Time component, in UTC seconds since the Unix epoch. Bounded to roughly the years 1900..2200 — a finite window that blocks `f64` overflow, not a data-availability claim. */
                        time: number;
                    } | {
                        kind: "time_only";
                        /** Time, in UTC seconds since the Unix epoch (years ~1900..2200). */
                        time: number;
                    } | {
                        kind: "price_only";
                        /** The price as a decimal string, `null` where it is not finite. */
                        price: (string | null);
                    } | {
                        /** Interval end, in UTC seconds (years ~1900..2200). Must be later than `start`. */
                        end: number;
                        kind: "time_range";
                        /** Interval start, in UTC seconds (years ~1900..2200). Must be earlier than `end` (checked by the ingest gate). */
                        start: number;
                    });
                    /** The box's left edge and the entry price, as a time/price anchor (`{"kind":"time_price","time":<utc_seconds>,"price":<price>}`). */
                    entry: ({
                        kind: "time_price";
                        /** The price as a decimal string, `null` where it is not finite. */
                        price: (string | null);
                        /** Time component, in UTC seconds since the Unix epoch. Bounded to roughly the years 1900..2200 — a finite window that blocks `f64` overflow, not a data-availability claim. */
                        time: number;
                    } | {
                        kind: "time_only";
                        /** Time, in UTC seconds since the Unix epoch (years ~1900..2200). */
                        time: number;
                    } | {
                        kind: "price_only";
                        /** The price as a decimal string, `null` where it is not finite. */
                        price: (string | null);
                    } | {
                        /** Interval end, in UTC seconds (years ~1900..2200). Must be later than `start`. */
                        end: number;
                        kind: "time_range";
                        /** Interval start, in UTC seconds (years ~1900..2200). Must be earlier than `end` (checked by the ingest gate). */
                        start: number;
                    });
                    /** `long` or `short`; fixed once drawn. */
                    side: ("long" | "short");
                    /** The stop price, in the symbol's quote currency: below the entry for a long, above it for a short. */
                    stop: number;
                    /** The target price, in the symbol's quote currency: above the entry for a long, below it for a short. */
                    target: number;
                };
            } | {
                kind: "drawing";
                /** A drawing tool: which, its points in order, and a levelled tool's ratios. */
                payload: {
                    /** A levelled tool's ratios (the fib tools but the spiral, the pitchforks, the pitchfan, the Gann box), at least one, each in [-5, 5] (`fib_time_zone` [-100, 100]); the default for the extension and the fib channel is [0, 0.236, 0.382, 0.5, 0.618, 0.786, 1, 1.618, 2.618, 3.618, 4.236]. Absent, or empty, for every other tool. */
                    levels?: number[];
                    /** The tool's points in drawing order, each a time/price anchor (`{"kind":"time_price","time":<utc_seconds>,"price":<price>}`); as many as the tool takes. */
                    points: ({
                        kind: "time_price";
                        /** The price as a decimal string, `null` where it is not finite. */
                        price: (string | null);
                        /** Time component, in UTC seconds since the Unix epoch. Bounded to roughly the years 1900..2200 — a finite window that blocks `f64` overflow, not a data-availability claim. */
                        time: number;
                    } | {
                        kind: "time_only";
                        /** Time, in UTC seconds since the Unix epoch (years ~1900..2200). */
                        time: number;
                    } | {
                        kind: "price_only";
                        /** The price as a decimal string, `null` where it is not finite. */
                        price: (string | null);
                    } | {
                        /** Interval end, in UTC seconds (years ~1900..2200). Must be later than `start`. */
                        end: number;
                        kind: "time_range";
                        /** Interval start, in UTC seconds (years ~1900..2200). Must be earlier than `end` (checked by the ingest gate). */
                        start: number;
                    })[];
                    /** A drawing tool, each over its `points` (all `time_price`, in drawing order). Lines: `info_line` (2), `trend_angle` (2), `horizontal_ray` (1, rightward), `cross_line` (1). Channels: `parallel_channel` (3: line 0→1 and its parallel through 2), `regression_trend` (2: the closes' regression between the two times, ±2 standard deviations), `flat_top_bottom` (3: line 0→1 and a level at 2's price), `disjoint_channel` (3). Pitchforks (3: handle 0, prongs 1 and 2; levels): `pitchfork`, `schiff_pitchfork`, `modified_schiff_pitchfork`, `inside_pitchfork`. Fibonacci (levels): `trend_based_fib_extension` (3), `fib_channel` (3), `fib_time_zone` (2: verticals at each ratio of the 0→1 bars, ratios to 100), `fib_speed_resistance_fan` (2), `trend_based_fib_time` (3), `fib_circles` (2: centre 0, radius to 1), `fib_spiral` (2, no levels), `fib_speed_resistance_arcs` (2), `fib_wedge` (3), `pitchfan` (3). Gann: `gann_box` (2, levels), `gann_square_fixed` (2), `gann_square` (2), `gann_fan` (2). Patterns, each point a pivot: `xabcd_pattern` (5), `cypher_pattern` (5), `head_and_shoulders` (7), `abcd_pattern` (4), `triangle_pattern` (4), `three_drives_pattern` (7), `elliott_impulse_wave` (6), `elliott_correction_wave` (4), `elliott_triangle_wave` (6), `elliott_double_combo_wave` (4), `elliott_triple_combo_wave` (6). Cycles (2: one period from 0 to 1): `cyclic_lines`, `time_cycles`, `sine_line`. Forecasting: `position_forecast` (2), `bars_pattern` (2: the bars between the times, copied from point 1 on), `ghost_feed` (2 or more), `sector` (3: centre 0, arc from 1 to 2). Volume, computed from the bars: `anchored_vwap` (1), `fixed_range_volume_profile` (2), `anchored_volume_profile` (1). Measures: `price_range`, `date_range`, `date_and_price_range` (2). Shapes: `brush` and `highlighter` (2 or more, the stroke), `arrow_marker` and `arrow` (2: tail, head), `arrow_mark_up` and `arrow_mark_down` (1), `rotated_rectangle` (3), `path` (2 or more, open), `circle` (2: centre, rim), `ellipse` (3: the axis 0→1, 2 on the other), `polyline` (3 or more, closed), `triangle` (3), `arc` (3), `curve` (3: end, control, end), `double_curve` (4: end, control, control, end). Annotation, the text the top-level `label`: `note` (1, label required), `price_note` (2), `pin` (1), `table` (1, label required: rows by newline, cells by tab), `callout` (2: target, box; label required), `comment` (1, label required), `price_label` (1), `signpost` (1, label required), `flag_mark` (1). Icons, the symbol the `label`: `emoji` (1: one emoji), `sticker` (1) and `icon` (1), each a name from Taji's sticker or icon set. */
                    tool: ("info_line" | "trend_angle" | "horizontal_ray" | "cross_line" | "parallel_channel" | "regression_trend" | "flat_top_bottom" | "disjoint_channel" | "pitchfork" | "schiff_pitchfork" | "modified_schiff_pitchfork" | "inside_pitchfork" | "trend_based_fib_extension" | "fib_channel" | "fib_time_zone" | "fib_speed_resistance_fan" | "trend_based_fib_time" | "fib_circles" | "fib_spiral" | "fib_speed_resistance_arcs" | "fib_wedge" | "pitchfan" | "gann_box" | "gann_square_fixed" | "gann_square" | "gann_fan" | "xabcd_pattern" | "cypher_pattern" | "head_and_shoulders" | "abcd_pattern" | "triangle_pattern" | "three_drives_pattern" | "elliott_impulse_wave" | "elliott_correction_wave" | "elliott_triangle_wave" | "elliott_double_combo_wave" | "elliott_triple_combo_wave" | "cyclic_lines" | "time_cycles" | "sine_line" | "position_forecast" | "bars_pattern" | "ghost_feed" | "sector" | "anchored_vwap" | "fixed_range_volume_profile" | "anchored_volume_profile" | "price_range" | "date_range" | "date_and_price_range" | "brush" | "highlighter" | "arrow_marker" | "arrow" | "arrow_mark_up" | "arrow_mark_down" | "rotated_rectangle" | "path" | "circle" | "ellipse" | "polyline" | "triangle" | "arc" | "curve" | "double_curve" | "note" | "price_note" | "pin" | "table" | "callout" | "comment" | "price_label" | "signpost" | "flag_mark" | "emoji" | "sticker" | "icon");
                };
            });
            /** Visibility / sharing scope. */
            scope: ({
                kind: "pane";
                /**
                 * The pane's numeric id. The explicit `max` keeps the schema's admitted
                 * range identical to the Rust `u32` serde admits — without it the schema
                 * (`minimum: 0`, no max) would accept `> u32::MAX`, which then fails the
                 * typed decode with an unlocatable error instead of a clean schema-layer
                 * `/scope/pane_id` rejection.
                 */
                pane_id: number;
            } | {
                kind: "desk";
            } | {
                kind: "global";
            });
            /** Provenance (owner / desk / model / turn). */
            source: {
                /** The desk it was drawn on. */
                desk_id: string;
                /** The model that drew it; absent unless `owner` is `agent`. */
                model?: (string | null);
                /**
                 * Who created this chart object.
                 *
                 * `Builtin` is for shipped-with-Taji indicators (EMA / Bollinger / RSI starters). Distinct from `Agent` (auto-applied via the agent write path,
                 * engine-stamped at ingest) and `User` (direct user gesture). Lets the Inspector show a "Built-in"
                 * badge without inspecting source paths, and lets future audit/analytics
                 * partition by provenance.
                 *
                 * `#[non_exhaustive]` per engine-wide convention for cross-boundary enums
                 * (matches `taji-types::Liveness` / `Session` / `OrderSide` / etc.): adding a
                 * variant is a non-breaking change for
                 * downstream `match` sites that already carry a `_ => {}` wildcard arm.
                 */
                owner: ("user" | "agent" | "builtin");
                /** The agent's turn that drew it; absent unless `owner` is `agent`. */
                turn_id?: (string | null);
            };
            /** Stroke color / width / dash / opacity. */
            style: {
                /**
                 * Packed color, **0xAARRGGBB, sRGB**: `a = bits 24-31`, `r = 16-23`,
                 * `g = 8-15`, `b = 0-7`, the byte order indicator output styles use too.
                 *
                 * The `AA` byte is the **base** per-color alpha; the final rendered alpha
                 * multiplies it by [`opacity`](Self::opacity) (see that field for the rule).
                 */
                color: number;
                /** Solid / dashed / dotted dash pattern. */
                line_style: ("solid" | "dashed" | "dotted");
                /**
                 * Whole-object alpha **master multiplier** in `[0.0, 1.0]` — the single
                 * precedence rule that disambiguates it from [`color`](Self::color)'s `AA`
                 * alpha byte (a "layer opacity" model): `color` defines the base
                 * color *and* its per-color alpha; `opacity` then fades the **entire**
                 * annotation uniformly. The two are NOT redundant — `color`'s alpha is
                 * absolute, `opacity` is a multiplier on top of it.
                 *
                 * Effective rendered alpha (computed by the renderer, NOT here):
                 * stroke `= (color >> 24) as f32 / 255.0 * opacity`; a rectangle's derived
                 * fill alpha is likewise scaled by `opacity`. `opacity == 1.0` uses
                 * `color`'s alpha verbatim. Primary use: de-emphasized or agent-proposed
                 * drawings rendered at reduced opacity without rewriting per-color alpha.
                 */
                opacity: number;
                /** A note's or callout's settings rows; `None` draws the tool's defaults. */
                text?: ({
                    /** The label's background color, or null for none. */
                    background: (string | null);
                    /** Bold words; false when absent. */
                    bold: boolean;
                    /** The label's border color, or null for none. */
                    border: (string | null);
                    /** The border's thickness, 1 to 4. */
                    border_width: number;
                    /** The words' color. */
                    color: string;
                    /** Italic words; false when absent. */
                    italic: boolean;
                    /** Font size in px: 8, 10, 11, 12, 14, 16, 18, 20, 22, 24, 28, 32 or 40. */
                    size: number;
                    /** The drawing's own name, or null for the tool's. */
                    title: (string | null);
                    /** The intervals it shows on, or null for all. */
                    visibility: ({
                        /** Days, 1 to 366. */
                        days?: (number[] | null);
                        /** Hours, 1 to 24. */
                        hours?: (number[] | null);
                        /** Minutes, 1 to 59. */
                        minutes?: (number[] | null);
                        /** Months, 1 to 12. */
                        months?: (number[] | null);
                        /** Whether it shows on range intervals; Taji has none. */
                        ranges: boolean;
                        /** Seconds, 1 to 59. */
                        seconds?: (number[] | null);
                        /** Whether it shows on tick intervals; Taji has none. */
                        ticks: boolean;
                        /** Weeks, 1 to 52. */
                        weeks?: (number[] | null);
                    } | null);
                    /** Wrap the words (a callout's Text wrap). */
                    wrap: boolean;
                } | null);
                /** Stroke width in physical pixels. */
                width: number;
            };
            /** Legend eye-toggle / render gate. */
            visible: boolean;
            /** Render z-order within the chart-objects layer. */
            z_index: number;
        };
        /** A dataset dumped. */
        Dumped: {
            /** The dataset, as sent. */
            dataset: string;
            /** Always `true`. */
            dumped: boolean;
        };
        /** The dataset whose stored rows go. */
        Dumping: {
            /** The dataset to dump. */
            dataset: components["schemas"]["DatasetKey"];
        };
        /** The calendar source's economic rows, valued by the values source. */
        EconomicCoverage: {
            /** The day it was read. */
            as_of: string;
            /** Whether that source is linked on this device. */
            linked: boolean;
            offered_data: components["schemas"]["EconomicOffered"];
            /** The source an unpinned `get/economic` takes values from. */
            provider: string;
            reads: components["schemas"]["EconomicReads"];
            /** The headline releases `get/economic` answers. */
            releases: string[];
            /** The vendor spec that says what it offers. */
            source: string;
        };
        /** What the values source's spec offers: history alone. */
        EconomicOffered: {
            /** The products asked for a span: `economic` alone. */
            history: string[];
            /** Products streamed; always empty. */
            live: string[];
            /** Why the vendor's other data is not offered. */
            note: string;
            /** Products answered live on request; always empty. */
            realtime: string[];
        };
        /** The class-less products Taji reads of the values source. */
        EconomicReads: {
            /** The class-less products Taji asks of it for a span. */
            history: string[];
            /** The class-less products Taji streams from it. */
            live: string[];
            /** The class-less products it answers live on request. */
            realtime: string[];
        };
        /**
         * What a route does, and so which of the agent's tools calls it: `order` a
         * trading verb a venue hears, `stage` one no venue hears, `asks` a row built
         * by [`asks`], [`gated`] or [`hand`] (the `commit` tool's description in
         * `agent/src/mcp/catalog.ts` says which), `write` any other `POST`, `read` a
         * `GET`.
         */
        Effect: ("read" | "write" | "asks" | "order" | "stage");
        /** ET wall-clock window for ENTERING a new protective order, minutes since midnight. */
        EntryWindowEt: {
            /** Minutes since midnight ET at which entering a new protective ends. */
            close_min: number;
            /** Minutes since midnight ET from which a new protective may be entered. */
            open_min: number;
        };
        /** The changes since the last frame, each distinct path once, at its newest place. */
        Envelope: {
            /** Each path changed since the last frame, once. */
            paths: components["schemas"]["PathChange"][];
            /** The newest change this frame covers. */
            seq: number;
            /** `changed`. */
            type: "changed";
        };
        /**
         * The equity sessions a venue's day is read in -- a CLOSED set.
         * It says when a SEATED protective can execute, never when one can be seated:
         * a stop rests at the venue around the clock
         * and is merely dormant outside its session set. An option order's
         * session too. A bars read's view: a future's `regular` is its calendar's
         * RTH and `extended` its Globex session; an option's `extended` runs 07:30
         * to 16:15 ET; any other non-equity has one session, `regular`.
         */
        EquitySession: (("regular" | "extended") | "24h" | "pre" | "post");
        /**
         * One thing that happened: an order's outcome, an approval parked, a venue's relink due, an
         * agent's desk write, a phone signed in, or a plugin's row. A member a kind does not carry is `null`.
         */
        Event: {
            /** The account it concerns, off `link.accounts` (a `plugin` row's as the plugin names it). */
            account: (components["schemas"]["EventAccount"] | null);
            /** The chat whose bridge sent the act, on an `acted` event with a known `x-taji-chat` tag. */
            agent: (components["schemas"]["ChatRef"] | null);
            /** The approval's id on a `parked` event. */
            approval: (string | null);
            /** The Unix second it happened, the outcome's own when it carries one. */
            at_utc: number;
            /**
             * The ACP `toolCallId` of the tool call that made the act, on an `acted` event with `agent`:
             * the one open call of that chat whose input is the act's route and body, else `null`.
             */
            call: (string | null);
            /** The outside MCP client whose bridge sent the act, on an `acted` event with no `x-taji-chat`. */
            client: (components["schemas"]["ClientRef"] | null);
            /** The desk an `acted` event wrote: the target's `desk/<id>`, else `desks/new`'s answered `desk`. */
            desk: (string | null);
            instrument: (components["schemas"]["Instrument"] | null);
            kind: components["schemas"]["EventKind"];
            /** The node the act answered, on an `acted` event; the plugin's node, on a `plugin` event. */
            node: (string | null);
            /** The order's id. */
            order: (string | null);
            /** The order's resting price, or its fill's average; a decimal string. */
            price: (string | null);
            /** A decimal string. */
            qty: (string | null);
            /** Counts up from the boot's Unix microsecond. */
            seq: number;
            /** The Remote Control session a `signed_in` event opened, as `GET /read/remote` lists it. */
            session: (string | null);
            side: (components["schemas"]["OrderSide"] | null);
            source: (components["schemas"]["Source"] | null);
            /** A stop limit's stop; a decimal string. */
            stop: (string | null);
            /** The event in words. */
            title: (string | null);
            /** Where to undo the act, on an `acted` event whose answer's `seq` is a `desk/<id>/undo` frame's. */
            undo: (components["schemas"]["Undo"] | null);
            /** The venue on a `relink` event. */
            venue: (string | null);
            /** What a `modified` order rested at before. */
            was: (components["schemas"]["Was"] | null);
            /** The source as a person reads it: `you`, `flatten`, `reconciler`, `Taji`, `agent` or a seat's name. */
            who: (string | null);
            /** A refusal's or rejection's reason, a halt's reason, a `plugin` row's detail. */
            words: (string | null);
        };
        /** An account as an event names it. */
        EventAccount: {
            /** What the user reads the account as. */
            alias: string;
            /** `null` where a plugin's row names none. */
            brokerage: (string | null);
            /** The account's handle. */
            id: string;
            /** Whether it is a live account, not a paper one. */
            live: boolean;
            /** `null` where a plugin's row names none, and on the sim book. */
            tail: (string | null);
        };
        /** An event's kind: an order's outcome, or what a link, an approval, the agent, a phone or a plugin did. */
        EventKind: ("filled" | "exit_fired" | "partial" | "cancelled" | "rejected" | "refused" | "placed" | "modified" | "trading_halted" | "parked" | "relink" | "acted" | "signed_in" | "plugin");
        /** The run's last 500 trading, link, agent and plugin events, oldest first. */
        EventLog: {
            /** The events with `seq` past `after` when `after` is given. */
            rows: components["schemas"]["Event"][];
            /** This run's newest `seq`, counting from the boot's Unix microsecond. */
            seq: number;
        };
        /**
         * How an order executes, every class's one vocabulary; which words a class
         * takes is [`OrderWord::on`], checked by [`OrderKind::validate`].
         */
        Exec: (("Market" | "Moc" | "Moo") | {
            /** The limit price. */
            Limit: string;
        } | {
            /** The stop price. */
            Stop: string;
        } | {
            StopLimit: {
                /** The limit it rests at once triggered. */
                limit: string;
                /** The price that triggers the order. */
                stop: string;
            };
        } | {
            TrailingStop: components["schemas"]["Trail"];
        } | {
            /** The limit price. */
            Loo: string;
        } | {
            /** The limit price. */
            Loc: string;
        } | {
            TrailingStopLimit: {
                /** How far the limit rests from the stop. */
                limit_offset: string;
                trail: components["schemas"]["Trail"];
            };
        } | {
            /** The price that triggers the market order. */
            Mit: string;
        } | {
            Lit: {
                /** The limit it rests at once triggered. */
                limit: string;
                /** The price that triggers the limit order. */
                trigger: string;
            };
        } | "Mtl" | {
            /** The limit price. */
            Auction: string;
        } | {
            Vol: {
                /** The venue re-computes the limit as the underlying moves. */
                continuous: boolean;
                hedge?: (components["schemas"]["VolHedge"] | null);
                per: components["schemas"]["VolPer"];
                reference: components["schemas"]["VolReference"];
                stock_range?: (components["schemas"]["StockRange"] | null);
                /** The volatility to price at, a fraction (`0.25` is 25 %) per `per`. */
                volatility: string;
            };
        });
        /**
         * How an order executes, every class's one vocabulary; which words a class
         * takes is [`OrderWord::on`], checked by [`OrderKind::validate`].
         */
        ExecAsk: (("Market" | "Moc" | "Moo") | {
            /** The limit price. */
            Limit: (string | number);
        } | {
            /** The stop price. */
            Stop: (string | number);
        } | {
            StopLimit: {
                /** The limit it rests at once triggered. */
                limit: (string | number);
                /** The price that triggers the order. */
                stop: (string | number);
            };
        } | {
            TrailingStop: components["schemas"]["TrailAsk"];
        } | {
            /** The limit price. */
            Loo: (string | number);
        } | {
            /** The limit price. */
            Loc: (string | number);
        } | {
            TrailingStopLimit: {
                /** How far the limit rests from the stop. */
                limit_offset: (string | number);
                trail: components["schemas"]["TrailAsk"];
            };
        } | {
            /** The price that triggers the market order. */
            Mit: (string | number);
        } | {
            Lit: {
                /** The limit it rests at once triggered. */
                limit: (string | number);
                /** The price that triggers the limit order. */
                trigger: (string | number);
            };
        } | "Mtl" | {
            /** The limit price. */
            Auction: (string | number);
        } | {
            Vol: {
                /** The venue re-computes the limit as the underlying moves. */
                continuous: boolean;
                hedge?: (components["schemas"]["VolHedgeAsk"] | null);
                per: components["schemas"]["VolPer"];
                reference: components["schemas"]["VolReference"];
                stock_range?: (components["schemas"]["StockRangeAsk"] | null);
                /** The volatility to price at, a fraction (`0.25` is 25 %) per `per`. */
                volatility: (string | number);
            };
        });
        /**
         * A venue may carry both (exercise, do-not-exercise) or only the first. An
         * adapter refuses the one it lacks.
         */
        ExerciseAction: ("exercise" | "do_not_exercise");
        /** What `positions/<contract>/exercise` answers once the venue has. */
        Exercised: {
            /** `EXERCISED <qty> <contract>`, `EXERCISED <contract>` without `qty`, `DNE <contract>` for `do_not_exercise`. */
            answer: string;
        };
        /** A held option exercised, or the venue told not to auto-exercise it. */
        Exercising: {
            /** `exercise` (absent) or `do_not_exercise`. */
            action: (components["schemas"]["ExerciseAction"] | null);
            /** The live-intent rule, per order: `true` acts on a live account, 409 `not_live` on a paper or sim one; absent or `null` is `false`, 409 `live_intent` on a live one. */
            live: (boolean | null);
            /** As [`OneClick`]'s. */
            one_click: (boolean | null);
            /** `true` exercises regardless of the money (a gateway venue alone; refused elsewhere). */
            override: (boolean | null);
            /** Contracts, above zero; absent the whole held quantity. */
            qty: (string | number | null);
        };
        /** A held order and the stream its rule is judged on. */
        ExitActivation: {
            /** The handle of the row it will be placed on. */
            account: string;
            /** `null` where the rule names no stream. */
            feed: (components["schemas"]["ExitFeed"] | null);
            held_by: components["schemas"]["HeldBy"];
            /** The id the intent was journaled under. */
            intent_id: string;
            kind: components["schemas"]["OrderKind"];
            /** The rule it waits on, in words. */
            note: (string | null);
            state: components["schemas"]["ActivationState"];
            /** Why a held one is not judged. */
            suspended: (string | null);
            /** The instrument's id. */
            symbol: string;
            /** How an ended one ended; `null` while held or sending. */
            why: (string | null);
        };
        /**
         * An exit at `at` as its distance off `anchor` in every unit; `None` where
         * an input is unknown.
         */
        ExitBy: {
            /** `usd` as a percent of the account's equity; `null` where either is unknown. */
            balance_pct: (string | null);
            /** The rest to two decimals. */
            pct: (string | null);
            /** Whole ticks; `None` where the tick is unknown. */
            ticks: (string | null);
            /** Dollars lost or gained over the pair's share of the size; `null` without a point value. */
            usd: (string | null);
        };
        /** Which way price moves to reach a level. */
        ExitDirection: ("at_or_below" | "at_or_above");
        /**
         * A distance off the anchor: whole ticks of the symbol's own increment, a
         * take's the nearest, a stop's floored.
         */
        ExitDistance: {
            /** `ticks`, `pct` of the anchor, `usd` over the pair's own share of the size, or `balance_pct` of equity. */
            unit: components["schemas"]["ExitUnit"];
            /** How far, counted in `unit`. */
            value: (string | number);
        };
        /** The one hub stream per (symbol, product) a level or rule is judged on. */
        ExitFeed: {
            /** The newest judged print's UTC second. */
            last_utc: (number | null);
            /** The data product's wire word, `trades` or `quotes`. */
            product: string;
            /** The provider's wire word, `null` before one is chosen. */
            provider: (string | null);
            /** Why a lapsed stream lapsed. */
            reason: (string | null);
            state: components["schemas"]["ExitFeedState"];
        };
        /** Whether a level's or rule's stream is delivering. */
        ExitFeedState: ("opening" | "live" | "lapsed");
        /** Which exit of a pair. */
        ExitKind: ("take" | "stop");
        /** A level Taji holds and the stream it is judged on. */
        ExitLeg: {
            direction: components["schemas"]["ExitDirection"];
            /** `null` where no stream is open for it. */
            feed: (components["schemas"]["ExitFeed"] | null);
            leg: components["schemas"]["ExitKind"];
            /** The price that trips it. */
            level: string;
            /** The other symbol's stream it is judged on (a plan's stop on another symbol); `null` for its own. */
            on: (components["schemas"]["On"] | null);
            /** The quantity the order sends. */
            qty: string;
            /** The side of the order to send, never the position's: a long's exits sell. */
            side: components["schemas"]["Side"];
            /** Why Taji will not send this leg; `null` while it is judged. */
            suspended: (string | null);
            /** The id of the exit pair the level belongs to. */
            tranche: string;
        };
        /** The levels one owner holds over one account's position. */
        ExitOwner: {
            /** The handle of the account whose position the levels cover. */
            account: string;
            legs: components["schemas"]["ExitLeg"][];
            /** `human`, `agent:<id>` or `seat:<desk>/<name>`. */
            owner: string;
        };
        /** A take or a stop: a price, or a distance off the anchor. */
        ExitPoint: ((string | number) | components["schemas"]["ExitDistance"]);
        /** One symbol's row on `trading/exits`: what Taji holds over it, every account in it. */
        ExitRow: {
            /**
             * Why the day's corporate-actions check of an equity this row's exits
             * are held on (its own, an option's underlying, a level's `on` or a
             * rule's symbol) did not run, in its `failed` notice's words: what is
             * held stays live, unscreened. `null` once a check answers, or with no
             * equity.
             */
            actions_unchecked: (string | null);
            /** The orders in this symbol held until their rule passes. */
            activations: components["schemas"]["ExitActivation"][];
            owners: components["schemas"]["ExitOwner"][];
            /** The instrument's id. */
            symbol: string;
        };
        /**
         * The unit a pair's take or stop is stated in off the entry, the
         * ticket's: whole ticks, a percent of the anchor, dollars over the pair's
         * size, a percent of the account's equity.
         */
        ExitUnit: ("ticks" | "pct" | "usd" | "balance_pct");
        ExpiryType: ("regular" | "weekly" | "quarterly" | "daily");
        /**
         * One contract's facts. `multiplier` is dollars per 1.0 of price per
         * contract in every class (FIX 231), never an option's deliverable;
         * `spread_ticks` a net's ladder, `None` meaning `ticks`.
         */
        Facts: {
            /** The contract's expiry date. */
            expiry?: (string | null);
            /** The kind of expiry: `regular`, `weekly`, `quarterly` or `daily`. */
            expiry_type?: (components["schemas"]["ExpiryType"] | null);
            /** The first notice date of a future. */
            first_notice?: (string | null);
            /** When the contract last trades. */
            last_trade_at?: (string | null);
            /** The smallest order quantity. */
            min_qty?: (string | null);
            /** Dollars per 1.0 of price per contract, in every class. */
            multiplier?: (string | null);
            /** The grid an order quantity is a whole multiple of. */
            qty_step?: (string | null);
            /** `am` settles an option on its expiry's opening prices, `pm` on its close. */
            settlement?: (components["schemas"]["Settlement"] | null);
            spread_ticks?: (components["schemas"]["Ticks"] | null);
            /** `american` exercises any time to expiry, `european` only at it. */
            style?: (components["schemas"]["Style"] | null);
            ticks?: (components["schemas"]["Ticks"] | null);
        };
        /** A change that failed, a frame of its own: a framed `failed` is never heard again by a client away when it came. */
        Failure: {
            /** Why. */
            err: string;
            /** The node that failed to change; `link` for a link ceremony's. */
            path: string;
            /** A link ceremony's: the record it was sealing; else absent. */
            record?: string;
            /** The change this frame is. */
            seq: number;
            /** `failed`. */
            type: "failed";
        };
        /** One upstream's share of [`Liveness`]. */
        Fed: {
            /** The wall second anything last arrived on it, a forming minute included, `null` for none. */
            last_tick_utc: (number | null);
            /** The provider's wire word. */
            provider: string;
            state: components["schemas"]["UpstreamStatus"];
            /** The item as a read spells it, `equity:AAPL`. */
            symbol: string;
            /** The bar timeframe the upstream feeds. */
            timeframe: ("1m" | "5m" | "15m" | "30m" | "1h" | "4h" | "D" | "W" | "M" | "Y");
        };
        /** A commission off the venue doc's `## Fees`, every figure a decimal string. */
        Fee: {
            /** The day the page was read. */
            as_of: string;
            /** Charged on each contract. */
            per_contract: string;
            /** A micro future's `per_contract`, `—` where it is the same. */
            per_micro: string;
            /** Charged once on each order. */
            per_order: string;
            /** Charged on each share. */
            per_share: string;
            /** The vendor page the figures are read off. */
            source: string;
        };
        /**
         * One fee the venue charged the account outside any fill (its fee activities
         * carry no order id): booked against the day, never a fill.
         */
        FeeRow: {
            /**
             * USD at the venue's sign, a charge negative; `0` on a fee paid in the
             * asset, which already reached the position.
             */
            amount: string;
            /** Unix seconds. */
            at_utc: number;
            /**
             * The venue's own words for it (`Coinbase Transaction Fee`); `null` where
             * it gives none.
             */
            description: (string | null);
            /** The venue's id of the fee activity. */
            id: string;
            /** The venue's own sub-type word: `TAF`, `REG`, `CFEE`. */
            kind: string;
            /**
             * What it was charged on, in the venue's spelling; `null` where the venue
             * names nothing.
             */
            symbol: (string | null);
        };
        /** Whether the feed is up, as [`Liveness`] says it. */
        FeedState: (("lapsed" | "dialing" | "live") | "none");
        /** A venue's commission for a class (`## Fees`), or `not measured`. */
        Fees: (components["schemas"]["Fee"] | components["schemas"]["Unmeasured"]);
        /**
         * A dataset's answered pull: what it cost and the window the vendor was
         * asked for.
         */
        Fetch: {
            /** When the vendor answered, UTC seconds. */
            at_utc: number;
            /** What it cost, dollars as a decimal string. */
            cost_usd: string;
            /** The window asked for, `[from, to)` UTC seconds. */
            from: number;
            /** Rows the vendor sent. */
            rows: number;
            /** The window's end, exclusive. */
            to: number;
        };
        /** One member of a fetch body: a word's text, flag or number, or `null` for none. */
        FetchWord: (string | boolean | number | null);
        /**
         * Every JSON answer of `POST /fetch` at 200, as a schema: the asker knows
         * which from its `product` and `dry_run`. Each is serialized by its own builder.
         */
        Fetched: (components["schemas"]["PricedProduct"] | components["schemas"]["PricedBars"] | components["schemas"]["BoughtBars"] | components["schemas"]["CachedBars"] | components["schemas"]["ChainAnswer"] | components["schemas"]["VendorRow"]);
        /**
         * A fetch body: the buy's `desk_id` and `dry_run` beside the product's own query words
         * (`product`, defaulting to `bars`), each checked against what that product takes after the parse.
         */
        Fetching: { [key: string]: components["schemas"]["FetchWord"] };
        /**
         * Fibonacci retracement — levels at ratios of the `a`→`b` price move. `a` / `b`
         * are [`Anchor::TimePrice`].
         */
        FibRetracementV1: {
            /** The swing's start, ratio 0, as a time/price anchor (`{"kind":"time_price","time":<utc_seconds>,"price":<price>}`). */
            a: components["schemas"]["Anchor"];
            /** The swing's end, ratio 1, as a time/price anchor; its price must differ from `a`'s. */
            b: components["schemas"]["Anchor"];
            /** When true, the levels run from the swing to the right chart edge; false stops them at the swing's later end. */
            extend_right: boolean;
            /** The ratios to draw a level at, each in [-5, 5], at least one. The usual set is [0, 0.236, 0.382, 0.5, 0.618, 0.786, 1]. */
            levels: number[];
        };
        /** `secret` masked, never prefilled, cleared at the post; `text` and `url` shown. */
        FieldKind: ("text" | "secret" | "url");
        /**
         * The header's own numbers, unformatted: the entry and pairs a drag needs and
         * the figures the ticket shows beside them, `null` unknown.
         */
        Figures: {
            /** The pair an exit switched on starts at, 75 and 25 ticks off the anchor, `take_by`/`stop_by` over the draft's whole qty; `null` on a symbol whose tick Taji does not know. */
            defaults: (components["schemas"]["DefaultPair"] | null);
            /** The draft's entry price. */
            entry: string;
            /** The percent of buying power the size spends. */
            funds_pct: (string | null);
            /** The share one more pair would take. */
            next_pair_qty: string;
            /** `qty` after the split. */
            pairs: components["schemas"]["PairFigures"][];
        };
        /**
         * One execution as an account's `fills` serves it: the journal's, or the
         * venue's of an order no journal of ours names (placed outside Taji).
         */
        Fill: {
            /** UTC seconds. */
            at: number;
            /** The average cost the closed quantity met, on a fill that closed; `null` on an unpriced lot. */
            basis_at_close: (string | null);
            /** The quantity it closed (a flip's opening residual not in it), `null` on a fill that closed none. */
            closed: (string | null);
            /** The venue's; with the broker, the journal's dedupe key. */
            execution_id: (string | null);
            /** The fee the venue stated; `null` where it states none. */
            fee: (string | null);
            /** Base units the venue withheld from the units received (a crypto buy's fee taken in the asset), stated or measured once the venue's position is adopted; absent where none. */
            fee_in_kind?: (string | null);
            /** The intent's, `null` on a fill of an order Taji did not place. */
            id: (string | null);
            /** The key its position folds under. */
            instrument: components["schemas"]["Instrument"];
            /** The instrument as an item, `<kind>:<key>`. */
            item: string;
            /** The composite member that executed, `null` off a composite. */
            leg: (components["schemas"]["LegRef"] | null);
            /** The dollars per unit of price `realized` was priced at, on a fill that closed; `null` where it is not known. */
            multiplier: (string | null);
            /** The venue's member order. */
            order_id: (string | null);
            /** Who placed the order: `human`, `agent:<id>` or `seat:<desk>/<name>`, an exit its owner's; `null` on the venue's own. */
            owner: (string | null);
            /** The price it executed at. */
            price: string;
            /** The quantity executed. */
            qty: string;
            /**
             * What it booked against the average cost it met, gross of money fees
             * (a buy's fee in kind is in that cost), in dollars: times 100 on a standard option, the venue's point value on a
             * future; `null` on a fill that opens or adds, that closed an unpriced lot,
             * or whose multiplier is not known.
             */
            realized: (string | null);
            /** The side of the execution. */
            side: components["schemas"]["Side"];
            source: components["schemas"]["FillSource"];
        };
        /** How a word fills. */
        FillModel: ("touch" | "auction_close" | "auction_open" | "linked" | "net_mid" | "spread_stop");
        /**
         * How [`fill::judge`] reads an order on a bar it was shown: `verdict`
         * `fills` (at `price`), `rests` or `expires`, by `model`, off the bar opening
         * at `bar_utc`.
         */
        FillPreview: {
            /** The open of the bar the order was read on, RFC-3339 UTC. */
            bar_utc: string;
            /** A spread's `net_mid`, on its net bar. */
            model: components["schemas"]["FillModel"];
            /** What it fills at; a spread's signed, a credit negative. */
            price: (string | null);
            verdict: components["schemas"]["FillVerdict"];
        };
        /** Holds once any order of the account fills in `symbol` of `class`. */
        FillRule: {
            class: components["schemas"]["InstrumentClass"];
            join: components["schemas"]["Join"];
            /** The symbol whose fill holds the rule. */
            symbol: string;
        };
        /** Holds once any order of the account fills in `symbol` of `class`. */
        FillRuleAsk: {
            class: components["schemas"]["InstrumentClass"];
            join: components["schemas"]["Join"];
            /** The symbol whose fill holds the rule. */
            symbol: string;
        };
        /** Who observed a fill. */
        FillSource: ("Replay" | "BrokerWire" | "ReconcilerDiscovery" | "Venue");
        /** What [`fill::judge`] read of an order on one bar. */
        FillVerdict: (("rests" | "expires") | "fills");
        /** Every account's fills, ascending by `at`, from ET midnight unless `from` names a bound. */
        Fills: components["schemas"]["BookFill"][];
        /**
         * The Strategy finder over one chain read: the best candidates by expected
         * payoff.
         */
        Finding: {
            /**
             * When the chain read's figures stood, its `snapshot_dt`: its newest
             * row's quote time, else when it was fetched; `null` where it holds no row.
             */
            as_of: (string | null);
            /** Best first by expected payoff, at most the ask's `limit`. */
            candidates: components["schemas"]["Candidate"][];
            /** The most candidates one ask prices. */
            cap: number;
            /** Whether `evaluated` reached `cap`. */
            capped: boolean;
            /** Candidates priced; at `cap`, `capped` and the rest unread. */
            evaluated: number;
            /** Which of the provider's feeds quoted the chain. */
            feed: (string | null);
            /** The expiries asked, `yyyy-mm-dd`. */
            from: string;
            /** Who answered the chain. */
            provider: (string | null);
            /** The expected price range, percent from spot. */
            range: [number, number];
            /** The underlying's last trade the chain read states, what `range` is a percent from. */
            spot: string;
            /** The last expiry asked, `yyyy-mm-dd`. */
            to: string;
            /** The chain's underlying, bare (`SPX` for `$SPX.X`). */
            underlying: string;
        };
        /**
         * When a [`Watch`] tripped, at what price (`None` for an instant), and
         * whether the user has read it in the Alerts log.
         */
        Fired: {
            /** When it tripped, UTC seconds. */
            at_utc: number;
            /** When a late poll logged it, past `at_utc`; `None` when on time. */
            logged_utc?: (number | null);
            /** Outside its alert's schedule: logged, told to no one. */
            muted?: boolean;
            /** The price it tripped at, `None` for an instant. */
            price?: (number | null);
            /** Whether the user has read it in the Alerts log. */
            read: boolean;
        };
        /** The seven flag colours, in menu order. */
        Flag: ("red" | "blue" | "green" | "orange" | "purple" | "cyan" | "pink");
        /** A link form stepped through, or one of the kernel's own. */
        Flow: {
            /** The form's manifest sentence for what the user does once it is linked, else `null`. */
            after: (string | null);
            /** The page `flow/open {flow, step: "after"}` opens for `after`, the manifest's `after_open`, else `null`. */
            after_open: (components["schemas"]["Open"] | null);
            /**
             * Where the flow stands, the first that holds: its link in flight (the step its channel's arm
             * last said, else `sign_in` once `link.linking` names its record and URL); `vault` while it is
             * a step; `type` while `carried` is not empty; a channel's kept refusal word (on the step whose
             * `fails` holds it, else the step last said, else the first); any other form's `link.last`
             * where its `record` is the form's record (else its plugin), `ok` is false and `err` is not
             * `cancelled`, none while the flow's mark is later than `last.at_utc` (on the step whose
             * `fails` holds it, else where the vocabulary places it: `invalid_key`, `rejected`, `callback`
             * on `type`; `timeout`, `exchange`, `register` on `sign_in`; `denied` on `sign_in` else
             * `type`; `unreachable` and `storage_failed` on the last step); `pair` while the channel's row
             * is `pairing`; a `sign_in` that lapsed (`due` on a done flow whose `link.venues.<plugin>.relink`
             * is true, `expired` where `link.data.<plugin>.expired` is); on a flow not done the step after
             * its mark; else
             * `null`. The remote-access arm's form stands instead on the step the arm last said while
             * `linking` (else the first); on a kept `error`, the step whose `fails` holds it with its
             * `refusals` sentence, else the step last said (else the first) as the word `remote` with the
             * error's sentence; on `pair` while `on` with no phone paired on the live code; else `null`. A
             * step before `at` is `done`, and with none every step is as the flow.
             */
            at: (components["schemas"]["Standing"] | null);
            /** The panel the form opens on, off its manifest. */
            brief: components["schemas"]["Brief"];
            /**
             * On a done flow whose plugin serves bars, what its plan grants per class (the hub's
             * `grants.json`, as `link.data` reads it), else `null`.
             */
            can: ({ [key: string]: (components["schemas"]["Access"] | null) } | null);
            /** The field names carried in memory for the flow (`flow/secret`), `[]` when none. */
            carried: string[];
            /**
             * Whether it is linked: a channel's or a voice provider's row `linked` or `locked`, the remote-access arm `on` or
             * `off` with a phone paired, a venue's record sealed in the form's env, a data provider's
             * `link.data` entry.
             */
            done: boolean;
            /** The form's id, as `link/forms` serves it. */
            form: string;
            /**
             * The chat `flow/hand` started for the flow while it is open on the running adapter and the flow
             * is not `done`, else `null` (a read that finds the flow `done` ends the hand-off). A `working`
             * turn is `needs_you` while `flow/need` is set or the standing step (`at.step`, else the first
             * step not `done`) is `yours`, and an ended turn is `needs_you`, `why` that step's `title`.
             */
            hand: (components["schemas"]["Hand"] | null);
            /** The plugin the form links, `null` on the kernel's own. */
            plugin: (string | null);
            /**
             * The short ask the sheet hands to the Agent panel (naming the title, id and MCP tools), `null`
             * when `done` or `carried` is not empty: the agent does the steps it can and walks the user
             * through their `yours` ones.
             */
            prompt: (string | null);
            /**
             * The kernel's `vault` (the form seals a secret and the vault is not `unlocked`), then the
             * manifest's `do` steps, then `type` (it has fields), `pair` (its manifest sets `pairs = true`)
             * and `sign_in` (it is OAuth, or its sign-in opens a host). On the remote-access arm's form, the
             * step its link stands on while `linking` opens `GET /read/remote`'s `open`, "Sign in" on the
             * first step (the arm's sign-in).
             */
            steps: components["schemas"]["Step"][];
            /** The form's title. */
            title: string;
        };
        /** The secret fields held for a flow's next post, by name. */
        FlowCarried: {
            /** The names then held, in the form's `fields` order; never a value. */
            carried: string[];
        };
        /** A flow's prompt handed to a new chat. */
        FlowHanded: {
            /** Always `true`. */
            opened: boolean;
            /** The chat the prompt was asked in. */
            session: string;
        };
        /** The `do` step a flow now stands marked at. */
        FlowMarked: {
            /** The step marked, `null` for none. */
            marked: (string | null);
        };
        /** Whether the step the agent is doing on a flow waits on the user's own hand. */
        FlowNeeded: {
            /** The flag as it now stands; `false` with no hand-off on the flow. */
            needs: boolean;
        };
        /** What `flow/open` did. */
        FlowOpened: {
            /** Whether the place was opened. */
            opened: boolean;
        };
        /** Whether a hand-off moved. */
        FlowPassed: {
            /** `false` with no hand-off on `flow`. */
            passed: boolean;
        };
        /** Whether a flow was taken back. */
        FlowTaken: {
            /** `false` with no hand-off on `flow`. */
            taken: boolean;
        };
        /** Every flow by its id: each served form's, then the kernel's own `vault`, `agent` and `first`. */
        Flows: { [key: string]: components["schemas"]["Flow"] };
        /** `GET /read/link/forms`'s body. */
        Forms: {
            forms: components["schemas"]["LinkForm"][];
        };
        /** A new Desk, named, its instructions `DESK.md` from the start. */
        Founding: {
            /** `DESK.md`'s text, at most 64 KiB; none writes no file. */
            instructions: (string | null);
            /** The Desk's name; blank is 400. */
            name: string;
        };
        /** One linked source's live path, off its `READS` `Live` side and its offer's `FRESH`. */
        FreshSource: {
            /** Seconds between asks of a polled source, `null` for a stream. */
            every_s: (number | null);
            /** The class's hours where a vendor line states them, else `null`. */
            hours: (string | null);
            how: components["schemas"]["Arrival"];
            /** How many seconds behind it arrives: a delayed grant's own (a basic equity or options plan can be 15 minutes late per its audit doc), 0 for a crypto socket; a plan-only source streams on a `plan` key alone; a polled source is a twice-a-second poll. */
            lag_s: number;
            /** The linked provider's word. */
            source: string;
            /** How many symbols one upstream holds of the product. */
            symbols_at_once: components["schemas"]["AtOnce"];
            /** Why a lag above 0 is the plan's, `null` at 0. */
            why: (string | null);
        };
        /** The source a row's lowest lag belongs to. */
        Freshest: {
            /** That source's `lag_s`. */
            lag_s: number;
            /** The word of the source with the lowest lag. */
            source: string;
        };
        /** What each linked source's live path can give, per class and product; nothing linked is `rows: []`. */
        Freshness: {
            rows: components["schemas"]["FreshnessRow"][];
        };
        /** One class and product's live paths. */
        FreshnessRow: {
            /** One of `classes` on `data/coverage`. */
            class: string;
            /** The source with the lowest lag. */
            freshest: components["schemas"]["Freshest"];
            /** `1m` for `bars`, `null` for every other product. */
            granularity: (components["schemas"]["Granularity"] | null);
            /** The data product, as the bridge's `data_<product>` tools name it. */
            product: string;
            sources: components["schemas"]["FreshSource"][];
        };
        /** What a frozen window's one store load reads, clipped to the held series: UTC seconds, `[from, to)`. */
        FrozenSpan: {
            /** The first second read, inclusive. */
            from: number;
            /** The second the read stops before. */
            to: number;
        };
        /** A client's one-shot read of `GET /get/<product>?<query>`, answered once under its `id`. */
        Get: {
            /** The client's own id for the read. */
            id: string;
            /** Any `GET /get/<product>` product. */
            product: string;
            /** That product's query string, `cursor=<id>` included. */
            query: (string | null);
            /** `get`. */
            type: "get";
        };
        /** How an order executes as a line's label prints it ([`Exec::glyph`]). */
        Glyph: ("LMT" | "STP" | "STP LMT" | "MKT" | "TRAIL" | "MOO" | "MOC" | "LOO" | "LOC");
        /** YYYY-MM-DD (through that date's close) or a datetime with an offset */
        GoodTill: string;
        /** What a key's plan grants one class. */
        Grant: {
            /** The class's access; `null` unknown. */
            access: (components["schemas"]["Access"] | null);
            /** The plan's own depth, in `depth`'s words. */
            depth: (components["schemas"]["BarsDepth"] | null);
            /** A delayed plan's lag in seconds, else `null`. */
            late_s: (number | null);
            /** Each product granted otherwise than the class, by product word; a refusal learned this run is `refused`. */
            products: { [key: string]: components["schemas"]["ProductAccess"] };
        };
        /** A bars granularity. */
        Granularity: ("D" | "1m");
        /**
         * A position's greeks: each leg's per share (`option_model::Figures`'
         * units), signed by side, times its ratio, the qty and the multiplier.
         */
        Greeks: {
            /** Dollars the position gains per 1.00 the underlying rises. */
            delta: string;
            /** The change in `delta` per 1.00 the underlying rises. */
            gamma: string;
            /** Dollars the position gains per point (0.01) of the risk-free rate. */
            rho: string;
            /** Dollars the position gains per calendar day. */
            theta: string;
            /** Dollars the position gains per point (0.01) of implied volatility. */
            vega: string;
        };
        Ground: ("solid" | "gradient");
        Group: ("directional" | "income" | "volatility" | "neutral" | "hedging");
        /** A new group of the account's positions. */
        GroupCreation: {
            /** 2 to 4 held positions of one underlying, each the part the group holds. */
            members: components["schemas"]["GroupMemberAsk"][];
        };
        /**
         * One link from an order to another of its group, in the venue's words:
         * `OSO` names a child, `OSP` the parent, `BRK`/`OCO` a sibling.
         */
        GroupLink: {
            /** The linked order's venue id. */
            order_id: string;
            /** The venue's word: `OSO` the linked order is a child, `OSP` the parent, `BRK` or `OCO` a sibling. */
            relationship: string;
        };
        /** The part of one position a group holds, or no group holds. */
        GroupMember: {
            /** As `Position.item`. */
            item: string;
            /** Signed, long positive, whole. */
            qty: string;
        };
        /** The part of one position a group holds, or no group holds. */
        GroupMemberAsk: {
            /** As `Position.item`. */
            item: string;
            /** Signed, long positive, whole. */
            qty: (string | number);
        };
        /** Groups merged into one. */
        GroupMerge: {
            /** Two or more groups' `id`s as last read; their union holds at most 4 members. */
            ids: string[];
        };
        /** A group split into parts. */
        GroupSplit: {
            /** The group's `id` as last read. */
            id: string;
            /** Each part 2 or more of the group's members; what no part names stays one more group, or falls ungrouped with fewer than two members. */
            parts: components["schemas"]["GroupMemberAsk"][][];
        };
        /** A group's members replaced. */
        GroupUpdate: {
            /** The group's `id` as last read. */
            id: string;
            /** 2 to 4, as `create`'s; `[]` dissolves the group. */
            members: components["schemas"]["GroupMemberAsk"][];
        };
        /** `trading/<acct>/groups`: the account's positions as groups. */
        Groups: {
            /** `null` until the venue first answers its groups on the account. */
            groups: (components["schemas"]["PositionGroup"][] | null);
            /** Each held share or option quantity no group holds; `null` until the venue first answers its groups on the account. */
            ungrouped: (components["schemas"]["GroupMember"][] | null);
        };
        /** A chat's hand: where its turn stands, as `GET /read/agent`'s `hands` and a flow's `hand` serve it. */
        Hand: {
            /** The adapter's id. */
            agent: string;
            /** The flow whose hand-off holds the chat, else `null`. */
            flow: (string | null);
            /** The running turn's newest tool call in words, `null` with no turn running. */
            last: (components["schemas"]["LastCall"] | null);
            /** The adapter's name. */
            name: string;
            /** The chat's session. */
            session: string;
            state: components["schemas"]["HandState"];
            /**
             * `asking` the waiting card's Taji tool or its kind's word, or a parked act's summary;
             * `needs_you` the waiting question; `failed` the turn's error; else `null`.
             */
            why: (string | null);
        };
        /**
         * A chat's state: `asking` a card or approval waits, `needs_you` its question waits, `working` a turn
         * runs, `failed` its turn's error, `stopped` cancelled, `done` idle. Ordered highest precedence first.
         */
        HandState: ("asking" | "needs_you" | "working" | "failed" | "stopped" | "done");
        /** One handle this device holds a bar series under, folded over its symbols. */
        Handle: {
            /** The widest span's first day over the symbols, `YYYY-MM-DD`. */
            held_from: (string | null);
            /** The widest span's last day over the symbols, `YYYY-MM-DD`. */
            held_to: (string | null);
            /** `<class>/bars/<1m|5m|30m|1h|4h|D>`, the class of each held symbol. */
            id: string;
            /** The handle's interval tier. */
            interval: string;
            /** The linked sources' earliest day for it (`data/coverage/<class>`), `null` where not measured. */
            reach_from: (string | null);
            /** Rows summed over the symbols' series. */
            rows: number;
            scope: components["schemas"]["Holder"];
            /** How many symbols are held under the handle. */
            symbols: number;
            /** How far back the user wants it kept (`<state dir>/cache.json`), else `held_from`. */
            target_from: (string | null);
        };
        /** A flow's `prompt` handed to a new chat. */
        Handoff: {
            /** The agent to ask; else the last Desk's installed agent, else the first installed. */
            agent: (string | null);
            /** The flow's id, as `GET /read/flows` serves it. */
            flow: string;
        };
        /**
         * A price and the instant it was read, for the risk gate's notional and
         * staleness rules.
         */
        HedgeRef: {
            /** When `price` was read. */
            asof: string;
            /** The underlying's price. */
            price: string;
        };
        /** Every series the store holds of one product, one entry each. */
        Held: components["schemas"]["HeldSpan"][];
        /** Who holds an order that waits on its rule: Taji, never a venue. */
        HeldBy: "taji";
        /** What `GET /read/trading/exits` answers. */
        HeldExits: {
            /**
             * What boot found in `exits.json` and could not resume, one line each,
             * kept for the run: nothing this run does resumes what one names.
             * `[]` with none.
             */
            notices: string[];
            /** One row per symbol Taji holds levels or orders over, `[]` with none. */
            rows: components["schemas"]["ExitRow"][];
        };
        /**
         * An exit leg the venue holds against an order of ours: no intent names it
         * and no line is drawn for it; it is addressed through its parent.
         */
        HeldLeg: {
            /** A single pair's stop's adjust rule, `null` with none. */
            adjust: (components["schemas"]["Adjust"] | null);
            exec: components["schemas"]["Glyph"];
            leg: components["schemas"]["ExitKind"];
            /** The take's limit or the stop's trigger. */
            price: string;
            /** The side that closes the entry. */
            side: components["schemas"]["LabelSide"];
            /** A multibracket's pair, by its tranche's index; `null` on a single pair. */
            tranche: (number | null);
        };
        /** A held option's contract row as the legs net quotes it bought alone, read once per refresh pass whether or not a pane watches it. Per share, the vendor's unless named in `computed`; every figure and `provider` is `null` before the first pass or where the quote is refused. */
        HeldOption: {
            /** The ask per share. */
            ask: (string | null);
            /** The bid per share. */
            bid: (string | null);
            /** The figures Taji's model supplied (spot the underlying's live last trade); `[]` when none is Taji's. */
            computed: (string[] | null);
            /** Per share; Taji's model's when named in `computed`. */
            delta: (string | null);
            /** The calendar days from today (ET) to expiry, `0` on expiry day. */
            dte: (number | null);
            /** Per share; Taji's model's when named in `computed`. */
            gamma: (string | null);
            /** The implied volatility; Taji's model's when named in `computed`. */
            iv: (string | null);
            /** The vendor the quote came from. */
            provider: (string | null);
            /** Per share; Taji's model's when named in `computed`. */
            rho: (string | null);
            /** The underlying's one-standard-deviation move to expiry; Taji's model's when named in `computed`. */
            std_dev: (string | null);
            /** The theoretical value per share; Taji's model's when named in `computed`. */
            theo: (string | null);
            /** Per share; Taji's model's when named in `computed`. */
            theta: (string | null);
            /** Per share; Taji's model's when named in `computed`. */
            vega: (string | null);
        };
        /** An order Taji holds for a price rule, as the `orders` read and `trading/exits` show it. */
        HeldOrder: {
            /** The handle of the row it will be placed on. */
            account: string;
            held_by: components["schemas"]["HeldBy"];
            /** The id the intent was journaled under. */
            intent_id: string;
            kind: components["schemas"]["OrderKind"];
            /** The rule it waits on, in words. */
            note: (string | null);
            state: components["schemas"]["ActivationState"];
            /** Why a held one is not judged. */
            suspended: (string | null);
            /** The instrument's id. */
            symbol: string;
            /** How an ended one ended; `null` while held or sending. */
            why: (string | null);
        };
        /** One held series: its spans and rows (a chain's spans one a day held). */
        HeldSpan: {
            /** The price basis: `raw`, `split`, `split-spinoff` or `split-dividend-spinoff`. */
            adjustment: ("raw" | "split" | "split-spinoff" | "split-dividend-spinoff");
            product: components["schemas"]["DataProduct"];
            /** The provider word the series is held from. */
            provider: string;
            /** Rows summed over the spans. */
            rows: number;
            spans: components["schemas"]["SessionSpan"][];
            /** The item as a read spells it, `equity:AAPL`. */
            symbol: string;
            /** `null` on a chain. */
            timeframe: ("1m" | "5m" | "15m" | "30m" | "1h" | "4h" | "D" | "W" | "M" | "Y" | null);
        };
        /** `/ws/live`'s first frame: this connection and the kernel's change number. */
        Hello: {
            /** This connection's name, which the window's indicator previews carry (its close is `ui/gone` on it). */
            client: string;
            /** With the auth's `since`, each distinct path changed after it, by its newest change; absent without `since` or with `resync`. */
            paths?: string[];
            /** `true` when the kernel cannot tell what changed since the auth's `since` (older than the changes it keeps, or another run's): the client rereads everything. Absent otherwise. */
            resync?: boolean;
            /** This run's current change number, one counter for every `/ws/live` socket from the boot's Unix microsecond. */
            seq: number;
            /** `hello`. */
            type: "hello";
        };
        /** A `#rrggbb` colour, lowercased. */
        Hex: string;
        /**
         * A frozen historical time window — UTC seconds, inclusive on both ends.
         *
         * The canonical "this pane shows [start, end], frozen" vocabulary, shared by
         * every layer that names a frozen evidence pane: `taji-chart`'s
         * `ChartBinding.window` (where it joins the binding identity AND its
         * `key()`, so live→frozen and frozen→frozen rebinds mechanically regress the
         * skeleton — no-stale-reveal by construction), `taji-chart-objects`'
         * `PaneViewSnapshot.window` (so checkpoint restore rebinds frozen panes
         * faithfully), and the agent tool DTOs. One type everywhere — the
         * `DeskId`/`TurnId` precedent; defining per-crate twins would invite
         * mapping drift at every seam.
         *
         * The contract is **source-agnostic**: "load the authoritative bars for this
         * range", whatever store serves them.
         *
         * Serialized snake_case (`start_utc` / `end_utc`) — the agent wire shape and
         * the boundary-snapshot vocabulary agree by construction.
         */
        HistoricalWindow: {
            /**
             * Window end, UTC seconds (inclusive). Always ≥ `start_utc` for windows
             * admitted through the agent ingest gate; constructors do not enforce it
             * (defensive consumers normalize).
             */
            end_utc: number;
            /** Window start, UTC seconds (inclusive). */
            start_utc: number;
        };
        /** An unlinked provider's history of a product. */
        HistoryExtend: {
            cost: components["schemas"]["Cost"];
            /** The first day (`YYYY-MM-DD`) linking it would reach, as `HistorySource.from` states it; `null` not measured. */
            from: (string | null);
            /** As `HistorySource.history`. */
            history: string;
            /** The `fundamentals` kinds it serves; absent off `fundamentals`. */
            kinds?: (string[] | null);
            /** The provider's word, what to link. */
            link: string;
        };
        /** One product's history at one granularity. */
        HistoryRow: {
            /** The unlinked providers, what linking them would add. */
            extend: components["schemas"]["HistoryExtend"][];
            /** The earliest day (`YYYY-MM-DD`) any linked source reaches; `null` not measured. */
            from: (string | null);
            /** `D` or `1m` for `bars`, `null` for every other product. */
            granularity: (components["schemas"]["Granularity"] | null);
            /** The data product, as the bridge's `data_<product>` tools name it. */
            product: string;
            /** The linked providers. */
            sources: components["schemas"]["HistorySource"][];
        };
        /** A linked provider's history of a product. */
        HistorySource: {
            /** The most-adjusted basis a bars ask takes; `null` off bars. */
            adjustment: (string | null);
            /** The first day (`YYYY-MM-DD`), off the provider's `depth` for bars and its `plugins/<provider>/src/offer.rs` `REACH` for the rest; `null` not measured or, with `rolling_days`, a trailing window. */
            from: (string | null);
            /** `range` (any span), `today` (the vendor's now alone) or `sessions` (one past session per buy). */
            history: string;
            /** The `fundamentals` kinds it serves; absent off `fundamentals`. */
            kinds?: (string[] | null);
            /** Days in the trailing window, `null` where it keeps none. */
            rolling_days: (number | null);
            /** The equity sessions it serves. */
            sessions: components["schemas"]["EquitySession"][];
            /** The linked provider's word. */
            source: string;
            /** Whether dividends are adjusted. */
            total_return: boolean;
        };
        /** Whose copy a handle is; `mine` is this device's. */
        Holder: "mine";
        /** One row's hold on an item. */
        Holding: {
            /** The row's handle. */
            account: string;
            /** What the open position cost; `null` on a lot whose basis Taji cannot state. */
            basis: (string | null);
            /** The row's part of its account's `day.pnl`; `null` where it has no mark or multiplier, or a part held into the day has no prior close. */
            day_pnl: (string | null);
            /** The desk whose seat owns it, `null` on any other owner. */
            desk_id: (string | null);
            liveness: (components["schemas"]["MarkState"] | null);
            /** The row's newest price for it, `liveness` says how current; `null` where nothing priced it. */
            mark: (string | null);
            /** Signed, long positive. */
            net: string;
            /** Who owns it: `human`, `agent:<id>` or `seat:<desk>/<name>`; `null` on a venue-held row. */
            owner: (string | null);
            /** `(mark − basis) / basis × 100`, signed by the side held; `null` without both. */
            pct: (string | null);
            /** Its `owner`, else `venue` (Taji did not place it). */
            placed_by: string;
            /** What today's closing fills of this row on it booked: `0` with none, `null` where one booked none. */
            realized_today: (string | null);
            /** The quantity its stops cover, never above `net`. */
            stopped: string;
            stops: components["schemas"]["Stop"][];
            /** A venue-held row an unresolved order of ours names. */
            unconfirmed: boolean;
            /** In dollars; `null` where it is not known. */
            unrealized: (string | null);
            /** The venue holds it and Taji did not place it. */
            venue_held: boolean;
        };
        /**
         * Horizontal price line — spans the full visible time range at a fixed price.
         * `anchor` is an [`Anchor::PriceOnly`].
         */
        HorizontalV1: {
            /** The price level the line sits at, as a price-only anchor (`{"kind":"price_only","price":123.45}`). The price is in the symbol's quote currency. The line spans the full visible time range. */
            anchor: components["schemas"]["Anchor"];
        };
        Hours: ("24/7" | "weekdays" | "working");
        /** One indicator the catalog lists: what `add_indicator` takes a `definition` from. */
        Indicator: {
            /** The group the Indicators list files it under; `My scripts` for a Desk's own. */
            category: string;
            /** Its parameters at their defaults, an object of the parameters' own values. */
            defaults: unknown;
            /**
             * What `add_indicator` takes: `name@<version>`; a plugin's script's bare
             * `name`, which it also takes at its plugin's version
             * (`name@<version>`); a layer's id.
             */
            definition: string;
            /** What it computes, one sentence; empty on a Desk's own script. */
            description: string;
            /** The kernel's name, which a plugin keys on. */
            name: string;
            /** Whether it draws over the price or in its own pane. */
            pane: components["schemas"]["IndicatorPane"];
            /** The outputs in column order. */
            plots: components["schemas"]["IndicatorPlot"][];
            /** A plugin's layer, or its script that declares needs: one entry per class it is read on, `missing` what no linked, on provider serves there; a class absent, not for it. */
            readiness?: {
                /** The chart's instrument class. */
                class: string;
                /** Each need no linked, on provider serves at its span; empty, it is ready. */
                missing: {
                    /** A core product's word, or a plugin's `<id>.<name>`. */
                    product: string;
                    /** The providers that would serve it, unlinked or linked with their data off, by id; empty, none would. */
                    providers: string[];
                    /** `history`, `live` or `now`. */
                    span: string;
                }[];
            }[];
            /** The parameters and settings as a JSON Schema; the settings are `source`, `calc`, `calc_closes`, `offset`, `origin` and `style`, the binding's look, whose `plots` keys are the outputs. */
            schema: components["schemas"]["Schema"];
            /** The legend's name. */
            short: string;
            /** The script's TypeScript. */
            source?: string;
            /** Its test's source, `null` with none. */
            test?: (string | null);
            /** The word the Indicators list shows, the common word where there is one. */
            title: string;
        };
        /**
         * Data-only snapshot of indicator-binding state.
         *
         * No `IndicatorHandle` dependency — the host crate reconstructs the runtime
         * handle from `definition` at restore time via the `IndicatorRegistry` trait.
         * Data lives in the shared substrate layer,
         * behavior lives in the host.
         */
        IndicatorBindingSnapshot: {
            /**
             * The indicator's catalog definition (`name@version`), used by
             * `IndicatorRegistry::get_or_build` to rehydrate the runtime
             * `IndicatorHandle` at restore time.
             */
            definition: string;
            /**
             * Indicator parameters as a JSON value — the host's typed param decoder
             * re-parses these against the indicator's published schema on restore.
             */
            params: unknown;
        };
        /** A TypeScript indicator compiled and checked on the fixture without storing. */
        IndicatorCheck: {
            /** The TypeScript indicator source (`@taji/indicators`), 256 KiB at most. */
            source: string;
            /** Optional test module for the indicator, 256 KiB at most. */
            test: (string | null);
        };
        /** What `indicators/check` found; nothing is stored. */
        IndicatorChecked: {
            /** Why the source does not compile; empty when it does. */
            errors: components["schemas"]["Diagnostic"][];
            /** The check's report; `null` when `errors` is not empty. */
            report: (components["schemas"]["CheckReport"] | null);
        };
        /** An indicator's params changed, beside the window's own members. */
        IndicatorEdit: {
            /** A `/ws/live` hello's `client`, owner of a preview's lease. */
            client: (string | null);
            /** The params it believes the binding holds: otherwise 409 `changed`, nothing applied. */
            expect: unknown;
            /** The id of the indicator to change, as learned from the chart read model. Must be a live indicator. */
            id: string;
            /** The numeric id of the chart pane the indicator lives on, as learned from the chart read model. */
            pane_id?: number;
            /** The complete new parameter object (replaces the current params; not a partial patch). Must satisfy the indicator's parameter schema. */
            params: unknown;
            /** The settings dialog previewing an edit: applied and framed, no undo step. The first on a binding opens a lease on its params before, owned by `client`, which Ok, any recorded update, the binding's removal, an undo or redo that moves it or a preview of those params back ends; when that connection closes the lease passes to the open connection that previewed last, else reverts the binding to them, no undo step, expecting what it last previewed, so any change since stands; one no open connection owns reverts after 10 minutes with no post. */
            preview: boolean;
            /** The params its one recorded step returns to, refused as the indicator refuses params. */
            was: unknown;
        };
        /** Where an indicator draws. */
        IndicatorPane: ("overlay" | "subplot");
        /** One output of an indicator. */
        IndicatorPlot: {
            /** A `char` or `marker` plot's place against its value; absent on any other. */
            at?: (string | null);
            /** A `char` plot's character; absent on any other. */
            char?: (string | null);
            /** Its colour, `#rrggbb` or `#rrggbbaa`. */
            color: string;
            /** The palette of a painted output; absent otherwise. */
            colors?: (string[] | null);
            /** `true` where a script computes the colour, in place of `colors`; absent otherwise. */
            computed?: (boolean | null);
            /** What it draws as, a `get/indicators` kind. */
            kind: components["schemas"]["PlotKind"];
            /** The output's name, the stream's own. */
            name: string;
            /** A `marker` plot's shape; absent on any other. */
            shape?: (string | null);
            /** The word the Data window shows for it. */
            title: string;
        };
        /**
         * One persisted indicator binding: the live object's identity
         * ([`ObjectId`](taji_chart_objects::ObjectId)) + the data-only
         * [`IndicatorBindingSnapshot`](taji_chart_objects::IndicatorBindingSnapshot)
         * (definition + params — REUSED, not re-minted) plus the live object's render
         * gates. Re-bound at restore via the caller-supplied rebind closure
         * (`IndicatorRegistry::get_or_build(definition, params, id, source)`), which
         * receives this whole record so the rebuilt object preserves `id`.
         *
         * **Why `id` is persisted.** Annotation ids
         * are already persisted (id stability across boots is a contract — an agent
         * resuming a restored conversation can reference an annotation by id); indicator
         * object ids must match that contract for the same reason. The id is the
         * chart-object identity (`ChartObject::id()`), distinct from the binding's
         * `definition` (which identifies the indicator *kind*, not this instance). Restore
         * hands `id` to the rebind closure so the rebuilt `IndicatorHandle` carries the
         * SAME id it had pre-boot.
         *
         * **`PartialEq` is hand-written, not derived** — the reused
         * `IndicatorBindingSnapshot` does NOT derive `PartialEq` (it's a foreign,
         * data-only type carrying a `serde_json::Value`). The brief reuses the
         * snapshot rather than re-minting a `PartialEq` mirror, so equality is
         * implemented here over `id` + its two fields (`definition: String` + `params:
         * serde_json::Value`, both `PartialEq`) plus the local render gates.
         */
        IndicatorRecord: {
            /**
             * The chart-object identity (`ChartObject::id()`) — persisted so restore
             * rebuilds the indicator under the SAME id and
             * agent references survive a boot.
             */
            id: string;
            /** Manipulation guard. */
            locked: boolean;
            /** definition + params (the reused leaf snapshot). */
            snapshot: components["schemas"]["IndicatorBindingSnapshot"];
            /** Legend eye-toggle state. */
            visible: boolean;
            /** Render z-order within the chart-objects layer. */
            zIndex: number;
        };
        /** An indicator removed from a chart pane. */
        IndicatorRemoval: {
            /** The id of the indicator to remove, as learned from the chart read model. Must be a live indicator. */
            id: string;
            /** The numeric id of the chart pane the indicator lives on, as learned from the chart read model. */
            pane_id?: number;
        };
        /** Tests run against a stored custom indicator on a Desk. */
        IndicatorTest: {
            /** The stored custom indicator (`<name>` for the latest, `<name>@<N>` for a pinned version). */
            definition: string;
            /** Optional test module, 256 KiB at most; absent runs the version's stored tests. */
            test: (string | null);
        };
        /** A version's tests, run. */
        IndicatorTested: {
            /** `<name>@<N>`. */
            definition: string;
            /** One result per test the `test` module declares. */
            tests: components["schemas"]["TestResult"][];
        };
        /** A version of a Desk's indicator, stored or already held. */
        IndicatorWritten: {
            /** `<name>@<N>`. */
            definition: string;
            /** The check the source passed. */
            report: components["schemas"]["CheckReport"];
        };
        /** Every indicator a catalog lists, the registered ones then a Desk's customs. */
        Indicators: components["schemas"]["Indicator"][];
        /** An installed plugin's record. */
        Installation: {
            /** Whether the plugin is seated; `false` where a boot check refused it. */
            enabled: boolean;
            /** The installed publisher. */
            publisher: string;
            /** The installed version. */
            version: string;
        };
        /** An installed plugin. */
        InstalledPlugin: {
            /** The plugin's id, as `GET /read/plugins` rows it. */
            id: string;
        };
        /** A Desk's instructions, its `DESK.md`. */
        Instructions: {
            /** The whole `DESK.md`, `""` when there is none. */
            text: string;
        };
        /**
         * What an order trades, identity only: side, effect and ratio stay on the
         * order. Adding a class is one variant here and one [`InstrumentClass`].
         */
        Instrument: ({
            Equity: {
                /** The ticker. */
                symbol: string;
            };
        } | {
            Option: {
                /** The expiration date. */
                expiry: string;
                right: components["schemas"]["OptionRight"];
                /** The OCC series, which can differ from the underlying's symbol. */
                root: string;
                /** The strike price per share. */
                strike: string;
            };
        } | {
            Future: {
                /** The contract's month, 1 to 12. */
                month: number;
                /** The futures root, `ES` of `ESZ26`. */
                root: string;
                /** The four-digit year of the contract's month. */
                year: number;
            };
        } | {
            FutureOption: {
                /**
                 * The contract as `NQZ26 C30750`: the future, the right and the strike,
                 * then a trading class where it differs from the root.
                 */
                contract: string;
            };
        } | {
            Crypto: {
                /** The pair as `BTC/USD`. */
                pair: string;
            };
        } | {
            Forex: {
                /** The pair as `EUR/USD`. */
                pair: string;
            };
        } | {
            Index: {
                /** The symbol with its `$`, `$SPX`. */
                symbol: string;
            };
        });
        /**
         * What an order trades, identity only: side, effect and ratio stay on the
         * order. Adding a class is one variant here and one [`InstrumentClass`].
         */
        InstrumentAsk: ({
            Equity: {
                /** The ticker. */
                symbol: string;
            };
        } | {
            Option: {
                /** The expiration date. */
                expiry: string;
                right: components["schemas"]["OptionRight"];
                /** The OCC series, which can differ from the underlying's symbol. */
                root: string;
                /** The strike price per share. */
                strike: (string | number);
            };
        } | {
            Future: {
                /** The contract's month, 1 to 12. */
                month: number;
                /** The futures root, `ES` of `ESZ26`. */
                root: string;
                /** The four-digit year of the contract's month. */
                year: number;
            };
        } | {
            FutureOption: {
                /**
                 * The contract as `NQZ26 C30750`: the future, the right and the strike,
                 * then a trading class where it differs from the root.
                 */
                contract: string;
            };
        } | {
            Crypto: {
                /** The pair as `BTC/USD`. */
                pair: string;
            };
        } | {
            Forex: {
                /** The pair as `EUR/USD`. */
                pair: string;
            };
        } | {
            Index: {
                /** The symbol with its `$`, `$SPX`. */
                symbol: string;
            };
        });
        /**
         * What a symbol IS, for both halves of the coverage map: which provider can
         * serve its bars, and which venue will trade it. Wider than
         * [`Self::ORDERABLE`], the classes an order routes as: an index trades
         * nothing itself and still has to be askable for.
         */
        InstrumentClass: (("Equity" | "Index" | "Future" | "Option" | "Crypto") | "FutureOption" | "Forex");
        /** What an item is and trades by, as `instrument` carries it. */
        InstrumentSpec: (components["schemas"]["Unclassed"] | components["schemas"]["Classed"]);
        /**
         * What an order of ours asked: the whole intent, or the kind alone on a place
         * refused before the gate.
         */
        Intent: (components["schemas"]["OrderIntent"] | {
            kind: components["schemas"]["OrderKind"];
        });
        /** What `draft/place`, `account/market` and a position's `close` and `reverse` answer, and an order door's repeat of an `intent_id`: the node, and the id the order goes out under. */
        IntentSent: {
            /** The id the order goes out under, whatever comes of it: one refused after the 202 reads at `orders/<intent_id>`, and a close that sends nothing frames `failed` there. A modify the venue replaces keeps the replaced order's, and a reverse's is its closing order's. */
            intent_id: string;
            /** The path of the node the verb acted on. */
            node: string;
            /** The `/ws/live` number of the last frame the verb sent, absent where it sent none: a frame at or past it covers the change. */
            seq?: number;
        };
        /**
         * A parkable verb's 202, as a schema: the verb's own answer when sent, else
         * [`Awaiting`]. Each half is serialized by its own builder.
         */
        IntentSentOrAwaiting: (components["schemas"]["IntentSent"] | components["schemas"]["Awaiting"]);
        Invariant: {
            /** Why it failed. */
            detail: (string | null);
            /** Which invariant: `determinism`, `prefix` or `ticks_then_close`. */
            name: string;
            /** Whether the run held it. */
            ok: boolean;
        };
        /** How a rule joins the next in `activate`: `And` both must hold, `Or` either. */
        Join: ("And" | "Or");
        /** Wire form: "tick" | {"quote": "bid"|"ask"|"mid"} (externally tagged). */
        Judge: ("tick" | {
            quote: components["schemas"]["QuoteSide"];
        });
        /** Wire form: "tick" | {"quote": "bid"|"ask"|"mid"} (externally tagged). */
        JudgeAsk: ("tick" | {
            quote: components["schemas"]["QuoteSide"];
        });
        /** A side as a line's label prints it ([`side_word`]). */
        LabelSide: ("BUY" | "SELL");
        /** The change source outran the socket, which lost what is unknown: the client rereads everything. */
        Lagged: {
            /** The kernel's change number when the loss was found. */
            seq: number;
            /** `lagged`. */
            type: "lagged";
        };
        /** A setup laid on a chain's expiry. */
        LaidPreset: {
            /** One of the Strategy finder's types. */
            finder: boolean;
            /** `directional`, `income`, `volatility`, `neutral` or `hedging`. */
            group: components["schemas"]["Group"];
            /** The setup's word, as the finder's `types` takes it where `finder` is `true`. */
            id: string;
            /**
             * The draft's legs; `null` for a setup holding shares and where the chain
             * lists no strike that far out.
             */
            legs: (components["schemas"]["Leg"][] | null);
            /** The setup as the Strategy builder names it. */
            name: string;
            /** The legs' signed mid. */
            net: (string | null);
            /** Why `legs` is `null`. */
            note: (string | null);
            /** The view it takes: `bullish`, `slightly_bullish`, `bearish`, `slightly_bearish`, `either_direction`, `range_bound` or `near_strike`. */
            outlook: components["schemas"]["Outlook"];
            /** At `net`; `null` unquoted. */
            payoff: (components["schemas"]["Payoff"] | null);
        };
        /** The presets laid on one chain read. */
        LaidPresets: {
            /** The expiry they are laid on, `yyyy-mm-dd`. */
            expiry: string;
            /** Which of the provider's feeds quoted the chain. */
            feed: (string | null);
            presets: components["schemas"]["LaidPreset"][];
            /** Who answered the chain. */
            provider: (string | null);
            /** The underlying's last trade the chain read states, what the strikes are laid around. */
            spot: string;
            /** The chain's underlying, bare (`SPX` for `$SPX.X`). */
            underlying: string;
            /** Listed strikes a width. */
            width: number;
        };
        /** A running turn's newest tool call. */
        LastCall: {
            /** When the call began, UTC seconds. */
            at_utc: number;
            /** The call's kind as the user would say it: `Reading`, `Editing`, `Searching`, `Running a command`, `Browsing`, `Thinking` or `Working`. */
            text: string;
        };
        /** The last link this run ended, every member `null` before one: what a client whose call dropped reads for its verdict. */
        LastLink: {
            /** The handles of the record it sealed. */
            accounts: (string[] | null);
            /** When it ended, an ISO 8601 UTC time. */
            at_utc: (string | null);
            /** Its refusal word, `cancelled` included, `null` when it linked. */
            err: (string | null);
            /** Whether it linked. */
            ok: (boolean | null);
            /** The vendor's own words when it gave some. */
            reason: (string | null);
            /** The record it linked. */
            record: (string | null);
            /** The ceremony verb, `venue/link`, `venue/oauth`, `venue/start` or `data/link`. */
            verb: (string | null);
        };
        /** Where a layer draws. */
        LayerSlot: ("behind" | "above" | "dock" | "main");
        /** One layout of a Desk's strip. */
        Layout: {
            /** Whether it is the one on screen: exactly one layout is. */
            active: boolean;
            /** The layout's number on the Desk. */
            id: number;
            /** The name the layout's tab shows. */
            name: string;
            /** The id of every pane the layout holds, its popup's included, in tree order. */
            panes: number[];
            /** The item of the layout's chart pane, `null` with none. */
            symbol: (string | null);
            /** The timeframe of the layout's chart pane, `null` with none. */
            timeframe: (string | null);
        };
        /** A new layout on a Desk, optionally shaped by `set_layout`'s preset and slot bindings. */
        LayoutAddition: {
            /** The layout's name; blank is 400, absent `Layout <id>`. */
            name: (string | null);
            /** Per-slot bindings (row-major indices into the preset). */
            panes?: (components["schemas"]["SetLayoutSlot"][] | null);
            /** The named grid preset to apply. */
            preset: (components["schemas"]["AgentLayoutPreset"] | null);
        };
        /** A copy of the active layout on a Desk. */
        LayoutCopy: {
            /** The new layout's name; blank is 400, absent `<the active name> copy`. */
            name: (string | null);
        };
        /** A layout on a Desk, named by its numeric id. */
        LayoutId: {
            /** The layout's numeric id. */
            id: number;
        };
        /** A desk's layouts in the strip order the window set. */
        LayoutOrdering: {
            /** Every layout's numeric id once, in the new order; else 400 and nothing moves. */
            ids: number[];
        };
        /** A layout on a Desk, renamed. */
        LayoutRenaming: {
            /** The layout's numeric id. */
            id: number;
            /** The layout's new name; blank is 400. */
            name: string;
        };
        /** A layout arranged: a preset and its slots. */
        LayoutReshape: {
            /** Optional slot to focus after the reshape. Omit to leave focus where it is. */
            active_slot: (number | null);
            /** Slot assignments. Each entry names a slot and what to show there. Unlisted slots keep (existing panes) or inherit (new panes) their binding. */
            panes?: components["schemas"]["SetLayoutSlot"][];
            /** The named preset to apply. */
            preset: components["schemas"]["AgentLayoutPreset"];
        };
        /** A Desk's layout in brief. */
        LayoutSummary: {
            /** How many panes it holds. */
            panes: number;
            /** The items its panes are bound to, each once, sorted. */
            symbols: string[];
        };
        /** A Desk's layouts in strip order. */
        Layouts: components["schemas"]["Layout"][];
        /** One leg of an [`OrderKind::Spread`]. */
        Leg: {
            effect?: (components["schemas"]["PositionIntentEffect"] | null);
            /** The leg's item, `kind:text` (`option:SPY261016P00500000`). */
            instrument: string;
            /** >= 1. */
            ratio: number;
            side: components["schemas"]["Side"];
        };
        /** One leg of an [`OrderKind::Spread`]. */
        LegAsk: {
            effect?: (components["schemas"]["PositionIntentEffect"] | null);
            /** The leg's item, `kind:text` (`option:SPY261016P00500000`). */
            instrument: string;
            /** >= 1. */
            ratio: number;
            side: components["schemas"]["Side"];
        };
        /**
         * One leg's figures as its quoted row carries them, the vendor's unless named
         * in `computed`.
         */
        LegGreeks: {
            /** The figures Taji's model gave. */
            computed: string[];
            /** The leg's OCC-21 compact id. */
            contract: string;
            /** Per share: the option's price change for a 1.00 move in the underlying. */
            delta: (string | null);
            /** Per share: delta's change for a 1.00 move in the underlying. */
            gamma: (string | null);
            /** Each figure the vendor's unless named in `computed` (Taji's model as on `get/chains` rows, spot the underlying's live last trade), `null` where neither gives it. */
            iv: (string | null);
            /** The leg's row's (`get/chains`); no net of it. */
            probability: (components["schemas"]["Probability"] | null);
            /** Per share, per 1.00 point of the rate in Taji's model. */
            rho: (string | null);
            /** The underlying's one-standard-deviation move to expiry, as a fraction of its price. */
            std_dev: (string | null);
            /** The leg's theoretical value per share. */
            theo: (string | null);
            /** Per share, per calendar day in Taji's model. */
            theta: (string | null);
            /** Per share, per 1.00 point of volatility in Taji's model. */
            vega: (string | null);
        };
        /**
         * A composite member: its part and its tranche (`None` on a one-tranche
         * composite, as [`LegState::tranche`]).
         */
        LegRef: {
            role: components["schemas"]["LegRole"];
            /** The index into the intent's declared tranches; `null` on a one-tranche composite. */
            tranche: (number | null);
        };
        /** A leg's part in its venue group. */
        LegRole: ("entry" | "take" | "stop");
        /**
         * A drawing condition's level at the forming bar: a line's price, a
         * channel's or a rectangle's bounds, or a vertical line's time with the
         * forming bar's open.
         */
        Level: (number | {
            /** The lower bound. */
            lower: number;
            /** The upper bound. */
            upper: number;
        } | {
            /** The line's time, a UTC second. */
            time: number;
        });
        /** What a describe read answers: the node in one line. */
        Line: {
            /** The node described in one line. */
            line: string;
        };
        /**
         * What one order line renders as.
         *
         * `Draft`, `Staged` and `Supervised` never reach a venue, so they have no
         * representation in the substrate's `OrderState` and the substrate is not
         * grown one. `position` — the sixth noun — is not here: it is not an order.
         */
        LineState: ("DRAFT" | "STAGED" | "PENDING" | "WORKING" | "SUPERVISED");
        LineStyle: ("solid" | "dashed" | "dotted");
        /** `GET /read/link`: what this device has linked. */
        Link: {
            accounts: components["schemas"]["Accounts"];
            data: components["schemas"]["Sources"];
            /** The device's data budget (`link/data/budget`), a decimal string, `null` until set. */
            data_budget: (string | null);
            last: components["schemas"]["LastLink"];
            linking: components["schemas"]["LinkInFlight"];
            /** The providers that do not link before the budget is set. */
            metered: string[];
            prefer: components["schemas"]["Prefer"];
            vault: components["schemas"]["Vault"];
            venues: components["schemas"]["Venues"];
        };
        /**
         * The price a linked price is offset from: a manual one, the order's base,
         * its trigger, the last print, the bid, the ask, the bid or ask on the
         * order's side, the mark, the average.
         */
        LinkBasis: ("manual" | "base" | "trigger" | "last" | "bid" | "ask" | "ask_bid" | "mark" | "average");
        /** The panel a form opens on: why link it, what Taji reads and never does, and what the user needs. */
        LinkBrief: {
            /** What the user needs to link it. */
            need: string;
            /** What Taji never does. */
            never: string;
            /** What Taji reads. */
            reads: string;
            /** Why to link it. */
            why: string;
        };
        /** What `link/venue/cancel` answers: the link in flight ended. */
        LinkCancelled: {
            /** The record the link in flight was for. */
            cancelled: string;
        };
        /** The environment a form links: the forms of one plugin with an `env` are one Paper/Live choice. */
        LinkEnv: ("paper" | "live");
        /** One typed value, posted under `name`. */
        LinkField: {
            /** Shown until the user types, and posted for a blank: never a secret's. */
            default: (string | null);
            /** A password the user keeps, never a value an agent can post; `secret` fields only. */
            held: boolean;
            /** A hint under the field, at most 200 characters. */
            help: (string | null);
            /** How the field is shown. */
            kind: components["schemas"]["FieldKind"];
            /** The field's caption, at most 40 characters. */
            label: string;
            /** The key it is posted under, a word. */
            name: string;
            /**
             * A step of the form that asks for it, optionally and aside: `text` fields only. Never sealed or carried,
             * and neither `type` nor the vault counts it.
             */
            on: (string | null);
        };
        /**
         * One link form the sheet draws: its plugin's declaration, and what the
         * kernel posts when it is pressed.
         */
        LinkForm: {
            /** The words on the button that links it (`Link paper`). */
            act: string;
            /** What the user does once it is linked. */
            after: (string | null);
            /** The page the flow's `after` opens for it. */
            after_open: (components["schemas"]["AfterOpen"] | null);
            /** The re-link off the sealed key, nothing typed. */
            again: (components["schemas"]["LinkPost"] | null);
            /** The panel before any field. */
            brief: components["schemas"]["LinkBrief"];
            /** The forms of one plugin with an `env` are one Paper/Live choice. */
            env: (components["schemas"]["LinkEnv"] | null);
            /** What the user types, in order. */
            fields: components["schemas"]["LinkField"][];
            /** `<id>` or `<id>-<word>`: what `taji ui --form` names. */
            form: string;
            /** The heading its title sits under (`Brokerages`). */
            group: string;
            /**
             * Its post only hands the sign-in to `taji-link`: the 200 is no verdict
             * (`link.last` is), and no kernel link waits to be cancelled.
             */
            handoff: boolean;
            /** A key of `refusals` to the seconds a link that failed so stays held. */
            holds: { [key: string]: number };
            /** How the form links. */
            kind: components["schemas"]["LinkKind"];
            /** The sentence under the title: what the user hands over and where it goes. */
            lede: string;
            /** What it asks once the vault is open: a form on a closed vault shows it as its step 2. */
            next: string;
            /**
             * The hosts its sign-in sends the browser to (the window may open them);
             * none for a form that types a key.
             */
            opens: string[];
            /** Whether the flow ends in a pairing step (`pair`). */
            pairs: boolean;
            /** While its sign-in waits, a box for the address the browser stopped on. */
            paste: boolean;
            /** The plugin whose manifest declares it. */
            plugin: string;
            /**
             * The link verb and fixed arguments it posts, its typed fields joined;
             * `null` where no seat links the form in this build.
             */
            post: (components["schemas"]["LinkPost"] | null);
            /**
             * The vault record `link.linking` and `link.last` name for it; none for
             * a pasted data key, whose answer is its verdict.
             */
            record: (string | null);
            /** The act's words for a sign-in to redo. */
            redo: (string | null);
            /** A refusal word (`unreachable`) to the sentence this form says for it. */
            refusals: { [key: string]: string };
            /** A sign-in that lapses: the sentence before its due time and "sign in again". */
            relink: (string | null);
            /**
             * Whether real money is at stake, in a sentence (`No real money: fills are
             * simulated.`).
             */
            risk: string;
            /** `[label, https URL]` each. */
            sources: string[][];
            /** The user's steps before the act, in order; the kernel adds `vault`, `type`, `sign_in` and `pair`. */
            steps: components["schemas"]["LinkStep"][];
            /** The form's name on the sheet (`Alpaca`). */
            title: string;
            /** The act's words while its link waits; absent, "Connecting". */
            waiting: (string | null);
        };
        /** The link in flight, every member `null` when idle. */
        LinkInFlight: {
            /** The record it links. */
            record: (string | null);
            /** When it began, an ISO 8601 UTC time. */
            since_utc: (string | null);
            /** The sign-in page the kernel opened, `null` for a probe and until the page is known. */
            url: (string | null);
            /** The ceremony verb, `venue/link`, `venue/oauth`, `venue/start` or `data/link`. */
            verb: (string | null);
        };
        /** `fields` the user types; `oauth` a sign-in in the browser after them; `start` nothing to type. */
        LinkKind: ("fields" | "oauth" | "start");
        /**
         * A link verb's route and the fixed arguments the typed fields join; a
         * field never overrides one.
         */
        LinkPost: {
            body: components["schemas"]["LinkPostBody"];
            /** The verb's path under `/verb/`, `link/venue/link`, `channels/link`, `voice/link` or `remote/link`. */
            route: string;
        };
        /**
         * The fixed arguments of a link verb's post: the members its route takes,
         * those a form sets present and the rest absent.
         */
        LinkPostBody: {
            /** `channels/link`: the channel's id. */
            channel?: (string | null);
            /** `link/venue/link`: `paper` or `live`. */
            env?: (string | null);
            /** `link/venue/link` on a Gateway's live form: `true`, the user's yes to a live link. */
            live?: (boolean | null);
            /** `link/plugin/oauth`: the plugin's id. */
            plugin?: (string | null);
            /** `link/data/link` and `voice/link`: the provider's id. */
            provider?: (string | null);
            /** `link/venue/link`, `link/venue/start` and `link/venue/oauth`: the venue's id. */
            venue?: (string | null);
        };
        /** One step of a form: a title, a sentence, the place it opens and the refusal words that land on it. */
        LinkStep: {
            /** Keys of the form's `refusals`. */
            fails: string[];
            /** The step's word, of `[a-z_]`, unique in the form. */
            id: string;
            /** An `https://` URL or one of [`OPEN_TARGETS`]. */
            open: (string | null);
            /** What the step tells the user, at most 400 characters. */
            say: string;
            /** The step's heading, at most 60 characters. */
            title: string;
            /** Seconds the step waits on someone else, at most [`MAX_WAIT_S`]; never on a form's first step. */
            wait_s: (number | null);
            /** Whether the user's own hand is required, never an agent's. */
            yours: boolean;
        };
        /** What a linked offset is counted in. */
        LinkUnit: ("value" | "percent" | "tick");
        /** A link ceremony's success on `link`, a frame of its own. */
        Linked: {
            /** `link`. */
            path: "link";
            /** The record the ceremony sealed, so links in flight together never answer each other's wait. */
            record: string;
            /** The change this frame is. */
            seq: number;
            /** `changed`. */
            type: "changed";
        };
        /** An account this device has linked. */
        LinkedAccount: {
            /** What the user reads the account as, renamed whenever they like; nothing routes by it. */
            alias: string;
            /** The capital allocated to seats on the row, summed, whole dollars as a decimal string. */
            allocated_usd: string;
            /** Whether the `agent` token's trading verbs that can send an order on the row wait for the user's approval (`link/accounts/<handle>/approvals`). */
            approvals: boolean;
            /** Whether the router may choose the row for an order that names no account (`link/accounts/<handle>/approve`). */
            approved: boolean;
            arm: components["schemas"]["ArmWord"];
            /** Whether `state` is `bound`. */
            bound: boolean;
            /** The venue's own word, `sim` for the in-process book. */
            brokerage: string;
            /** The classes the row's own bound adapter declares it trades, `equity`, `option`, `future`, `crypto`, `future_option`; empty on a row the root did not bring up. */
            classes: string[];
            /** The handle, `<venue>_<paper|live>_<last four>` lowercase (`taji_sim` for the in-process book), minted once at link; what `trading/<acct>/…` and a seat's gate name. */
            id: string;
            /** The venue's own word for the kind of account (`margin`, `futures`), empty where it has none. */
            kind: string;
            /** When the account was linked, an ISO 8601 UTC time. */
            linked_at: string;
            /** Whether it is a live account, not a paper one. */
            live: boolean;
            /** Why the row is not bound, one line (`connecting to <brokerage>`, `vault locked: unlock in Taji's window`, `no credential`, `bind: …; retries after <UTC second>`, `journal: <path> line <n>: <why>`, `reconcile: …`, `boot: …`); `null` when it is. */
            reason: (string | null);
            /** The vault record holding its credential, empty for the sim. */
            record: string;
            /** True on a bound row the root it replaces held while a carry reboot flies: its reads answer off its model, then its rendered book, and every other verb on it is 409 `settling`. */
            settling: boolean;
            state: components["schemas"]["AccountState"];
            /** The last four of the venue's own account number, which is all of it this device keeps. */
            tail: string;
        };
        /** A data source this device has linked, as `link.data` keys it by the provider's word. */
        LinkedSource: {
            /** Whether Taji reads its data (`data.<provider>`, `ui/settings/set`); off leaves its accounts linked and tradable. */
            enabled: boolean;
            /** Whether its sign-in was refused as spent, which only a new link repairs; `false` for a key. */
            expired: boolean;
            /** What the link buys: the provider's own tier word, else each class's access where its plan decides any, else `null`. */
            tier: (components["schemas"]["Tier"] | null);
        };
        /** A venue this device has linked, as the `link` node keys it by the venue's own word. */
        LinkedVenue: {
            /** Whether a refresh was refused as spent. */
            expired?: boolean;
            /** How it was linked: `key` (a pasted key pair) or `oauth` (a sign-in this device holds a refresh token for). */
            method: string;
            /** The venue's own word. */
            provider: string;
            /** The Unix second the sign-in dies, 7 days after the code exchange, `null` without a marker. */
            refresh_by_utc?: (number | null);
            /** True from a day before that, or once a refresh was refused as dead, when `taji-link <venue>` signs in again. */
            relink?: boolean;
            /** Whether a refresh this run answered a new refresh token. */
            rotated?: boolean;
            /** Whether each env's record is sealed. */
            sealed: components["schemas"]["Sealed"];
            /** Where its record is held, `vault` or `env`, `null` with none. */
            source: (string | null);
            /** The plan a key buys or what a sign-in serves, `null` until detected or probed. */
            tier: (components["schemas"]["Tier"] | null);
        };
        /** How every list shows; at least one member. */
        ListDisplay: {
            /** The figures each row shows after its symbol, kept in the standard order. */
            columns: (components["schemas"]["WatchColumn"][] | null);
            /** Whether the symbol's logo disc is shown. */
            logo: (boolean | null);
            /** What the symbol cell reads, `symbol` or `name`. */
            show: (components["schemas"]["SymbolDisplay"] | null);
        };
        /** A list by name: `create` makes it active, `pick` makes another list active, `delete` drops one not active (409 with a sentence the active one). */
        ListName: {
            /** The list's name, 1 to 128 characters. */
            name: string;
        };
        /** A list's new name: `rename` renames it, `copy` copies it under the name. */
        ListRename: {
            /** The list of that name (404 one there is not); absent, the active list. A copy of another list leaves the active list active. */
            list: (string | null);
            /** The name the list takes, 1 to 128 characters; `copy` makes the active list's copy active. */
            name: string;
        };
        /** One list's name and how many symbols it holds. */
        ListSummary: {
            /** The list's name. */
            name: string;
            /** Its symbol rows, sections not counted. */
            symbols: number;
        };
        /**
         * One watchlist row, its own key: an item, or a `###<name>`
         * section row. Held as `{"symbol": "<item>"}` or `{"symbol": "###<name>"}`.
         */
        Listed: {
            /** The item, `kind:key`, or `###<name>` for a section row. */
            symbol: string;
        };
        /** A row to unlist, from the active list. */
        Listing: {
            /** The item, `kind:key`, or `###<name>` a section row. */
            symbol: string;
        };
        /** A symbol's flag. */
        ListingFlag: {
            /** A colour, or `null` to unflag. */
            flag: (components["schemas"]["Flag"] | null);
            /** A symbol listed in any list (404 one not listed); a section row is 400. */
            symbol: string;
        };
        /**
         * Whether the feed is up, folded off `data/hub`: the worst state any upstream
         * is in, and the newest instant any of them delivered. Staleness is the
         * reader's subtraction, not a classification made here.
         */
        Liveness: {
            /** The newest wall second any upstream delivered, `null` for none. */
            last_tick_utc: (number | null);
            /** The worst state any upstream is in: `lapsed`, else `dialing`, else `live`, and `none` with no upstream. */
            state: components["schemas"]["FeedState"];
            upstreams: components["schemas"]["Fed"][];
        };
        /** The absolute lock after an unlock. */
        LockAfter: {
            /** `12` locks 12 hours after an unlock, `null` never; any other is 400 `hours`. */
            hours: (number | null);
        };
        /** One login's rate scopes. */
        LoginRateLimits: {
            /** Empty for a keyless source. */
            limits: components["schemas"]["RateLimit"][];
            /** A key's or app's last four, a gateway session's `host:port/client_id`, a futures venue user's name, or `process` for a scope every login shares. */
            login: string;
            /** The provider's wire word. */
            provider: string;
        };
        /**
         * The venue's own margin and liquidation state, decimal TEXT as [`Money`]'s.
         * A figure the venue did not send is `None`, never `"0"`.
         */
        Margin: {
            /** The venue's risk desk's last action on the account, its own word. */
            admin_action: (string | null);
            /** When the venue answered, Unix seconds. */
            asof_utc: number;
            /** Net liquidating value at which the venue liquidates the account. */
            auto_liq_level: (string | null);
            /** The venue's initial margin requirement (Tradovate's `initialMargin`); Schwab states none. */
            initial: (string | null);
            limits: (components["schemas"]["AutoLiq"] | null);
            /** Net liquidating value at which the venue allows closing trades only. */
            liq_only_level: (string | null);
            /** The account may only reduce positions. */
            liquidation_only: (boolean | null);
            /** The venue's maintenance margin requirement (Tradovate's `maintenanceMargin`, Schwab's `maintenanceRequirement`). */
            maintenance: (string | null);
            /** The margin the venue holds against open positions (Tradovate's `positionMargin`); Schwab states none. */
            position: (string | null);
            /** The venue's margin-in-use figure (Tradovate's `totalUsedMargin`, Schwab's `marginBalance`). */
            used: (string | null);
        };
        /**
         * The account's margin cushion against `cushion`, 0 to 100 percent. Its own
         * key, so a change rule missing its symbol never reads as one.
         */
        MarginRule: {
            /** What the account's margin cushion is compared with, 0 to 100. */
            cushion: number;
            join: components["schemas"]["Join"];
            predicate: components["schemas"]["Predicate"];
        };
        /**
         * The account's margin cushion against `cushion`, 0 to 100 percent. Its own
         * key, so a change rule missing its symbol never reads as one.
         */
        MarginRuleAsk: {
            /** What the account's margin cushion is compared with, 0 to 100. */
            cushion: number;
            join: components["schemas"]["Join"];
            predicate: components["schemas"]["Predicate"];
        };
        /** The `do` step a flow last passed. */
        Mark: {
            /** The flow's id, as `GET /read/flows` serves it. */
            flow: string;
            /** The step's id, or `null` for none. */
            step: (string | null);
        };
        /** How live a mark is. */
        MarkState: (("live" | "delayed" | "stale" | "disconnected") | "historical" | "not_connected");
        /**
         * A market order from the account: `qty` of `symbol` now, opening, adding to
         * or reducing a position.
         */
        MarketOrder: {
            /** A UUIDv7 the sender mints (RFC 9562 §5.7): the order goes out under it, and a repeat places nothing. Omitted, the kernel mints one. */
            intent_id: (string | null);
            /** The live-intent rule, per order: `true` acts on a live account, 409 `not_live` on a paper or sim one; absent or `null` is `false`, 409 `live_intent` on a live one. */
            live: (boolean | null);
            /** As [`OneClick`]'s. */
            one_click: (boolean | null);
            /** Shares or contracts. */
            qty: (string | number);
            side: components["schemas"]["SideWord"];
            /** An item as `draft/stage` takes it (`equity:AAPL`). */
            symbol: string;
        };
        /** One of the desk's things a question names. */
        Mention: {
            /** What the chip shows; not empty. */
            name: string;
            /** Its text, 32 KiB at most. */
            text: string;
            /** `taji://<tree path>`. */
            uri: string;
        };
        /** A Desk's own record, its `desk.json`. */
        Meta: {
            /** The risk the Desk may take, dollars as a decimal string. */
            capital_allocation: string;
            /** When the Desk was made, UTC seconds. */
            created_at: number;
            /** The Desk's id. */
            id: string;
            /** Its last genuine activity, UTC seconds. */
            last_active: number;
            /** The name the user gave it, `null` until one is given. */
            name: (string | null);
            /** The registered columns drawn on its panes; absent with none. */
            series?: components["schemas"]["SeriesRecord"][];
            /** The Desk's Symbol notes, newest edit first; absent with none. */
            symbol_notes?: components["schemas"]["SymbolNote"][];
            /** The alerts it holds, fired ones included, as the file keeps them; absent with none. */
            watches?: components["schemas"]["Watch"][];
            /** The active watchlist's rows; absent with none. */
            watchlist?: components["schemas"]["Listed"][];
            /** The watchlist's other lists and how every list shows; absent at the defaults. */
            watchlists?: components["schemas"]["Watchlists"];
        };
        /** An HTTP method of the wire's routes. */
        Method: ("GET" | "POST");
        /**
         * The venue's own money on an account, verbatim: decimal TEXT as it was sent,
         * never parsed and never summed. Nothing here is derived, so nothing here can
         * disagree with the venue about what a figure means.
         *
         * Only `equity` is required, because it is the one figure every venue in scope
         * reports. A venue that does not publish the others answers `None` rather than
         * an empty string or a locally derived stand-in.
         */
        Money: {
            /** When the venue answered, Unix seconds. */
            asof_utc: number;
            /** The venue's general buying power; the route weighs an order against it unless a narrower figure below applies. */
            buying_power: (string | null);
            /** The venue's cash balance. */
            cash: (string | null);
            /** The account's net liquidating value, the one figure every venue states. */
            equity: string;
            /** The venue's maintenance margin requirement across the account. */
            maintenance_margin: (string | null);
            /** The key-and-secret venue's alone; the route weighs crypto against it, falling back to `buying_power`. */
            non_marginable_buying_power: (string | null);
            /** The key-and-secret venue's alone; the route weighs an option against it, falling back to `buying_power`. */
            options_buying_power: (string | null);
            /** The venue's approval level for options, such as `AccountDetail.OptionApprovalLevel` or an `option_level` digit, off the account listing at bind; the route refuses an option on `no options level` and `options level under spreads`. */
            options_level: (string | null);
            /** The key-and-secret venue's alone. */
            regt_buying_power: (string | null);
            /** The venue's own flag beside its money: the account may sell short, `false` on a cash account, which the route weighs as `shorting disabled`. */
            shorting_enabled: (boolean | null);
        };
        /**
         * Where a candidate's centre strike sits: `atm` the strike nearest spot, else
         * `itm` or `otm` as its first option leg's right reads there.
         */
        Moneyness: ("otm" | "atm" | "itm");
        /**
         * Does the venue hold a bracket/OCO construct of its own? Independent of
         * whether it will hold a standalone resting stop — collapsing the two
         * silently supervises a stop the broker would have held.
         */
        NativeBracket: (("BracketNative" | "None" | "NotApplicable" | "Unverified") | "PairOnPosition");
        /** Whether the step an agent is doing on a flow waits on the user's own hand. */
        Need: {
            /** The flow's id, as `GET /read/flows` serves it. */
            flow: string;
            /** `true` while the step waits on the user; `false` clears it. */
            need: boolean;
        };
        /**
         * Σ sign·ratio·figure over the legs (a buy +, a sell −), `None` where any
         * leg's figure is.
         */
        NetGreeks: {
            /** The legs' net delta per share. */
            delta: (string | null);
            /** The legs' net gamma per share. */
            gamma: (string | null);
            /** The legs' net rho per share. */
            rho: (string | null);
            /** The legs' net theta per share. */
            theta: (string | null);
            /** The legs' net vega per share. */
            vega: (string | null);
        };
        /**
         * A spread's net price: a credit it receives or a debit it pays, each a
         * positive amount, or even.
         */
        NetPrice: ("Even" | {
            /** The amount received, > 0. */
            Credit: string;
        } | {
            /** The amount paid, > 0. */
            Debit: string;
        });
        /**
         * A spread's net price: a credit it receives or a debit it pays, each a
         * positive amount, or even.
         */
        NetPriceAsk: ("Even" | {
            /** The amount received, > 0. */
            Credit: (string | number);
        } | {
            /** The amount paid, > 0. */
            Debit: (string | number);
        });
        /** A spread's prices: its net, and no pairs. */
        NetPrices: {
            /** The combo's net price, signed; `null` while the draft has none. */
            entry: (string | null);
            /** Always empty. */
            pairs: components["schemas"]["PairFigures"][];
        };
        /** A leg set's net market, per combo: each buy leg adds its bid and ask, each sell leg takes its ask from the bid and its bid from the ask. Negative is a credit. */
        NetQuote: {
            /** The net the legs can be bought at. */
            ask: string;
            /** The net the legs can be sold at. */
            bid: string;
            /** Halfway between `bid` and `ask`. */
            mid: string;
            /** The oldest of the legs' quote times. */
            ts: string;
        };
        /** A drawing added to a chart pane. */
        NewAnnotation: {
            /** Optional short caption shown next to the annotation (e.g. "resistance"). Trade-plan levels MUST be labeled with which level they are — "entry", "stop", "T1", "T2" — and colored semantically (stop red, entry amber/orange, targets green) so the plan reads off the chart at a glance. Omit for no label. */
            label?: (string | null);
            /** The numeric id of the chart pane to draw on, as learned from the chart read model. This selects which pane (and thus which symbol's chart) the annotation is added to. */
            pane_id?: number;
            /** The shape to draw and its anchor geometry. Pick `horizontal` (one price level), `trendline` (a segment between two time/price points), or `rectangle` (a box between two corners). */
            primitive: components["schemas"]["AnnotationPrimitive"];
            /** How widely the annotation is shared — `desk` (default; this desk's panes), `global`, or a single `pane`. */
            scope: components["schemas"]["AnnotationScope"];
            /** How the annotation looks: color, opacity, line thickness, and dash pattern. */
            style: components["schemas"]["AgentStyle"];
        };
        /** A catalog indicator bound to a chart pane. */
        NewIndicator: {
            /** The indicator's catalog definition, `name` or `name@version` (e.g. `macd`, `macd@1`). `name` binds the current version. */
            definition: string;
            /** The numeric id of the chart pane to add the indicator to, as learned from the chart read model. */
            pane_id?: number;
            /** The indicator's parameters as a JSON object (e.g. {"period": 20}). Must satisfy the indicator's parameter schema; a violation is rejected with a structured `invalid_params` error naming the offending field. */
            params: unknown;
        };
        /** What `layouts/add` and `layouts/copy` answer: the layout opened. */
        NewLayout: {
            /** The new layout's number. */
            id: number;
            /** The path of the Desk's layouts. */
            node: string;
        };
        /** A row to list. */
        NewListing: {
            /** The row index it goes at; absent, the list's end. */
            at: (number | null);
            /** The list of that name (404 one there is not); absent, the active list. */
            list: (string | null);
            /** The item, `kind:key` (`equity:AAPL`; bare text is 400, naming `equity:<it>`), or `###<name>` a section row kept as written. */
            symbol: string;
        };
        /** What `notes/add` answers: the Desk's notes, counted. */
        NewNote: {
            /** How many notes the Desk holds now. */
            count: number;
            /** The path of the Desk's notes. */
            node: string;
        };
        /** A pane added beside an anchor pane. */
        NewPane: {
            /** The numeric id of the EXISTING pane the new pane is placed against, as the layout read gives it. Omit for the focused pane. */
            anchor_pane_id: (number | null);
            /** What the new pane shows; omitted = `chart`. */
            kind: (components["schemas"]["AgentPaneKind"] | null);
            /** Placement against the anchor; omitted = `right`. */
            position: (components["schemas"]["AgentPanePosition"] | null);
            /** A chart pane's item, `kind:text`: e.g. `equity:AAPL`, `index:SPX`, `continuous:@MNQ`, `option:AAPL261218C00300000`, or a spread of 2-4 legs, `spread:buy:1:<OCC>,sell:1:<OCC>`; omitted, the focused chart's (with none, the desk's last). */
            symbol: (string | null);
            /** A chart pane's timeframe, as `set_timeframe` takes it (`5m`, `3h`, `D`); omitted, the focused chart's (with none, the desk's last). */
            timeframe: string;
            /** Optional frozen historical window — makes the new pane a static evidence exhibit of [start_utc, end_utc]. Omit for an ordinary live pane. */
            window?: (components["schemas"]["AgentWindow"] | null);
        };
        /** What `series/add` answers: the binding made. */
        NewSeriesBinding: {
            /** How many of the pane's bars the series has a value at. */
            aligned: number;
            /** The new binding's id, a UUID. */
            id: string;
            /** The indicator node it reads its values at. */
            node: string;
        };
        /** A sound to keep. */
        NewSound: {
            /** The file's bytes in base64, 1 MiB at most. */
            base64: string;
            /** The picked file's own name, read for its kind alone (`.wav`, `.mp3`, `.ogg`). */
            file: string;
            /** 1 to 40 characters; stored as its lowercased slug, a name already held replaced. */
            name: string;
        };
        /** What `symbol_notes/add` answers: the new note. */
        NewSymbolNote: {
            /** The new note's id. */
            id: string;
            /** The path of the notes it joined. */
            node: string;
        };
        /** What `watches/add` answers: the watch made, and what its feed and level say now. */
        NewWatch: {
            /** The new watch's id, a UUID. */
            id: string;
            /** A drawing or indicator condition's level at the bar now, `null` before one is read. */
            level: (components["schemas"]["Level"] | null);
            /** The path of the watch. */
            node: string;
            /** Why no provider streams it, `null` while one does. */
            refused: (string | null);
            /** The provider word streaming its symbol, `null` while none does. */
            source: (string | null);
            /** Why a move, a drawing or an indicator cannot be judged yet, `null` when it can. */
            waiting: (string | null);
        };
        /** What a read of any node answers: its body, whose type that node's own route declares. */
        Node: unknown;
        /** An order a cancel did not end, and why. */
        NotCancelled: {
            /** The order's id. */
            id: string;
            /** Why the cancel did not end it: the venue's or the book's words. */
            reason: string;
        };
        /**
         * One note left on a Desk, by whoever left it: an external agent through
         * `desk/<id>/notes/add`, or a client that named itself something else.
         */
        Note: {
            /** When it was written, UTC seconds. */
            at_utc: number;
            /**
             * Who wrote it — the MCP client's own name (`claude-code`), or `wire` for
             * a caller that named nobody.
             */
            author: string;
            /** The note verbatim. */
            text: string;
        };
        /** What was written on a Desk, oldest first. */
        Notes: components["schemas"]["Note"][];
        /** The body of a verb that takes no member: `{}` or none. */
        Nothing: Record<string, never>;
        /**
         * Who hears a fire: the window's toast and sound (`sound_secs` how long it
         * plays, 0 once), only inside `schedule`.
         */
        Notify: {
            schedule: components["schemas"]["Schedule"];
            /** Whether the window plays a sound on a fire. */
            sound: boolean;
            /** How long the sound plays, in seconds: 0 (once), 3, 5, 10, 30 or 60. */
            sound_secs: number;
            /** Whether the window shows a toast on a fire. */
            toast: boolean;
        };
        /**
         * The members of an alert's notification a body names; an `add` takes the
         * default for the rest, an `edit` the watch's own.
         */
        NotifyKeys: {
            /** `24/7` (the default), `weekdays`, `working` (Mo-Fr 09:00-18:00) or `{days, from, to}`: `days` some of `mo`..`su`, `from` and `to` `HH:MM` in the display timezone. A fire outside it still fires, notes and logs, `muted`. */
            schedule?: (components["schemas"]["Schedule"] | null);
            /** Play the sound; default `true`. */
            sound?: (boolean | null);
            /** How long the sound plays: `0` once (the default), else `3`, `5`, `10`, `30` or `60`. */
            sound_secs?: (number | null);
            /** Show the window's toast; default `true`. */
            toast?: (boolean | null);
        };
        /** A `get`'s answer from a product that answers JSON. */
        NumberedAnswered: {
            /** The read's body, as `GET /get/<product>` answers it. */
            body: unknown;
            /** The client's id for the `get`. */
            id: string;
            /** This socket's count of the frames it sent before this one: `hello` 0, then one more a frame. */
            seq: number;
            /** `json`. */
            type: "json";
        };
        /** An indicators stream's binding gone, or about to be resent whole: no row held for it stays. */
        NumberedDropped: {
            /** The binding's object id. */
            binding: string;
            /** The client's id for the stream. */
            id: string;
            /** This socket's count of the frames it sent before this one: `hello` 0, then one more a frame. */
            seq: number;
            /** `dropped`. */
            type: "dropped";
        };
        /** `/ws/market`'s, `/ws/agent`'s and `/ws/voice`'s first frame, once the token is let in, `seq` 0. */
        NumberedGreeting: {
            /** This socket's count of the frames it sent before this one: `hello` 0, then one more a frame. */
            seq: number;
            /** `hello`. */
            type: "hello";
        };
        /** A refusal: of a subscription, which ends, or of a `get`. */
        NumberedRefused: {
            /** The refusal's body, as the HTTP read answers it. */
            error: components["schemas"]["Refusal"];
            /** The client's id for the subscription or `get`. */
            id: string;
            /** This socket's count of the frames it sent before this one: `hello` 0, then one more a frame. */
            seq: number;
            /** The HTTP status the read answers it with. */
            status: number;
            /** `error`. */
            type: "error";
        };
        /** A subscription's or a `get`'s rows, as Arrow IPC after the header; a view's in `rows`, with none. */
        NumberedRows: {
            /** An indicators stream's: the binding's object id; the frame's rows replace every row held for it at or after their first `start_dt`. Else absent. */
            binding?: string;
            /** A `get`'s: the Arrow page's `cursor` metadata, `null` where it has none; absent on a stream's. */
            cursor?: (string | null);
            /** A styled stream's live rows: the row they replace from, at which the client truncates, then appends them (none: truncate only). Else absent. */
            from?: number;
            /** A bars or tick stream's: `true` history, oldest first in frames of at most 4,096 rows, merged by bucket (a styled stream's the whole series, in place of the client's rows); `false` live rows. Else absent. */
            history?: boolean;
            /** The client's id for the subscription or `get`. */
            id: string;
            /** `true` on a load's first frame, whether its first or one afresh (a relink, a reload, a joiner's greet): it replaces whatever rows the client held. Else absent. */
            load?: boolean;
            /** A view stream's rows: first every row, then only those a mark or an account change touched, the latest per row id. Else absent. */
            rows?: components["schemas"]["ViewRow"][];
            /** This socket's count of the frames it sent before this one: `hello` 0, then one more a frame. */
            seq: number;
            /** `rows`. */
            type: "rows";
            /** A view stream's view, `positions`; else absent. */
            view?: string;
        };
        /** A subscription's source and liveness as they stand: a bars stream's whenever one of them changes, a tick stream's per symbol. */
        NumberedStatus: {
            /** `true` off a venue fetch; `null` off the store, which does not say, and until a load stamps it. */
            adjusted: (boolean | null);
            /** The refusal's `ReadError` tag (`not_served`, `not_listed`, `fetch_first`, …); `null` while none. */
            code: (string | null);
            /** How many seconds late a `delayed` feed's rows arrive; `null` unless `delayed`. */
            delay_s: (number | null);
            /** A bars stream's: the rate limits the series spends, every login's of each provider that answered it; absent on a tick stream's. */
            draws?: components["schemas"]["Draw"][];
            /** A refused load's, a refused symbol's or a lapsed upstream's reason, the hub's words; `null` while none. */
            error: (string | null);
            /** The `[from_utc, to_utc)` spans inside the history no source vouches for, each asked to fill; absent when none. */
            gaps?: [number, number][];
            /** The client's id for the subscription. */
            id: string;
            /** When the last load or live bar arrived, a UTC second; `null` before one. */
            last_tick_utc: (number | null);
            /** `live`, `delayed`, `stale`, `disconnected` (a lapsed upstream, a source shut for its hours, a dead pipeline), `historical` or `not_connected`. */
            liveness: string;
            /** A spread's tick status: whether its provider streams it as one instrument; else absent. */
            native?: boolean;
            /** `none` once a read before the first row found nothing (a client stops asking), `refused` once one was refused; absent while older bars may exist. */
            older?: string;
            /** The hub's words for the refused older read; absent but with `older` `refused`. */
            older_error?: string;
            /** `true` while a daily equity bar's forming day carries no vendor day bar (its volume the regular-session minutes summed); absent otherwise. */
            partial?: boolean;
            /** A bars stream's: the ask's `provider` pin, `null` with none; absent on a tick stream's. */
            pin?: (string | null);
            /** The close of the trading day before the newest bar's (a tick stream's: its symbol's `get/quotes` `prev_close`) exactly as the vendor serves it; `null` on D, W and M bars, until read and where none is served. */
            prev_close: (string | null);
            /** The provider of the newest rows (a bars history's load until a live upstream delivers, then that upstream's), `store` off the store, `failed` where refused, a row could not be carried or the pipeline died; `null` until a load says. */
            provider: (string | null);
            /** A bars stream's: every provider reading the class's bars, those serving the item first in the hub's order, then the rest; absent on a tick stream's. */
            providers?: components["schemas"]["ProviderCandidate"][];
            /** Which provider answers each stretch of a composed history, as `get/bars`' `segments`; absent when one series answers. */
            segments?: components["schemas"]["Segment"][];
            /** This socket's count of the frames it sent before this one: `hello` 0, then one more a frame. */
            seq: number;
            /** The session word the loaded bars cover, from what the load did; `null` until a load stamps it. */
            session: (string | null);
            /** The item it is of, `kind:text`. */
            symbol: string;
            /** `status`. */
            type: "status";
        };
        /** A drawing or an indicator deleted. */
        ObjectDeletion: {
            /** The id of the object to remove, as learned from the chart read model. Must be a live object. */
            id: string;
            /** The numeric id of the chart pane the object lives on, as learned from the chart read model. This selects which pane (and thus which annotation set / indicator state) the deletion is resolved against. */
            pane_id?: number;
        };
        /**
         * What a fill of one member of an exit pair does to the other: cancels it,
         * or cuts it by the filled qty; "block" routes one member at a time, so the
         * pair never fills twice.
         */
        OcaMode: ("cancel_with_block" | "reduce_with_block" | "reduce_non_block");
        /** One plugin a registry offers. */
        Offer: {
            /** The lines the installed one does not hold: every line with none, or from another publisher. */
            added: string[];
            /** `hex(sha256(<lines as a JSON array> + "\n" + <the artifact's sha256>))`, the consent `plugins/install` takes. */
            digest: string;
            /** The plugin's id, which `plugins/install` takes. */
            id: string;
            /** The installed record of it; `null` if none. */
            installed: (components["schemas"]["Installation"] | null);
            /** Its manifest's `[[ui.layers]]`, each with its readiness, as a `GET /read/plugins` row's. */
            layers: components["schemas"]["PluginLayer"][];
            /**
             * What installing it lets it do, one sentence each: its manifest's own
             * words only after "it says:", a line naming the installed version or
             * publisher first where one is installed.
             */
            lines: string[];
            /** Its manifest's name. */
            name: string;
            /** Its manifest's `[[ui.panes]]` labels. */
            panes: string[];
            /** The publisher its index entry names. */
            publisher: string;
            /** What `plugins/install` would refuse it with; `null` if nothing. */
            refused: (components["schemas"]["OfferRefusal"] | null);
            /** Its manifest's `[[ui.panes]]`, each with its readiness; absent with none. */
            ui?: {
                panes: components["schemas"]["PluginPane"][];
            };
            /** The version its index entry offers. */
            version: string;
        };
        /** What `plugins/install` refuses an offer with. */
        OfferRefusal: {
            /** A code (`^[a-z_]+$`). */
            error: string;
            /** The words that say what to change. */
            reason: string;
        };
        /** What the vendor's own spec offers for a provider and class. */
        OfferedData: {
            /** The day it was read. */
            as_of: string;
            /** Products asked for a span. */
            history: string[];
            /** Products streamed. */
            live: string[];
            /** History asks beyond the product rows, as the word that would ask them (an order constraint or `bars session=24h`). */
            more: string[];
            /** Why the vendor's other data is not offered. */
            note: (string | null);
            /** Products answered live on request, not streamed. */
            realtime: string[];
            /** The vendor spec that says so. */
            source: string;
        };
        /** What the vendor's own spec offers a venue to order in a class. */
        OfferedOrders: {
            /** The day it was read. */
            as_of: string;
            /** The order constraint words it offers. */
            constraints: string[];
            /** Whether it offers fractional share quantities. */
            fractional: boolean;
            /** The order words it offers, as `VenueCoverage.order_kinds` says them. */
            kinds: string[];
            /** Whether it offers dollar-sized orders. */
            notional: boolean;
            /** The sessions it offers, as `VenueCoverage.sessions` says them. */
            sessions: string[];
            /** `null` where unverified. */
            short: (boolean | null);
            /** The vendor spec that says so. */
            source: string;
            /** The time-in-force words it offers, as `VenueCoverage.tif` says them. */
            tifs: string[];
        };
        /** The plugins a registry offers, one per entry of its signed index. */
        Offers: components["schemas"]["Offer"][];
        /**
         * A peg's offset. Its own type beside [`Trail`]: a trail and an offset are
         * different facts.
         */
        Offset: ({
            /** A price amount. */
            Amount: string;
        } | {
            /** A percent of the price, `2` for 2 %. */
            Percent: string;
        });
        /**
         * A peg's offset. Its own type beside [`Trail`]: a trail and an offset are
         * different facts.
         */
        OffsetAsk: ({
            /** A price amount. */
            Amount: (string | number);
        } | {
            /** A percent of the price, `2` for 2 %. */
            Percent: (string | number);
        });
        /**
         * Another symbol's stream a stop is judged on; `Tranche.stop` is then in
         * `symbol`'s points and the direction is `predicate`'s, never derived.
         */
        On: {
            judge: components["schemas"]["Judge"];
            predicate: components["schemas"]["OnPredicate"];
            /** The item as a read spells it, `equity:AAPL`. */
            symbol: string;
        };
        /** A stop judged on another symbol's stream, in its points, held by Taji alone. */
        OnLevel: {
            /** The stop at or over this price. */
            ge: (string | number | null);
            /** What is judged: `tick` (absent) or a quote's side. */
            judge: (components["schemas"]["JudgeAsk"] | null);
            /** The stop at or under this price; exactly one of `le` and `ge`, above zero. */
            le: (string | number | null);
            /** The item judged (`index:SPX`). */
            on: string;
        };
        /** How the judged price is compared with the level: `le` reaches it at or below, `ge` at or above. */
        OnPredicate: ("le" | "ge");
        /** The body of a trading verb that takes nothing of its own. */
        OneClick: {
            /** `true`: the user was shown no confirmation (One-click trading), refused 409 `one_click_off` before the verb while the setting is off; absent or `false` a confirmed send. */
            one_click: (boolean | null);
        };
        /** A step's place to open, as the sheet's button. */
        Open: {
            /** "Open System Settings", "Open Messages" or "Open <host>". */
            label: string;
            /** An `https://` URL or one of the kernel's places (`taji_plugin::OPEN_TARGETS`). */
            to: string;
        };
        /** The step of a flow whose `open` target is opened. */
        Opening: {
            /** The flow's id, as `GET /read/flows` serves it. */
            flow: string;
            /** The step's id, which must carry an `open`, or `after` for the flow's `after_open`. */
            step: string;
        };
        /**
         * One side of an indicator condition: a number, the spot, or an indicator's
         * plot, its name pinned at add ([`Plot`]).
         */
        Operand: (number | components["schemas"]["Spot"] | {
            indicator: components["schemas"]["Plot"];
        });
        /**
         * One side of an indicator condition: a number, the spot, or an indicator's
         * plot, its name pinned at add ([`Plot`]).
         */
        OperandAsk: (number | components["schemas"]["Spot"] | {
            indicator: components["schemas"]["PlotAsk"];
        });
        /** One of a chat's options set. */
        OptionPick: {
            /** The option's id among the chat's `config`. */
            id: string;
            /** The chat's id. */
            session: string;
            /** One its options hold, or a boolean for a boolean option. */
            value: components["schemas"]["OptionValue"];
        };
        /**
         * What an option gives its holder: a `Call` the right to buy the underlying
         * at the strike, a `Put` the right to sell it.
         */
        OptionRight: ("Call" | "Put");
        /** A chat option's value: a boolean option's, or one of a select option's values. */
        OptionValue: (boolean | string);
        /**
         * One row of an account's `orders`: an order of ours, one Taji holds until
         * its `activate` rule passes, or one the venue holds that Taji did not place.
         */
        Order: (components["schemas"]["PlacedOrder"] | components["schemas"]["HeldOrder"] | components["schemas"]["VenueOrder"]);
        /**
         * The orders an adapter's `place_order` sends for one class without
         * `Unsupported` today — nothing wider. Empty is "sends none", the default of
         * a declaration that names none.
         */
        OrderCoverage: {
            /** The `intent::Constraints` fields the adapter sends; empty sends none. */
            constraints: components["schemas"]["ConstraintWord"][];
            /** Fractional share quantities. */
            fractional: boolean;
            kinds: components["schemas"]["OrderWord"][];
            /** Dollar-sized orders. */
            notional: boolean;
            /** The sessions an order may be sent to execute in. */
            sessions: components["schemas"]["SessionSet"];
            /** Whether this credential may open a short. */
            short: components["schemas"]["Tri"];
            tifs: components["schemas"]["TifWord"][];
        };
        /**
         * End-to-end order intent: the ONLY shape any order source may submit.
         * `intent_id` is the idempotency key mapped to broker-side dedupe keys
         * (a brokerage's `ref_id` or `client_order_id`) by adapters.
         */
        OrderIntent: {
            /** Broker account number (opaque). */
            account: string;
            /**
             * The underlying's price a hedged option order ([`OrderKind::hedged`])
             * is gated at: the hedge bounded at delta 1. Required on a hedged order,
             * absent on every other.
             */
            hedge_ref?: (components["schemas"]["HedgeRef"] | null);
            /**
             * UUIDv7 — construct with `Uuid::now_v7()` at every construction site
             * (monotonic-ish, sortable by creation time; NOT `Uuid::new_v4()`).
             */
            intent_id: string;
            kind: components["schemas"]["OrderKind"];
            /**
             * Reference price for the risk gate's notional math. REQUIRED: the
             * gate never prices from a feed, so a symbol with no feed cannot skip
             * the cap. An option's, one contract or a spread, is per share; the
             * gate applies the multiplier.
             */
            ref_price: string;
            /**
             * As-of instant of `ref_price`. The stadium risk gate loud-fails when
             * `now - ref_price_asof > max_ref_price_age` (the staleness rule,
             * unimplementable without this field). Set at every construction site to
             * the quote/snapshot instant the price came from.
             */
            ref_price_asof: string;
            source: components["schemas"]["OrderSource"];
        };
        /**
         * Deliberately exhaustive, same rationale as `OrderSource`. Two shapes: one
         * instrument with an optional entry and its exits, or a net-priced spread.
         * The order's word ([`OrderKind::word`]) is derived from the shape, never
         * stored.
         *
         * `deny_unknown_fields` here closes a gap `OrderIntent`'s own
         * `deny_unknown_fields` does NOT cover: the outer attribute only guards
         * `OrderIntent`'s top-level keys, not the fields nested inside whichever
         * `OrderKind` variant `kind` deserializes into. `OrderIntent` is journal-
         * bound (persisted to stadium's event-sourced journal), so a corrupted or
         * partially-renamed row must loud-fail here too, not silently drop a field.
         */
        OrderKind: ({
            Order: {
                /** A reprice walk on a working limit entry. */
                chase?: (components["schemas"]["Chase"] | null);
                constraints?: (components["schemas"]["Constraints"] | null);
                /**
                 * `None` = the venue infers it; `Open` on a `Sell` is a short, `Close`
                 * on a `Buy` a cover.
                 */
                effect?: (components["schemas"]["PositionIntentEffect"] | null);
                /** `None`: an exit pair over a held position (an OCO). */
                entry?: (components["schemas"]["Exec"] | null);
                /**
                 * One tranche is a bracket (or an OTO without a take), several a
                 * multibracket; each exits its own `qty` on the closing side.
                 */
                exits?: components["schemas"]["Tranche"][];
                instrument: components["schemas"]["Instrument"];
                /** Dollars instead of shares, an equity or a pair with no exits. */
                notional?: (string | null);
                /** Shares or contracts; 0 beside `notional`. */
                qty: string;
                /** Off `regular`, a limit only, on an equity or an option. */
                session?: components["schemas"]["EquitySession"];
                /** The entry's; with no entry the exits' (the side that closes). */
                side: components["schemas"]["Side"];
                tif: components["schemas"]["Tif"];
            };
        } | {
            Spread: {
                /** A reprice walk on the net. */
                chase?: (components["schemas"]["Chase"] | null);
                constraints?: (components["schemas"]["Constraints"] | null);
                /**
                 * Tranches Taji supervises on the net from the entry's first fill
                 * (`fill::Model::SpreadStop`), closing with the reversed spread at
                 * its natural. `take` and `stop.price` are positive amounts in the
                 * entry's word: a credit's stop above it and take below, a debit's
                 * the other way.
                 */
                exits?: components["schemas"]["Tranche"][];
                legs: components["schemas"]["Leg"][];
                /** The spread's price as a net credit or debit. */
                net: components["schemas"]["NetPrice"];
                /** Combos. */
                qty: string;
                /**
                 * `extended` is the venue's curb session and `24h` is curb plus the
                 * night; a limit only.
                 */
                session?: components["schemas"]["EquitySession"];
                tif: components["schemas"]["Tif"];
            };
        });
        /**
         * Deliberately exhaustive, same rationale as `OrderSource`. Two shapes: one
         * instrument with an optional entry and its exits, or a net-priced spread.
         * The order's word ([`OrderKind::word`]) is derived from the shape, never
         * stored.
         *
         * `deny_unknown_fields` here closes a gap `OrderIntent`'s own
         * `deny_unknown_fields` does NOT cover: the outer attribute only guards
         * `OrderIntent`'s top-level keys, not the fields nested inside whichever
         * `OrderKind` variant `kind` deserializes into. `OrderIntent` is journal-
         * bound (persisted to stadium's event-sourced journal), so a corrupted or
         * partially-renamed row must loud-fail here too, not silently drop a field.
         */
        OrderKindAsk: ({
            Order: {
                /** A reprice walk on a working limit entry. */
                chase?: (components["schemas"]["ChaseAsk"] | null);
                constraints?: (components["schemas"]["ConstraintsAsk"] | null);
                /**
                 * `None` = the venue infers it; `Open` on a `Sell` is a short, `Close`
                 * on a `Buy` a cover.
                 */
                effect?: (components["schemas"]["PositionIntentEffect"] | null);
                /** `None`: an exit pair over a held position (an OCO). */
                entry?: (components["schemas"]["ExecAsk"] | null);
                /**
                 * One tranche is a bracket (or an OTO without a take), several a
                 * multibracket; each exits its own `qty` on the closing side.
                 */
                exits?: components["schemas"]["TrancheAsk"][];
                instrument: components["schemas"]["InstrumentAsk"];
                /** Dollars instead of shares, an equity or a pair with no exits. */
                notional?: (string | number | null);
                /** Shares or contracts; 0 beside `notional`. */
                qty: (string | number);
                /** Off `regular`, a limit only, on an equity or an option. */
                session?: components["schemas"]["EquitySession"];
                /** The entry's; with no entry the exits' (the side that closes). */
                side: components["schemas"]["Side"];
                tif: components["schemas"]["TifAsk"];
            };
        } | {
            Spread: {
                /** A reprice walk on the net. */
                chase?: (components["schemas"]["ChaseAsk"] | null);
                constraints?: (components["schemas"]["ConstraintsAsk"] | null);
                /**
                 * Tranches Taji supervises on the net from the entry's first fill
                 * (`fill::Model::SpreadStop`), closing with the reversed spread at
                 * its natural. `take` and `stop.price` are positive amounts in the
                 * entry's word: a credit's stop above it and take below, a debit's
                 * the other way.
                 */
                exits?: components["schemas"]["TrancheAsk"][];
                legs: components["schemas"]["LegAsk"][];
                /** The spread's price as a net credit or debit. */
                net: components["schemas"]["NetPriceAsk"];
                /** Combos. */
                qty: (string | number);
                /**
                 * `extended` is the venue's curb session and `24h` is curb plus the
                 * night; a limit only.
                 */
                session?: components["schemas"]["EquitySession"];
                tif: components["schemas"]["TifAsk"];
            };
        });
        /** An order at a class's door, routed by the kernel unless `account` names the row. */
        OrderPlacing: {
            /** A handle off `link.accounts`: the row to route to; refused where it does not trade the class or its venue certainly refuses the order. */
            account: (string | null);
            /** A UUIDv7 the sender mints (RFC 9562 §5.7): the order goes out under it, and a repeat places nothing. Omitted, the kernel mints one. */
            intent_id: (string | null);
            /** `OrderKind` as its serde JSON, externally tagged, its class its instrument's and this door's: `{"Order": {…}}` or `{"Spread": {…}}`, a spread leg's `instrument` its item (`option:SPY261016P00500000`). */
            kind: components["schemas"]["OrderKindAsk"];
            /** The live-intent rule, per order: `true` acts on a live account, 409 `not_live` on a paper or sim one; absent or `null` is `false`, 409 `live_intent` on a live one. */
            live: (boolean | null);
            /** As [`OneClick`]'s. */
            one_click: (boolean | null);
            /** The risk gate's price, above zero: an option's, one contract or a `Spread`, per share (a 1.00 debit costs $100 a combo); omitted, a spread's is its max loss per share, a close's its net, one contract's the price the order names (an OCO's highest), else the contract's own quote, a buy at the higher of its ask and last and a sell at its last. */
            ref_price: (string | number | null);
        };
        /**
         * A venue's own estimate of an order it was shown and did not place. `raw` is
         * the venue's body verbatim; the typed fields are what it states, `None` where
         * it states nothing.
         */
        OrderPreview: {
            /** The commission the venue states for the order. */
            commission: (string | null);
            /** The cost the venue estimates for the order. */
            estimated_cost: (string | null);
            /** The price the venue estimates the order fills at. */
            estimated_price: (string | null);
            /** The venue's own preview document; on the refresh-token venue's option row `{risk_reward, request}`, its `riskreward` answer for the legs at the signed price the order would carry (a limit only; one expiry). */
            raw: unknown;
            /** The venue's own warning lines, verbatim. */
            warnings: string[];
        };
        /** Where the order goes, and what decided it. */
        OrderRoute: {
            /** The chosen row's handle. */
            account: string;
            /** The user's own name for the chosen row. */
            alias: string;
            /**
             * The estimated cost of this order on this row, `null` for a venue whose
             * fee is not measured.
             */
            fee: (string | null);
            /** Whether the chosen row trades real money. */
            live: boolean;
            /** Every bound row, the chosen one included, in link order. */
            rows: components["schemas"]["RouteVerdict"][];
            rule: components["schemas"]["RouteRule"];
            /** The deciding rule's words alone. */
            why: string;
        };
        /** What `orders/<class>/place` answers: the routed row's orders node, and the row and rule the route chose. */
        OrderRouted: {
            /** The handle of the row the route chose. */
            account: string;
            /** The id the order goes out under, whatever comes of it: one refused after the 202 reads at `orders/<intent_id>`, and a close that sends nothing frames `failed` there. A modify the venue replaces keeps the replaced order's, and a reverse's is its closing order's. */
            intent_id: string;
            /** The path of the node the verb acted on. */
            node: string;
            rule: components["schemas"]["RouteRule"];
            /** The `/ws/live` number of the last frame the verb sent, absent where it sent none: a frame at or past it covers the change. */
            seq?: number;
        };
        /**
         * A parkable verb's 202, as a schema: the verb's own answer when sent, else
         * [`Awaiting`]. Each half is serialized by its own builder.
         */
        OrderRoutedOrAwaiting: (components["schemas"]["OrderRouted"] | components["schemas"]["Awaiting"]);
        /** An order's side, lowercase. */
        OrderSide: ("buy" | "sell");
        /**
         * Deliberately exhaustive (no `#[non_exhaustive]`): stadium's risk gate
         * matches on this; adding a source must break that match at compile time.
         */
        OrderSource: (("Human" | "EodFlatten" | "EmergencyFlatten" | "Reconciler") | {
            /** The seat's id, `<desk_id>/<name>`. */
            Seat: string;
        } | {
            /** The agent's name. */
            Agent: string;
        } | {
            Exit: components["schemas"]["OrderSource"];
        });
        /**
         * The lifecycle position of one order, as resolved by the fold.
         *
         * - `PendingIntent`: the intent is written; no broker order has materialized.
         * - `Acked`: the venue acknowledged an order id; no fills yet.
         * - `PartiallyFilled`: at least one execution, not all legs at target.
         * - `Filled` / `Canceled` / `Rejected` / `Expired` / `TerminalPartial`:
         *   terminal.
         * - `Unknown`: the wire outcome is indeterminate -- the reconciler owns
         *   resolution. Deliberately NOT terminal (see [`OrderState::is_terminal`]).
         */
        OrderState: (("PendingIntent" | "Acked" | "Filled" | "Canceled" | "Rejected" | "Expired" | "Unknown") | "PartiallyFilled" | "TerminalPartial");
        /** A one-instrument draft's face. */
        OrderTicket: {
            /** `routed: <acct>`, the handle alone beside a refused route. */
            account: string;
            /** An agent's proposal; `null` on the hand's. */
            actor: (components["schemas"]["Proposal"] | null);
            /** False while `drops` is not `null`, once the gate refused, and while `route` is a refusal. */
            can_send: boolean;
            class: (components["schemas"]["InstrumentClass"] | null);
            controls: components["schemas"]["Controls"];
            /** The word on the button that drops the draft: `Discard`. */
            discard: string;
            disposition: components["schemas"]["Disposition"];
            /** `null`, or the words why this row cannot send the pairs (`<acct> does not send a crypto bracket`, `<acct> does not send bracket`, `a bracket's entry is market, limit, stop or stop limit`, `a bracket is day or gtc`, the extended-hours words, `a bracket rides an entry on a flat <symbol>` over shares the row holds; first true wins). */
            drops: (string | null);
            /** The rows the risk gate answered: `[label, value, the row's key or ""]`; a spread's a row per tranche `exits` `<n> combo[s] · stop <stop> <word> · take <take> <word>` (no take, no ` · take`); under a `notice` its `session` row `regular — bracket works from <open>` (`notice`'s `<open>`). */
            gate: [string, string, string][];
            /** `<symbol> · <BUY|SELL> · <TYPE> <price>`, the price at the instrument's precision; a spread's `<symbol> · SPREAD · <DEBIT|CREDIT|EVEN> <net>`. */
            header: string;
            /** The symbol's tick and multiplier, as the chart's `view` carries them. */
            instrument: (components["schemas"]["InstrumentSpec"] | null);
            /** The order `draft/place` sends, which the window's live Confirm previews at `trading/orders/<class>/preview`. */
            kind: components["schemas"]["OrderKind"];
            /** The bracket row, and what the click actually sends; a spread's `+1 <contract> · −1 <contract>`. */
            legs: string;
            /** A stop limit's limit the same way; `null` off a stop limit. */
            limit_against: (string | null);
            /** While the clock is outside the regular session, `<open>` the next regular open as `Mon 09:30 ET` (the date beside the weekday when it is more than six days away, `Mon Dec 28 09:30 ET`): for an extended-hours entry carrying pairs, which goes in the regular session, `<venue> can't attach take-profit/stop-loss to extended-hours orders. This bracket goes live at the open, <open>.`; for a stop or a stop limit on an equity or an option sent in the regular session, `<venue> holds this stop until the open, <open>; it can't trigger before then.`; for a limit, a market or a spread sent there, `<venue> takes this order in the regular session only. It queues for the open, <open>.`, or `It queues for the open, <open>.` alone where the draft chose the regular session. Then, while the account's journal and its venue disagree on the drafted instrument (an open break, a crypto fee's excepted), after a space, `Taji shows <expected> <symbol>, <venue> shows <actual>. Your order still goes to <venue>; the position and P&L shown here may be off until they agree.` (an order break's: `Taji's book and <venue> disagree on <symbol>. Your order still goes to <venue>; ...`). Else `null`. A spread's is the session one, then, with exits, after a space, `Taji holds this spread's exits itself, at every venue, and only while Taji runs; <venue> rests the entry only.` */
            notice: (string | null);
            /** The entry's word; a spread's `limit`. */
            order_type: components["schemas"]["OrderType"];
            /** `prices.entry` against the side of `quote` the order trades at, a buy's ask and a sell's bid, in whole ticks of the instrument's ladder between them: `Ask`, `Ask − 34`, `Bid + 2`; `null` without a `quote` or a tick Taji knows. */
            price_against: (string | null);
            /** The header's own numbers unformatted (what a drag needs) and the ticket's figures beside them, `null` unknown. */
            prices: components["schemas"]["Figures"];
            /** The instrument's bid, ask and mid at `ts`, its quotes stream's newest two-sided row, re-pushed as it ticks; `null` before that row or while its source is shut. */
            quote: (components["schemas"]["NetQuote"] | null);
            /** The staged draft's, which its Send names to `draft/place`. */
            rev: string;
            /** What `trading/orders/<class>/route` answers for this draft named to this row over the facts the last evaluation read from its venue, or its refusal: the live-intent rule and the venue's certain refusals (a price at or under 0, an off-tick price, an off-step or under-minimum qty, an order under the minimum, a time in force the class does not take, fractional on a whole-share name) read before the click. */
            route: components["schemas"]["TicketRoute"];
            /** What the click sends: `Send bracket — <Buy|Sell> <qty> <symbol> <type> <price> · TP <take> · SL <stop>` (`· <n> exits` for several pairs, `· from <open>` under a `notice`, `notice`'s `<open>`), `Send — <qty> <symbol> <TYPE>` without pairs, `Replace — …` in place of either for a draft that `replaces` an order (`Replace — <Buy|Sell> <qty> <symbol> <TYPE>` without pairs), `Cannot send — <drops>; clear the pairs` while `drops` is not `null`; a spread's `Send — <n> combo[s] <symbol> <debit|credit|even> <net>`, suffixed ` · SL <stop>` and ` · TP <take>` for one tranche, ` · <n> exits` for several. */
            send: string;
            /** `quote`'s ask − bid; `null` without a `quote`. */
            spread: (string | null);
            /** `true`. */
            staged: boolean;
            /** Every figure with the basis it was derived from: `Quantity`; `Risk to stop` Σ qtyᵢ·|anchor − stopᵢ| (a spread's Σ qtyᵢ·|stopᵢ − net|·multiplier in dollars, none without a multiplier); `Reward to take`; `R multiple`; `Cost` qty × price × point value (none without a point value; a future's is `Notional`, no margin guessed; a pair's names its dollars); `Breakeven` a single leg's strike ± premium; `Tick` dollars per tick at the anchor's rung, per contract or share; `Notional` an equity's at the price seen. A pair's units print as the draft carries them. */
            stats: components["schemas"]["Stat"][];
            /** A trailing stop's trail as stated and `line`, its trigger at the spot; `null` otherwise. */
            trail: (components["schemas"]["TrailFace"] | null);
        };
        /** The entry's shape a draft states, overruling the quadrant. */
        OrderType: (("limit" | "stop" | "stop_limit" | "market" | "moo" | "moc" | "loo" | "loc") | "trailing_stop");
        /**
         * The one spelling of an order's shape that coverage, routing and refusals
         * share.
         */
        OrderWord: (("market" | "limit" | "stop" | "stop_limit" | "trailing_stop" | "moc" | "moo" | "loo" | "loc" | "bracket" | "oto" | "oco" | "multi_leg" | "trailing_stop_limit" | "mit" | "lit" | "mtl" | "auction" | "vol") | "multi_bracket" | "spread_stop");
        /** An account's orders, cut to a `limit`. */
        Orders: {
            rows: components["schemas"]["Order"][];
            /** How many there were before the cut. */
            rows_total: number;
        };
        Outlook: ("bullish" | "slightly_bullish" | "bearish" | "slightly_bearish" | "either_direction" | "range_bound" | "near_strike");
        /** One own sound, as `sounds/add` and the read answer it. */
        OwnSound: {
            /** Its file under `<state dir>/sounds/`, served at `GET /app/sounds/<file>`. */
            file: string;
            /** Its name in every pick. */
            name: string;
        };
        /** What `GET /read/ui/sounds` answers: the user's own sounds, `[]` with none. */
        OwnSounds: components["schemas"]["OwnSound"][];
        /** The page a nonce opens. */
        PageOpened: {
            /** `http://127.0.0.1:<port>/app/[sheet/]?n=<nonce>[&gl=1]`; the nonce lives 60 s and is single use. */
            url: string;
        };
        /** The web UI's address, asked for by the window's main process or a script. */
        PageOpening: {
            /** `true` forces the page's WebGL2 backend. */
            gl: (boolean | null);
            /** This run's window key: the nonce then buys the by-hand token. */
            key?: (string | null);
        };
        /** One pair drawn onto an item's plan, on `plans/legs/create`: at least one of `take` and `stop`. */
        PairDrawing: {
            /** As [`OneClick`]'s. */
            one_click: (boolean | null);
            /** The stop: a price, or a level on another symbol as `plans/open`'s. */
            stop?: (components["schemas"]["StopPoint"] | null);
            /** An item as `draft/stage` takes it. */
            symbol: string;
            /** The take's price. */
            take: (string | number | null);
        };
        /** One exit pair's prices and share after the split, and its figures. */
        PairFigures: {
            /** The pair's share of the draft's quantity. */
            qty: string;
            /** |take − anchor| ÷ |anchor − stop|, two decimals; `null` a runner's. */
            reward_risk: (string | null);
            /** The stop price. */
            stop: string;
            stop_by: components["schemas"]["ExitBy"];
            /** The take price; `null` for a runner, a pair with no take. */
            take: (string | null);
            /** Off the anchor: whole ticks, the rest two decimals, `usd` over the pair's share. */
            take_by: (components["schemas"]["ExitBy"] | null);
        };
        /** One exit pair: a take (none: the stop-only runner) and a stop. */
        PairPoints: {
            stop: components["schemas"]["StopPoint"];
            take?: (components["schemas"]["ExitPoint"] | null);
        };
        /** The pane a user's ⌘W closes. */
        PaneClosing: {
            /** The pane's id, as `RemovePaneCmd.pane_id` is. */
            pane_id: number;
        };
        /** A pane focused. */
        PaneFocus: {
            /** The numeric id of the pane to focus, as learned from the chart read model. */
            pane_id: number;
        };
        /**
         * What a grid cell shows. Only `Chart` carries engine state; the window
         * draws the others' bodies off the chart they follow (their link group's,
         * else the desk's focused chart) and the stage.
         */
        PaneKindRecord: (("chart" | "ladder" | "book" | "watchlist" | "alerts" | "notes" | "calendar" | "screener") | "details" | "chain" | "ticket" | "table" | "news" | "financials" | "filings" | "agent" | string);
        /** The link group `set_link` puts a pane in. */
        PaneLink: {
            /** The group; `null` or absent leaves the one it is in. */
            link: (components["schemas"]["SyncGroup"] | null);
            /** The pane's id, a pane of the active layout, the popup included, of any kind. */
            pane_id: number;
        };
        /** A pane moved beside, or into, another's stack. */
        PaneMove: {
            /** The numeric id of the pane it lands against, as the layout read gives it, of `layout`'s stacks when given. Omit for the focused pane, or with `layout` for that layout's default place. */
            anchor_pane_id: (number | null);
            /** The id of the Desk's layout it lands in, as `desk/<id>/layouts` lists it; the pane may be in any of the Desk's layouts, and that layout becomes the active one. Omit to move it within its own layout. With no `anchor_pane_id` it lands where `add_pane` places a pane given none. */
            layout: (number | null);
            /** The numeric id of the pane to move, as the layout read gives it. */
            pane_id: number;
            position: components["schemas"]["AgentPanePosition"];
        };
        /** A pane of a kind brought up, else popped up over the canvas. */
        PanePopup: {
            kind: components["schemas"]["AgentPaneKind"];
            /** The layout's popup rectangle, kept for this layout across popups and launches and read back as the layout's `popup_rect`. Omit to leave it. */
            rect: (components["schemas"]["PopupRectAsk"] | null);
            /** To `chart` only: a new popup's item, `kind:text`, as `equity:AAPL`. Omit to take the focused chart's. */
            symbol: (string | null);
            /** To `chart` only: a new popup's timeframe, as `set_timeframe` takes it (`5m`, `3h`, `D`). Omit to take the focused chart's. */
            timeframe: string;
        };
        /** A pane rekinded in place. */
        PaneRekind: {
            kind: components["schemas"]["AgentPaneKind"];
            /** The numeric id of the pane, as the layout read gives it. */
            pane_id: number;
            /** To `chart` only: the item, `kind:text`, as `equity:AAPL`. Omit to take the focused chart's. */
            symbol: (string | null);
            /** To `chart` only: the timeframe, as `set_timeframe` takes it (`5m`, `3h`, `D`). Omit to take the focused chart's. */
            timeframe: string;
        };
        /** A pane the agent created, removed. */
        PaneRemoval: {
            /** The numeric id of the pane to remove, as learned from the chart read model. Must be a pane this agent created, and not the currently-active pane. */
            pane_id: number;
        };
        /** A product a provider answers for a panel. */
        PanelServe: {
            /** The linked providers the hub asks before it for that product in the first of `classes`, in winning order (empty first or alone), so linking a provider moves it into another's `ahead`. */
            ahead: string[];
            /** The classes of that panel's read it serves, empty for the class-less `economic`. */
            classes: string[];
            /** The window panel's id. */
            panel: string;
            /** The data product it answers for the panel, as the bridge's `data_<product>` tools name it. */
            product: string;
            /** The provider's word. */
            provider: string;
            /** The panel's short title on the provider's page. */
            title: string;
        };
        /** What a provider's page in Connections lists. */
        Panels: {
            /** Every provider with its one-sentence `about`, in the build's board order. */
            providers: components["schemas"]["ProviderLine"][];
            /** One row per (provider, panel, product) it answers, the panels and their short `title`s those `PANELS` puts on the page, off the routing `docs/reference/coverage/panels.md` states. */
            serves: components["schemas"]["PanelServe"][];
        };
        /** What a layout verb answers: the node, and the panes the apply returned. */
        Panes: {
            /** The path of the node the verb acted on. */
            node: string;
            /** The layout's panes in slot order for `set_layout`, the new pane for `add_pane`, the pane answered for `popup`, empty otherwise. */
            pane_ids: number[];
        };
        /** A hand-off passed from one flow to another. */
        Passing: {
            /** The flow holding the hand-off. */
            flow: string;
            /** The flow to move it onto. */
            to: string;
        };
        /** The backup password, proven against the open vault's password slot. */
        PasswordProof: {
            /** Blank is 400; absent or `null` is 409 `wrong password`. */
            password?: (string | null);
        };
        /** One changed path, with its node's body where the kernel holds it current and it is under 8 KB. */
        PathChange: {
            /** `link` or `ui`, the node `value` is the body of: carried on `link`, `ui/display_tz` and `ui/stage`; else absent. */
            node?: string;
            /** The changed node's path. */
            path: string;
            /** The `node`'s body as its read answers it; absent with `node`. */
            value?: components["schemas"]["Node"];
        };
        /**
         * A spread's dollars at expiry for its qty: `None` on a side where it is
         * unbounded. `max_loss` is the loss as a positive figure. `vertices` is the
         * curve as `[underlying, dollars]`, ascending: each strike, plus one point a
         * width (the strikes' span, a tenth of the strike for one) past each end,
         * the low one at no less than zero; straight lines between them are exact.
         * The rest is [`Payoff::model`]'s, empty and `None` until it runs.
         */
        Payoff: {
            /** The underlying prices, ascending, at which the expiry dollars cross zero. */
            breakevens: string[];
            /**
             * The cash a venue sets aside to open it, as a broker's options
             * collateral states it: a lone short put its strike's shares; a credit
             * (or even) structure with a bounded loss that loss, a defined-risk
             * spread's width less its credit. `None` where it is a debit, its loss is
             * unbounded (a naked call), or it is otherwise the venue's margin call.
             */
            collateral: (string | null);
            /** `[underlying, dollars]` now, sampled across the vertices' span. */
            current: [string, string][];
            /**
             * [`Payoff::greeks`]' `[underlying, the position's greek]` at `current`'s
             * points.
             */
            greek?: [string, string][];
            /** [`Payoff::greeks`]' position greeks at spot. */
            greeks?: (components["schemas"]["Greeks"] | null);
            /** The best expiry result in dollars; `null` where unbounded. */
            max_gain: (string | null);
            /** The worst expiry result in dollars, as a positive figure; `null` where unbounded. */
            max_loss: (string | null);
            /**
             * The net in dollars for its qty: a credit received positive, a debit
             * paid negative.
             */
            premium: string;
            /** `[underlying, P(finishing below it)]` at expiry, at `current`'s points. */
            probability: [string, string][];
            /** `[underlying, P(finishing above it)]`, one less `probability`'s at its points. */
            probability_above: [string, string][];
            /** The expiry curve as `[underlying, dollars]`, ascending by underlying. */
            vertices: [string, string][];
            what_ifs: components["schemas"]["WhatIfCurve"][];
            /** P(the expiry dollars are above zero). */
            win_rate: (string | null);
        };
        /**
         * The unit pegs keep their strings (`"best"`); `bench` is tagged
         * (`{"bench": {…}}`).
         */
        Peg: ("best" | "mid" | "market" | "best_passive" | {
            bench: {
                /** How far the peg moves for each `reference_change`. */
                change: string;
                /** The pegged price decreases by `change` instead of increasing. */
                decrease: boolean;
                /** The benchmark's price the moves are measured from. */
                reference: string;
                /** The benchmark's move that moves the peg by `change`. */
                reference_change: string;
                /** The peg's starting price. */
                start: string;
                /** The benchmark the peg follows. */
                symbol: string;
            };
        });
        /**
         * The unit pegs keep their strings (`"best"`); `bench` is tagged
         * (`{"bench": {…}}`).
         */
        PegAsk: ("best" | "mid" | "market" | "best_passive" | {
            bench: {
                /** How far the peg moves for each `reference_change`. */
                change: (string | number);
                /** The pegged price decreases by `change` instead of increasing. */
                decrease: boolean;
                /** The benchmark's price the moves are measured from. */
                reference: (string | number);
                /** The benchmark's move that moves the peg by `change`. */
                reference_change: (string | number);
                /** The peg's starting price. */
                start: (string | number);
                /** The benchmark the peg follows. */
                symbol: string;
            };
        });
        /** An image a question carries. */
        Picture: {
            /** Its bytes in base64. */
            data: string;
            /** Its media type. */
            mimeType: components["schemas"]["PictureType"];
        };
        /** The image types both agents read. */
        PictureType: ("image/png" | "image/jpeg" | "image/gif" | "image/webp");
        /** A chart pane's bars pinned to one provider, kept with the pane's view (`view`'s `pin`); the pane loads again on it. */
        Pinning: {
            /** The chart pane's id, the path's where it names one; absent, the path's, else the Desk's chart pane. */
            pane_id: (number | null);
            /** A provider or an account handle, linked and on; `null` returns to the hub's ranking. */
            provider: (string | null);
        };
        /** The legs one owner placed. */
        Placed: {
            /** `seat:<desk>/<name>`, `manual` or `venue`. */
            by: string;
            /** The seat's desk, `null` on `manual` and `venue`. */
            desk_id: (string | null);
            legs: components["schemas"]["PlacedLeg"][];
            /** What that owner's closing fills today booked. */
            realized_today: (string | null);
            /** `null` where any leg's is. */
            unrealized: (string | null);
        };
        /** A position leg under the owner that placed it. */
        PlacedLeg: {
            /** The handle of the row holding it. */
            account: string;
            /** The item, `<kind>:<key>`. */
            item: string;
            /** Signed, long positive. */
            net: string;
            /** The instrument's id, the book's key for marks and feeds. */
            symbol: string;
        };
        /**
         * An order of ours: the body of `orders/<intent_id>`, placed through the
         * gate or refused before it.
         */
        PlacedOrder: {
            /** The handle of the row it was placed on. */
            account: string;
            /** When the venue acked it, UTC seconds; `null` until then. */
            acked_utc: (number | null);
            /** Whether the venue held it before Taji did: placed outside Taji, adopted by its first reprice or cancel. */
            adopted: boolean;
            /** The venue's answer to the place; a market order sent while it waits for the next regular open is `QUEUED <SIDE> MKT · <open>` (`QUEUED SELL MKT · Mon 09:30 ET`). */
            answer: (string | null);
            /** When the journal received its intent, UTC seconds. */
            at_utc: number;
            /**
             * Quantity-weighted over its entry's fills, a bracket's exits out; `null`
             * with none or across a spread's legs.
             */
            avg_fill_price: (string | null);
            /** Its chase while one walks it, `null` on an order no chase walks. */
            chase: (components["schemas"]["ChaseState"] | null);
            /**
             * The venue's word on an order `state` reads `TerminalPartial`: `Canceled`
             * or `Expired`, which ended it with part filled; `null` on any other.
             */
            ended: (components["schemas"]["OrderState"] | null);
            /**
             * The terminal that ended it, UTC seconds, the gate's refusal included (a
             * place refused before the venue its receipt); `null` until then.
             */
            ended_utc: (number | null);
            /** A spread's exit tranches, `null` on any other order. */
            exits: (components["schemas"]["SpreadTranche"][] | null);
            /** Every fill's stated fee plus its fee in kind at its price, exits in; `null` when none states either. */
            fees: (string | null);
            /** How much of it has executed. */
            filled_qty: string;
            /** The exit legs the venue holds against it, `null` with none. */
            held: (components["schemas"]["HeldLeg"][] | null);
            intent: components["schemas"]["Intent"];
            /** The id the intent was journaled under. */
            intent_id: string;
            /** What it trades: its instrument, or a spread's `spread:` legs, as an item. */
            item: string;
            /** The price a replace moved it to, `null` until one did. */
            limit_now: (string | null);
            /**
             * What its line renders as; `null` on one that is no line (terminal, or a
             * composite whose entry filled).
             */
            line_state: (components["schemas"]["LineState"] | null);
            /** Whether that row trades real money. */
            live: boolean;
            /** The price it rests at, `null` on one that rests at none (a market order). */
            price_now: (string | null);
            /** Each replace, oldest first, UTC seconds; a retired replace's excluded. */
            replaced_utc: number[];
            /** What still rests, `null` on one that is no line. */
            resting_qty: (string | null);
            /** Why the router chose the account, `null` on an order that named it. */
            route_why: (string | null);
            state: components["schemas"]["OrderState"];
            /** The stop a replace moved it to, `null` until one did. */
            stop_now: (string | null);
            /** The id of the order now working where a reprice placed it anew. */
            successor: (string | null);
            /** The venue's own words on the terminal that ended it. */
            why: (string | null);
        };
        /** The model's own plan over an item, on `plans/draft`. */
        PlanDrafting: {
            /** The live-intent rule, per order: `true` acts on a live account, 409 `not_live` on a paper or sim one; absent or `null` is `false`, 409 `live_intent` on a live one. */
            live: (boolean | null);
            /** As [`OneClick`]'s. */
            one_click: (boolean | null);
            /** A stop-only pair beside the takes; absent `true`, `false` puts every share on the takes so each rides its own venue bracket. */
            runner: (boolean | null);
            /** An item as `draft/stage` takes it, echoed on the plan node. */
            symbol: string;
        };
        /** One management's item, on `plans/{disarm,discard}`. */
        PlanItem: {
            /** The live-intent rule, per order: `true` acts on a live account, 409 `not_live` on a paper or sim one; absent or `null` is `false`, 409 `live_intent` on a live one. */
            live: (boolean | null);
            /** As [`OneClick`]'s. */
            one_click: (boolean | null);
            /** An item as `draft/stage` takes it (`equity:AAPL`). */
            symbol: string;
        };
        /** A plan written by hand, on `plans/open`: `pairs`, or the sugar `stop`, `takes` and `runner`. */
        PlanOpening: {
            /** The live-intent rule, per order: `true` acts on a live account, 409 `not_live` on a paper or sim one; absent or `null` is `false`, 409 `live_intent` on a live one. */
            live: (boolean | null);
            /** As [`OneClick`]'s. */
            one_click: (boolean | null);
            /** The pairs in prices; a distance is 400 `a plan's pairs are prices`. */
            pairs?: (components["schemas"]["PairPoints"][] | null);
            /** The sugar's stop-only runner beside the takes; absent `true`. */
            runner: (boolean | null);
            /** The sugar's stop, a price or a level on another symbol: alone one stop-only pair, with `takes` one pair per take at it. */
            stop?: (components["schemas"]["StopPoint"] | null);
            /** An item as `draft/stage` takes it, echoed on the plan node. */
            symbol: string;
            /** The sugar's takes, prices. */
            takes: ((string | number)[] | null);
        };
        /** An agent platform `taji-register list` finds on this machine. */
        Platform: {
            /** What its entry runs, `null` with none. */
            command: (string | null);
            /** The file its entry lives in (`~`-shortened). */
            config: string;
            /** Whether `command` runs `bridge`; the list itself does not say. */
            current: boolean;
            /** add-mcp's word for it. */
            id: string;
            /** The platform as add-mcp spells it for a person. */
            name: string;
            /** Whether the platform's config holds a `taji` entry. */
            registered: boolean;
        };
        /** The platforms a `connect` or `disconnect` acts on. */
        PlatformPick: {
            /** Ids `agent.platforms` names, at least one; absent, every platform found. */
            platforms: (string[] | null);
        };
        /**
         * An indicator's plot: a built-in, else an installed plugin's script (bare or
         * at its plugin's semver version), else the Desk's custom (bare or at an
         * integer `@N`); a plugin's layer draws no plot and is refused. The name is pinned at add (`rsi@1`, a custom's
         * `name@N`, a plugin's script `name@<its plugin's version>`, refused once
         * that version is no longer installed), the pane's parameters when the alert
         * was made (a later pane edit leaves it), and the series.
         */
        Plot: {
            /**
             * The indicator, `rsi@1`, a custom's `name@N` or a plugin's script
             * `name@<its plugin's version>`.
             */
            name: string;
            /** The pane's parameters for the indicator when the alert was made. */
            params: unknown;
            /** The indicator's series read. */
            plot: string;
            /** The legend's words for it, as the window names it. */
            title?: (string | null);
        };
        /**
         * An indicator's plot: a built-in, else an installed plugin's script (bare or
         * at its plugin's semver version), else the Desk's custom (bare or at an
         * integer `@N`); a plugin's layer draws no plot and is refused. The name is pinned at add (`rsi@1`, a custom's
         * `name@N`, a plugin's script `name@<its plugin's version>`, refused once
         * that version is no longer installed), the pane's parameters when the alert
         * was made (a later pane edit leaves it), and the series.
         */
        PlotAsk: {
            /**
             * The indicator, `rsi@1`, a custom's `name@N` or a plugin's script
             * `name@<its plugin's version>`.
             */
            name: string;
            /** The pane's parameters for the indicator when the alert was made. */
            params: unknown;
            /** The indicator's series read. */
            plot: string;
            /** The legend's words for it, as the window names it. */
            title?: (string | null);
        };
        /** What an output draws as. */
        PlotKind: ("line" | "line_breaks" | "step" | "step_breaks" | "step_diamonds" | "histogram" | "cross" | "area" | "area_breaks" | "columns" | "circles" | "char" | "arrow" | "candle" | "bar" | "bgcolor" | "barcolor" | "marker" | "levels");
        /** `first` is the time of the first bar not na; `last` the last bar's value, None when na. */
        PlotStats: {
            /** The time of the first bar where the plot is not na; `null` if none. */
            first: (number | null);
            /** The last bar's value; `null` when it is na. */
            last: (number | null);
            /** The greatest value over the bars; `null` when every bar is na. */
            max: (number | null);
            /** The least value over the bars; `null` when every bar is na. */
            min: (number | null);
            /** Bars where the plot is na. */
            na: number;
            /** The plot's name. */
            name: string;
        };
        /**
         * A plugin (`crate::plugin`, the registry of the one seam), seated or
         * refused.
         */
        Plugin: {
            /** The paths it claims. */
            claims: string[];
            /** Read per request. */
            enabled: boolean;
            /** Whether its data costs nothing. */
            free: boolean;
            /** Its manifest's id. */
            id: string;
            /** The names of its indicators. */
            indicators: string[];
            kind: components["schemas"]["PluginKind"];
            /**
             * Its `[[ui.layers]]`: chart layers, each a definition `add_indicator`
             * takes.
             */
            layers: components["schemas"]["PluginLayer"][];
            /** Its logo; `null` without one. */
            mark: (components["schemas"]["PluginMark"] | null);
            /** Its manifest's name. */
            name: string;
            /** The paths of its nodes. */
            nodes: string[];
            /** A process plugin's own data products. */
            products: components["schemas"]["PluginProduct"][];
            /** Who published it, on an installed one. */
            publisher?: string;
            /** Why it is not enabled; `null` while it is. */
            reason: (string | null);
            /** The sandbox its process runs in, on a process plugin. */
            sandbox?: string;
            /** Its skill fragments. */
            skill: string[];
            source: components["schemas"]["PluginSource"];
            /** Its vendor's terms, where its manifest states them. */
            terms?: string;
            /** Present where its manifest declares `[ui]`. */
            ui?: components["schemas"]["PluginUi"];
            verbs: components["schemas"]["PluginVerb"][];
            /** Its manifest's version. */
            version: string;
        };
        /** A registry offer the user consents to install. */
        PluginInstall: {
            /** The offer's `digest`, the user's consent to its lines. */
            consent: string;
            /** The offer's plugin id. */
            id: string;
            /** The offer's version. */
            version: string;
        };
        /** What a plugin is for. */
        PluginKind: ("venue" | "data");
        /** A `[[ui.layers]]` row as declared, and what it needs on each class. */
        PluginLayer: {
            /** The layer's full word, `<plugin id>.<word>`. */
            id: string;
            /** Its name in the chart's layer list, 1 to 40 characters. */
            label: string;
            /** One of its plugin's products with a `shape`, `<plugin id>.<name>`. */
            product: string;
            /** One entry per class its product is read on, `missing` what no linked, on provider serves there; a class absent, not for it. */
            readiness: {
                /** The chart's instrument class. */
                class: string;
                /** Each need no linked, on provider serves at its span; empty, it is ready. */
                missing: {
                    /** A core product's word, or a plugin's `<id>.<name>`. */
                    product: string;
                    /** The providers that would serve it, unlinked or linked with their data off, by id; empty, none would. */
                    providers: string[];
                    /** `history`, `live` or `now`. */
                    span: string;
                }[];
            }[];
            /** A stock renderer of the product's shape, or `ui/<name>.js`. */
            renderer: string;
            /** `ui/<name>.wgsl`. */
            shader?: (string | null);
            /** Where it draws. */
            slot: components["schemas"]["LayerSlot"];
            /** Its settings, held to a product word's rules. */
            style?: components["schemas"]["Word"][];
        };
        /** A plugin's logo. */
        PluginMark: {
            /** A scale that sits it level with the others; `null` for none. */
            optical: (number | null);
            /**
             * Its `GET /plugin/<id>/mark` path, the declared image: no token, and on
             * the phone's door its session's frame key.
             */
            src: string;
        };
        /** A pane kind of a plugin. */
        PluginPane: {
            /** Its icon's `GET /plugin/<id>/ui/<file>` path; `null` for none, and on an offer. */
            icon: (string | null);
            /** `<id>.<word>`. */
            kind: string;
            /** The text the window shows for it. */
            label: string;
            /** One entry per class its `reads` routes' products are read on, `missing` what no linked, on provider serves there; a class absent, not for it. */
            readiness: {
                /** The chart's instrument class. */
                class: string;
                /** Each need no linked, on provider serves at its span; empty, it is ready. */
                missing: {
                    /** A core product's word, or a plugin's `<id>.<name>`. */
                    product: string;
                    /** The providers that would serve it, unlinked or linked with their data off, by id; empty, none would. */
                    providers: string[];
                    /** `history`, `live` or `now`. */
                    span: string;
                }[];
            }[];
        };
        /** A data product a process plugin adds, read as `GET /get/<id>.<name>`. */
        PluginProduct: {
            /** The columns of its rows. */
            columns: components["schemas"]["ColumnDecl"][];
            /** What its rows hold, as its manifest says. */
            description: string;
            /** How its `estimated` columns are computed. */
            model?: string;
            /** `<id>.<name>`. */
            product: string;
            /** Present on a feature product: what one row is. */
            shape?: components["schemas"]["ProductShape"];
            /** The spans its sources read it at. */
            spans: string[];
            /** The query words it takes beyond `symbols`, `from`, `to`, `limit`, `provider`. */
            words: components["schemas"]["Word"][];
        };
        /** A plugin's refusal, a verb's or a node's: its own code and status. */
        PluginRefusal: {
            /** What was refused, in the plugin's own code. */
            error: string;
            /** The id of the plugin that refused. */
            plugin: string;
            /** The words that say what to change. */
            reason: string;
        };
        /** A process plugin's OAuth sign-in on the user's own app. */
        PluginSignIn: {
            /** The user's app's client id. */
            client_id: string;
            /** The user's app's client secret. */
            client_secret: string;
            /** A plugin whose `[sign_in]` is `oauth`. */
            plugin: string;
        };
        /** What `link/plugin/oauth` answers once a plugin's sign-in is sealed. */
        PluginSignedIn: {
            /** The plugin's provider word. */
            provider: string;
            /** The record the sign-in is sealed under, the plugin's id. */
            record: string;
        };
        /** How a plugin came to be seated. */
        PluginSource: ("build" | "dev" | "installed");
        /** What a plugin's window half adds. */
        PluginUi: {
            /** Its document's path. */
            frame: string;
            /** Rows in a host menu. */
            items: components["schemas"]["UiItem"][];
            /** Its manifest's name. */
            name: string;
            /** Its `[[ui.panes]]`. */
            panes: components["schemas"]["PluginPane"][];
            /** The products its frames may get and stream: its own, then its `[grants] reads`. */
            reads: string[];
        };
        /** A route a plugin adds. */
        PluginVerb: {
            /** `direct` its 200 holds the answer; `changes` a 202 names the node whose `changed` frame carries it. */
            answers: components["schemas"]["Answers"];
            /** What it does, as its manifest says. */
            description: string;
            /** Waits out a trading boot in flight before it runs; present only when true. */
            held?: boolean;
            /** The tool the bridge derives; absent, a route with no agent tool. */
            name?: string;
            /** Its segments under the plugin's claims; `{name}` binds one. */
            route: string;
            /** The JSON Schema of its body. */
            schema: components["schemas"]["Schema"];
            /** The tokens that may call it. */
            scopes: components["schemas"]["Scope"][];
        };
        /** Every plugin, seated or refused, in the build's board order. */
        Plugins: components["schemas"]["Plugin"][];
        /** One point of the cumulative `pnl` curve. */
        Point: {
            /** UTC seconds of the closed trade. */
            at: number;
            /** The cumulative `pnl` through that trade. */
            pnl: string;
        };
        /** The mark the agent asked the window to draw, at that bar and price for 30 s after `at_utc`: every member `null` until one is posted, once cleared, or once its Desk is deleted. Never recorded. */
        Pointer: {
            /** When it was posted, UTC seconds. */
            at_utc: (number | null);
            /** The Desk's id. */
            desk: (string | null);
            /** What the mark says. */
            label: (string | null);
            /** The pane it is drawn on. */
            pane: (number | null);
            /** The price pointed at. */
            price: (number | null);
            /** The bar's time, UTC seconds. */
            time: (number | null);
        };
        /**
         * Where the agent points on the user's chart; it replaces the last point.
         * With no member sent it clears the point; otherwise `desk`, `time` and
         * `price` are required.
         */
        Pointing: {
            /** The Desk's id. */
            desk: (string | null);
            /** At most 80 characters. */
            label: (string | null);
            /** The pane's id; absent is the Desk's chart pane. */
            pane: (number | null);
            /** The price pointed at. */
            price: (number | null);
            /** UTC seconds. */
            time: (number | null);
        };
        /** The popup's rectangle over the canvas in px: its left `x` and top `y` from the canvas's corner, its width `w` and height `h`. The window holds it inside the canvas when it draws it. */
        PopupRect: {
            /** The height. */
            h: number;
            /** The width. */
            w: number;
            /** From the canvas's left edge. */
            x: number;
            /** From the canvas's top edge. */
            y: number;
        };
        /** The popup's rectangle over the canvas in px: its left `x` and top `y` from the canvas's corner, its width `w` and height `h`. The window holds it inside the canvas when it draws it. */
        PopupRectAsk: {
            /** The height. */
            h: number;
            /** The width. */
            w: number;
            /** From the canvas's left edge. */
            x: number;
            /** From the canvas's top edge. */
            y: number;
        };
        /** One row of the book: a symbol held, its cost and what it is worth. */
        Position: {
            /** When `mark` is as of, an ISO 8601 UTC time: a closed bar's end, a forming bar's start, the store's newest bar with no live feed, or the venue read or quote that priced it. `null` with no mark. */
            as_of: (string | null);
            /** What the open position cost; `null` on a lot whose basis Taji cannot state (see `day.unpriced`). */
            basis: (string | null);
            /** The row's part of `day.pnl`: what today's executions on the symbol `closed`, what the row made today, and today's `fee_rows` naming the symbol. `null` where the row has no mark or multiplier, or a part held into the day has no prior close; a symbol closed flat today has no row, so its part is in `day.pnl` alone. A coin's today starts at 16:00 ET of the previous NYSE session's date. */
            day_pnl: (string | null);
            /** The Desk whose seat owns it; `null` on a human, agent or venue-held row. */
            desk_id: (string | null);
            /** The instrument as an item (`equity:AAPL`). */
            item: string;
            /** `delayed` off a feed that states a lag, the venue's position read or the refresh pass's quote; `stale` five minutes past a feed's lag or off the store; else `live`. */
            liveness: (components["schemas"]["MarkState"] | null);
            /** A held non-option symbol's newest 1m close off the hub whether or not a pane shows it, or a held option's mid off the newest uncrossed tick of its contract's `quotes` stream (the one side quoted, else), while it is not `stale`; else the venue's current price off its last position read; else a held option's mid off the refresh pass's quote; else that stale close. Never a fill's price; `null` where nothing priced it. */
            mark: (string | null);
            /** Signed, long positive. */
            net: string;
            /** `null` off an option contract (a future option's included). */
            option: (components["schemas"]["HeldOption"] | null);
            /** Who opened it: `human`, `agent:<id>` or `seat:<desk>/<name>`; a seat's claim, else the order of the first fill of ours since the row was last flat or flipped. `null` on a venue-held row or one no fill of ours opened. */
            owner: (string | null);
            /** `(mark − basis) / basis × 100`, signed by the side held. */
            pct: (string | null);
            /** `net × multiplier`. */
            pnl_per_point: (string | null);
            /** The quantity its stops cover, never above `net`. */
            stopped: string;
            /** Every stop over it: each working stop or stop-limit on the closing side, ours or one the venue works that Taji did not place, each stop leg of a bracket of ours whose entry filled and whose exits the venue holds, and each stop level Taji holds itself. */
            stops: components["schemas"]["Stop"][];
            /** The instrument's id, the book's key for marks and feeds. */
            symbol: string;
            /** The increment at the mark off Taji's table; `null` where it states none (a coin's). */
            tick: (string | null);
            /** `(mark − basis) / tick`, signed by the side held. */
            ticks: (string | null);
            /** A venue-held row an unresolved order or intent of Taji's names (an order lost while Taji was down, its fill not tied back); `false` once it is tied back, the venue lists that order finished unfilled, or the claim lapses at the next session open. */
            unconfirmed: boolean;
            /** In dollars on the fills' multiplier; `null` where it is not known. */
            unrealized: (string | null);
            /** The venue holds it and Taji did not place it. */
            venue_held: boolean;
        };
        /** What `positions/<symbol>/{close,reverse}`'s sender says of the act. */
        PositionAct: {
            /** The signed net the sender was shown (`100` long 100, `-1` short 1): 409 `moved`, `<symbol> on <acct> is now <net>, not <expect> as shown; nothing was sent`, when the position's is not it as the act is sent (after any approval), nothing withdrawn. The agent's act parked for approval with none is parked with the net as it reads then. */
            expect: (string | number | null);
            /** As [`DraftPlacing`]'s. */
            expires_at: (number | null);
            /** The live-intent rule, per order: `true` acts on a live account, 409 `not_live` on a paper or sim one; absent or `null` is `false`, 409 `live_intent` on a live one. */
            live: (boolean | null);
            /** As [`OneClick`]'s. */
            one_click: (boolean | null);
        };
        /** One group of an account's positions. */
        PositionGroup: {
            /** Dollars: each member's basis × qty × multiplier, summed; `null` where any member's input is. */
            cost: (string | null);
            /** Dollars: each member's row's `day_pnl` pro rata to the part it holds; `null` where any member's input is. */
            day_pnl: (string | null);
            /** Each option member's per-share greeks × qty × multiplier, a share member's qty in delta; `null` where any option member's is. */
            greeks: (components["schemas"]["Greeks"] | null);
            /** Names the group until its next change. */
            id: string;
            members: components["schemas"]["GroupMember"][];
            /** The preset's name, else `Custom`. */
            name: string;
            /** The strategy preset the members are `qty` copies of; `null` where none is. */
            preset: (string | null);
            /** Combos of the preset; `null` without a preset. */
            qty: (string | null);
            /** The members' underlying as an item (`equity:SPY`). */
            underlying: string;
            /** `value − cost`. */
            unrealized: (string | null);
            /** Dollars: each member's mark × qty × multiplier, summed; `null` where any member's input is. */
            value: (string | null);
        };
        /**
         * Whether an order opens a position or closes one: `Open` on a sell is a
         * short, `Close` on a buy a cover.
         */
        PositionIntentEffect: ("Open" | "Close");
        /** `long` profits above the entry (target above, stop below); `short` profits below it (target below, stop above). */
        PositionSide: ("long" | "short");
        /**
         * Long or short position — `entry` is [`Anchor::TimePrice`], `end` is
         * [`Anchor::TimeOnly`] (the box's right edge).
         */
        PositionV1: {
            /** The box's right edge, as a time-only anchor (`{"kind":"time_only","time":<utc_seconds>}`), later than `entry`'s time. */
            end: components["schemas"]["Anchor"];
            /** The box's left edge and the entry price, as a time/price anchor (`{"kind":"time_price","time":<utc_seconds>,"price":<price>}`). */
            entry: components["schemas"]["Anchor"];
            /** `long` or `short`; fixed once drawn. */
            side: components["schemas"]["PositionSide"];
            /** The stop price, in the symbol's quote currency: below the entry for a long, above it for a short. */
            stop: number;
            /** The target price, in the symbol's quote currency: above the entry for a long, below it for a short. */
            target: number;
        };
        /**
         * How a rule compares the watched value with its threshold: `Lt` below,
         * `Lte` at or below, `Gt` above, `Gte` at or above.
         */
        Predicate: ("Lt" | "Lte" | "Gt" | "Gte");
        /** The standing answer to "which account, which provider", as `link/prefer` writes it. */
        Prefer: {
            /** Each data class (`equity`, `option`, `future`, `index`) and the user's order of sources, each a provider's word or a handle; `[]` leaves it to the hub's rule. */
            data: { [key: string]: string[] };
            /** Each orderable class and its account: `intelligent` (the router's rule) or a handle off `link.accounts`. */
            orders: { [key: string]: string };
            routing: components["schemas"]["Routing"];
        };
        /**
         * The standing per-class answer to "which account, which provider", or
         * whether the router may choose at all.
         */
        Preference: {
            /** A class word, that half's (`orders` has no `index`); read for every `kind` but `routing`. */
            class: (string | null);
            /** `orders`, `data` or `routing`; any other is 409 `kind`. */
            kind: string;
            /** What the class, or the router, is set to. */
            value: components["schemas"]["PreferenceValue"];
        };
        /**
         * For `orders` `"intelligent"` or a handle off `link.accounts`; for `data` a
         * list, each a data provider's wire word or a handle, `[]` the hub's rule
         * alone; for `routing` `auto` or `explicit`.
         */
        PreferenceValue: (string | string[]);
        /** What `link/prefer` answers: the node and the preference as it stands. */
        Preferred: {
            /** The path of the node the verb acted on. */
            node: string;
            prefer: components["schemas"]["Prefer"];
            /** The `/ws/live` number of the last frame the verb sent, absent where it sent none: a frame at or past it covers the change. */
            seq?: number;
        };
        /** One ready-made option setup of the Strategy builder. */
        Preset: {
            /** One of the Strategy finder's types. */
            finder: boolean;
            /** The builder's group: `directional`, `income`, `volatility`, `neutral` or `hedging`. */
            group: components["schemas"]["Group"];
            /** The preset's key, `long_call`. */
            id: string;
            legs: components["schemas"]["TemplateLeg"][];
            /** The builder's label, `Long Call`. */
            name: string;
            /** The view it expresses: `bullish`, `slightly_bullish`, `bearish`, `slightly_bearish`, `either_direction`, `range_bound` or `near_strike`. */
            outlook: components["schemas"]["Outlook"];
        };
        /** A ready-made setup alone, with no chain to lay it on. */
        PresetList: {
            /** Every ready-made setup, as leg templates in widths from the strike nearest spot. */
            presets: components["schemas"]["Preset"][];
        };
        /** The ready-made option setups: bare, or with `symbols` laid on a chain. */
        Presets: (components["schemas"]["PresetList"] | components["schemas"]["LaidPresets"]);
        /**
         * One preview: the venue's estimate, and Taji's — the fill [`fill::judge`]
         * reads, the spread's net and natural (what crosses it), its payoff at
         * expiry, the contract's facts, and `notional` the order's size at the last
         * close. `warnings` are the venue's lines verbatim, then Taji's.
         */
        Preview: {
            /** The order's facts as `chains` rows carry them, `Facts::table`'s under the multiplier the venue states (a spread's its legs' one stated multiplier, and the earliest leg's `expiry`). */
            contract: (components["schemas"]["Facts"] | null);
            /**
             * Which of the provider's feeds quoted `net`, as a `spread:` quote names it; `null` for a provider with
             * one feed, or no quote.
             */
            feed: (string | null);
            /** How [`fill::judge`], the rule the sim fills by, reads the order on the newest closed 1m bar as if placed at its open (the store's, else the bars `get/bars` would answer); `null` for an OCO or where no provider answers bars, a fact beside the venue's and never a refusal. */
            fill: (components["schemas"]["FillPreview"] | null);
            /**
             * A spread's legs' figures off their quoted rows; `null` on one contract
             * or a refused net. Taji models no greek, theoretical value or probability.
             */
            greeks: (components["schemas"]["SpreadGreeks"] | null);
            /** `net`'s `ask`, what crosses it now. */
            natural: (string | null);
            /** The legs' net as a `spread:` quote answers it. */
            net: (components["schemas"]["NetQuote"] | null);
            /** The order's size at the last close. */
            notional: (string | null);
            /** At expiry in dollars for the order's `qty`, a lone option's at its limit as one leg; `current`, `what_ifs`, `probability` and `win_rate` as `options/payoff` answers them at its three default what-ifs, empty and `null` with no spot or a leg's IV; `null` where the legs' multiplier is unstated (only where Taji's table holds none: an adjusted root), or over more than one expiry. */
            payoff: (components["schemas"]["Payoff"] | null);
            /** The routed row's own estimate. */
            venue: components["schemas"]["VenuePreview"];
            /** The venue's lines verbatim, then Taji's sentences (`multiplier unstated by <provider>: no payoff`, `no provider answers 1m bars for <symbol>: no fill`, `no net quote: <why>`). */
            warnings: string[];
        };
        /** Why the last evaluation answered no preview. */
        PreviewRefusal: {
            /** The preview route's own refusal words. */
            error: string;
        };
        /** What `orders/<class>/preview` answers: the route, and the routed row's preview beside it. */
        Previewed: {
            /** The chosen row's handle. */
            account: string;
            /** The user's own name for the chosen row. */
            alias: string;
            /** The order's facts as `chains` rows carry them, `Facts::table`'s under the multiplier the venue states (a spread's its legs' one stated multiplier, and the earliest leg's `expiry`). */
            contract: (components["schemas"]["Facts"] | null);
            /**
             * The estimated cost of this order on this row, `null` for a venue whose
             * fee is not measured.
             */
            fee: (string | null);
            /**
             * Which of the provider's feeds quoted `net`, as a `spread:` quote names it; `null` for a provider with
             * one feed, or no quote.
             */
            feed: (string | null);
            /** How [`fill::judge`], the rule the sim fills by, reads the order on the newest closed 1m bar as if placed at its open (the store's, else the bars `get/bars` would answer); `null` for an OCO or where no provider answers bars, a fact beside the venue's and never a refusal. */
            fill: (components["schemas"]["FillPreview"] | null);
            /**
             * A spread's legs' figures off their quoted rows; `null` on one contract
             * or a refused net. Taji models no greek, theoretical value or probability.
             */
            greeks: (components["schemas"]["SpreadGreeks"] | null);
            /** `taji` for a rule naming `judge`, else the row's `capability.activate` for the order; `null` beside `refusal`. */
            held_by?: (components["schemas"]["ActivateHolder"] | null);
            /** Whether the chosen row trades real money. */
            live: boolean;
            /** `net`'s `ask`, what crosses it now. */
            natural: (string | null);
            /** The legs' net as a `spread:` quote answers it. */
            net: (components["schemas"]["NetQuote"] | null);
            /** The order's size at the last close. */
            notional: (string | null);
            /** At expiry in dollars for the order's `qty`, a lone option's at its limit as one leg; `current`, `what_ifs`, `probability` and `win_rate` as `options/payoff` answers them at its three default what-ifs, empty and `null` with no spot or a leg's IV; `null` where the legs' multiplier is unstated (only where Taji's table holds none: an adjusted root), or over more than one expiry. */
            payoff: (components["schemas"]["Payoff"] | null);
            /** `<acct> does not hold <words>`; absent where the row holds them. */
            refusal?: (string | null);
            /** Every bound row, the chosen one included, in link order. */
            rows: components["schemas"]["RouteVerdict"][];
            rule: components["schemas"]["RouteRule"];
            /** The routed row's own estimate. */
            venue: components["schemas"]["VenuePreview"];
            /** The venue's lines verbatim, then Taji's sentences (`multiplier unstated by <provider>: no payoff`, `no provider answers 1m bars for <symbol>: no fill`, `no net quote: <why>`). */
            warnings: string[];
            /** The deciding rule's words alone. */
            why: string;
        };
        /** A price set as an offset from `basis`, counted in `unit`. */
        PriceLink: {
            basis: components["schemas"]["LinkBasis"];
            unit: components["schemas"]["LinkUnit"];
        };
        /** A price set as an offset from `basis`, counted in `unit`. */
        PriceLinkAsk: {
            basis: components["schemas"]["LinkBasis"];
            unit: components["schemas"]["LinkUnit"];
        };
        /** The low and high of a span of bars. */
        PriceRange: {
            /** The highest high over the bars. */
            high: string;
            /** The lowest low over the bars. */
            low: string;
        };
        /**
         * The symbol's price against `price`; `trigger` names what prices it (the
         * venue's default when `None`).
         */
        PriceRule: {
            join: components["schemas"]["Join"];
            /** Taji's judge, as an `on` stop's: set, Taji holds the rule on any venue and never sends it. */
            judge?: (components["schemas"]["Judge"] | null);
            predicate: components["schemas"]["Predicate"];
            /** What the symbol's price is compared with. */
            price: string;
            /** The symbol whose price is watched. */
            symbol: string;
            trigger?: (components["schemas"]["Trigger"] | null);
        };
        /**
         * The symbol's price against `price`; `trigger` names what prices it (the
         * venue's default when `None`).
         */
        PriceRuleAsk: {
            join: components["schemas"]["Join"];
            /** Taji's judge, as an `on` stop's: set, Taji holds the rule on any venue and never sends it. */
            judge?: (components["schemas"]["JudgeAsk"] | null);
            predicate: components["schemas"]["Predicate"];
            /** What the symbol's price is compared with. */
            price: (string | number);
            /** The symbol whose price is watched. */
            symbol: string;
            trigger?: (components["schemas"]["Trigger"] | null);
        };
        PriceScale: (("linear" | "log" | "percent") | "indexed");
        /** A bars dry run's price of one uncovered item. Members in name order, as [`PricedProduct`]'s. */
        PricedBars: {
            /** The device's data budget. */
            budget_usd: string;
            /** Always `false`: no stored span covers the ask. */
            cached: boolean;
            /** What the provider quotes for this item. */
            cost_usd: string;
            /** The series a buy would write. */
            dataset_id: string;
            /** The provider that would answer. */
            provider: string;
            /** What the pull log and the buys held before this one have spent. */
            spent_usd: string;
        };
        /**
         * A dry run's price of a product but bars. Members are in name order, as
         * the JSON map it replaced printed them.
         */
        PricedProduct: {
            /** The device's data budget. */
            budget_usd: string;
            /** A `holdings` quote's download size in bytes, the sum of its sets'; absent on any other product. */
            bytes?: (number | null);
            /** The instrument class asked, its wire word. */
            class: (string | null);
            /** What the provider quotes for the ask. */
            cost_usd: string;
            /** The product word. */
            product: string;
            /** The provider that would answer. */
            provider: (string | null);
            /** A `holdings` quote's 13F sets not yet held; absent on any other product. */
            sets?: (components["schemas"]["SetBytes"][] | null);
            /** What the pull log and the buys held before this one have spent. */
            spent_usd: string;
        };
        /**
         * A `spread:` item of 1 to 4 legs of one expiry, priced and valued at expiry
         * and, off Taji's option model, before it.
         */
        PricedSpread: {
            /** Which of the provider's feeds quoted the legs. */
            feed: (string | null);
            legs: components["schemas"]["QuotedLeg"][];
            /** The shares one contract covers: what turns a per-share price into dollars. */
            multiplier: string;
            /**
             * The signed per-share price the payoff is bought at (`net`, default the
             * mid); a credit is negative.
             */
            net: string;
            /** `net` x `qty` x `multiplier` in dollars; a credit is negative. */
            net_cost: string;
            payoff: components["schemas"]["Payoff"];
            /** Who quoted the legs. */
            provider: string;
            /** Combos. */
            qty: string;
            quote: components["schemas"]["SpreadQuote"];
            /**
             * The underlying's last trade the legs were modelled at; `null` where
             * nothing printed one.
             */
            spot: (string | null);
        };
        /**
         * A contract's vendor probabilities of finishing in the money, out of it and
         * past breakeven at expiry, off historical volatility and (`_iv`) implied.
         */
        Probability: {
            /** Chance of finishing past breakeven at expiry, off historical volatility. */
            be: (string | null);
            /** Chance of finishing past breakeven at expiry, off implied volatility. */
            be_iv: (string | null);
            /** Chance of finishing in the money at expiry, off historical volatility. */
            itm: (string | null);
            /** Chance of finishing in the money at expiry, off implied volatility. */
            itm_iv: (string | null);
            /** Chance of finishing out of the money at expiry, off historical volatility. */
            otm: (string | null);
            /** Chance of finishing out of the money at expiry, off implied volatility. */
            otm_iv: (string | null);
        };
        /** A product's access: the class's words, or `{"delayed": late_s}` where it is late. */
        ProductAccess: (components["schemas"]["Access"] | {
            /** The lag in seconds. */
            delayed: number;
        });
        /** A feature product's shape: what one row is and which columns it needs. */
        ProductShape: ("values" | "profile" | "cells" | "marks");
        /** A plugin's own product, <id>.<name> */
        ProductSlot: string;
        /** What `agent/prompt` did with the question: ran it, steered the running turn with it, or queued it. */
        Prompted: {
            /** The queued message's id. */
            id?: (string | null);
            /** `true` when it waits for the turn's end. */
            queued?: (boolean | null);
            /** The chat's id. */
            session: string;
            /** `true` when the running turn took it as a steer. */
            steer?: (boolean | null);
        };
        /** An agent draft's provenance line. */
        Proposal: {
            /** `PROPOSAL · agent`. */
            chip: string;
            /** The reason the agent gave. */
            rationale: string;
            /** The fixed line shown under an agent draft, not paraphrased. */
            verbatim: string;
        };
        /** How an unfilled bracket's second leg rests, in the words a surface may say: `unverified` is nobody asked, `supervised` a measured refusal. */
        Protection: ("native_pair" | "resting_only" | "supervised" | "unverified");
        /**
         * The protection axis, per asset class -- the facts the residency tier
         * derivation reads, plus the one the supervision loop will. Declared, never
         * probed.
         * `BracketNative` beside `bracket_depth` None/Some(0) is a MALFORMED declaration:
         * representable on purpose -- [`crate::residency::tier`]'s ordered match
         * compiles it to SUPERVISED-ONLY rendering Unverified. No validation here.
         */
        ProtectionCapability: {
            /**
             * Native protective pairs per position; a FLOOR where the ceiling is
             * unverified — under-declaring supervises more, the safe direction.
             * Read for POSITION-anchored plans only: an Order-anchored plan's pairs are
             * per entry order, one each, so there is no per-position ceiling to
             * exhaust ([`crate::residency::compile`]).
             */
            bracket_depth: (number | null);
            /**
             * May two protective orders over the same shares coexist, briefly -- the
             * fact a supervision loop needs before it routes an exit under a
             * full-quantity resident stop.
             */
            duplicate_protective_ok: components["schemas"]["Tri"];
            native_bracket: components["schemas"]["NativeBracket"];
            /** Does a fill on one leg cancel the other, AT THE VENUE. */
            oco: boolean;
            /**
             * Will the venue hold a standalone resting protective? `Yes` asserts
             * UNCONDITIONAL support: every position of this asset class -- every
             * structure (single- or multi-leg), every direction (long or short),
             * every session the venue trades, affirmatively established. A venue whose
             * support is conditional declares `Scoped` and says in what, which the
             * residency compiler resolves per tranche; a venue nobody asked stays
             * `Unverified`. Declaring a qualified `Yes` here makes the residency
             * compiler seat protectives the venue refuses, and the honesty surface lie
             * about crash protection.
             */
            resting_protective: components["schemas"]["RestingProtective"];
        };
        /**
         * The four condition axes venues were measured to differ on -- a CLOSED set.
         * NO `Default` impl, NO `#[non_exhaustive]`, NO `#[serde(default)]` on any
         * field. That is the enforcement mechanism: a new condition axis is a new
         * field, every declaration literal fails to compile, every venue re-attests.
         * A partial scope on the wire fails deserialization loudly rather than
         * widening a `Yes`.
         */
        ProtectiveScope: {
            direction: components["schemas"]["DirectionScope"];
            /** `None` = new protectives may be entered any time the venue is open. */
            entry_window: (components["schemas"]["EntryWindowEt"] | null);
            /**
             * Sessions in which a SEATED **standalone** protective is executable at
             * the venue. Gates executability, never seating (a dormant stop rests).
             * Native-pair seats do NOT read this field -- a bracket's session rule is
             * a property of the ORDER CLASS, and they take the residency compiler's
             * regular-only floor instead.
             */
            sessions: components["schemas"]["SessionSet"];
            structure: components["schemas"]["StructureScope"];
        };
        /**
         * A held series' provenance as a cached `fetch` answers it: the provider that
         * was paid, or the registration that was declared. Members in name order, as
         * the JSON map it replaced printed them.
         */
        ProvenanceRow: ({
            /** What its pulls cost, dollars as a decimal string. */
            cost_usd: string;
            /** The catalog id: `bars:<provider>:<SYMBOL>:<1m|D>:<adjustment>`. */
            dataset_id: string;
            /** The newest pull's UTC second. */
            fetched_at_utc: number;
            /** Each answered pull, with its cost. */
            fetches: components["schemas"]["Fetch"][];
            /** `provider`. */
            origin: "provider";
            /** The provider's wire word. */
            provider: string;
            /** Which tier the price came off, `plan` or `usage`; `null` where the provider has none or its probe never answered. */
            tier: (string | null);
            /** The provider's own name for the dataset, `null` where it has none. */
            vendor_dataset: (string | null);
        } | {
            /** When a row becomes knowable, `null` for a `file`. */
            available: (components["schemas"]["Available"] | null);
            /** The value columns in the input's order; empty for a `file`. */
            columns: string[];
            /** Zero: a registration costs nothing, as a decimal string. */
            cost_usd: string;
            /** `series:<name>@<N>`. */
            dataset_id: string;
            /** The UTC second it was registered. */
            fetched_at_utc: number;
            /** How it was made, a word recorded and never executed; `null` where not given. */
            how: (string | null);
            kind: components["schemas"]["DatasetKind"];
            /** The name it was registered under, the `<name>` of `series:<name>`. */
            name: string;
            /** `custom`. */
            origin: "custom";
            /** The input file's own hash. */
            sha256: string;
            /** Where the data came from, a word recorded and never executed. */
            source: string;
            /** Where it was fetched from, a word recorded and never executed; `null` where not given. */
            url: (string | null);
            /** The registration's version; the same bytes re-declared are the next. */
            version: number;
        });
        /** One provider that reads an item's class of bars, as a bars `status` names it. */
        ProviderCandidate: {
            /** The adjustment it answers on, a `get/bars` word. */
            basis: string;
            /** The provider's word. */
            provider: string;
            /** Where it does not serve: the hub's word (`not_linked`, `vault_locked`, the basis it lacks, `delayed`, `not_served`); else absent. */
            reason?: string;
            /** Whether it serves the item, timeframe and adjustment asked. */
            serves: boolean;
            /** Its plan's access to the class's bars: `realtime`, `delayed`, `history`, `refused` or `unknown`. */
            tier: string;
        };
        /** A provider's line on its page. */
        ProviderLine: {
            /** One sentence, its manifest's `about`. */
            about: string;
            /** The id its manifest declares. */
            provider: string;
        };
        /** How a question is answered. */
        QuestionAction: ("accept" | "decline" | "cancel");
        /** The answer a question was given. */
        QuestionAnswered: {
            action: components["schemas"]["QuestionAction"];
            /** With `accept`: the answer, keyed by the question's properties. */
            content?: ({ [key: string]: unknown } | null);
        };
        /** A past question asked again, the chat going on from before it. */
        QuestionEdit: {
            /** The question, 0-based, as `/ws/agent`'s `prompt`s and replayed `user_message_chunk` runs count them. */
            at: number;
            /** As `prompt`'s. */
            mentions?: (components["schemas"]["Mention"][] | null);
            /** The chat's id. */
            session: string;
            /** The question asked again; not blank. */
            text: string;
        };
        /** When a question asked mid-turn lands. */
        QuestionTiming: ("now" | "next");
        /** A queued message of a chat. */
        QueuedMessage: {
            /** The queued message's id, as `prompt` and the `queue` frame name it. */
            id: string;
            /** The chat's id. */
            session: string;
        };
        /** The body of `ui/quit`. */
        QuitAsk: {
            /**
             * Stop what `GET /read/busy` reads `held` too; absent `false`, 409
             * `holds_exits` while anything is. The `agent` token's is 403 `scope`.
             */
            stop_exits: (boolean | null);
        };
        /** What `ui/quit` answers before the process ends. */
        Quitting: {
            /** Always `true`. */
            quit: boolean;
        };
        /** The side of a quote a judge reads: `bid`, `ask` or `mid`, halfway between them. */
        QuoteSide: ("bid" | "ask" | "mid");
        /** One leg of a priced spread: its quoted chain row. */
        QuotedLeg: {
            instrument: components["schemas"]["Instrument"];
            /** How many of this leg one spread holds, the item's `buy:<ratio>:`. */
            ratio: number;
            row: components["schemas"]["ChainRow"];
            side: components["schemas"]["Side"];
            /**
             * (ask - bid) / mid x 100 as a chain row's, at its column's 10 places;
             * `null` without both sides.
             */
            spread_pct: (string | null);
        };
        /** A chart pane's visible window, beside the window's own `pan`. */
        RangePick: {
            /** The window's start time in UTC seconds (inclusive). Must be at or after the first loaded bar's time. */
            from: number;
            /** Whether the window's last move was a pan, the one move older history is read on: within a viewport of the oldest bar. */
            pan: boolean;
            /** The numeric id of the chart pane to navigate, as learned from the chart read model. */
            pane_id?: number;
            /** The window's end time in UTC seconds (inclusive). Must be at or after `from` and at or before the last loaded bar's time. Equal to `from` shows a single bar. */
            to: number;
        };
        /** A pane's volume profile over a range of its bars. */
        RangeProfile: {
            /** The first bar's time in the range, UTC seconds; `null` over none. */
            from: (number | null);
            /** `null` with no bars or no volume. */
            profile: (components["schemas"]["VolumeProfile"] | null);
            /** The last bar's time in the range, UTC seconds; `null` over none. */
            to: (number | null);
        };
        /** A rate limit: a login's requests per window, or its open streams. */
        RateLimit: {
            /** Where the quota comes from: `venue` (a reply's counters seat it), `published` (the seeded quota), `learned` (a quota set at runtime on a scope seeded with none), `unbounded` or `failed_only` (only failed requests count). */
            basis: string;
            /** The Unix second `used` reaches 0, `null` at 0 and for a `cap` or `symbols`. */
            clears_utc: (number | null);
            /** Writes charged past the quota, so `used` may exceed `quota`. */
            debt: number;
            /** What the scope serves: `bars`, `quotes`, `depth`, `chains`, `orders`, `account`, ... */
            draws: string[];
            /** The Unix second one more request is admitted, `null` when now. */
            frees_utc: (number | null);
            /** The Unix second the venue's hold (a 429) ends, else `null`. */
            held_until_utc: (number | null);
            /** `rate` (a sliding window of `window_s` seconds), `cap` (streams or symbols open at once) or `symbols` (one multiplexed stream's distinct symbols now). */
            kind: string;
            /** The scope's own name, the vendor's word for the budget or cap (`quotes`, `orders`). */
            name: string;
            /** `null` where nothing bounds it now. */
            quota: (number | null);
            /** Requests spent in the window for a `rate`; streams or symbols open now for a `cap` or `symbols`. */
            used: number;
            /** Seconds in a `rate` window, `null` for a `cap` or `symbols`. */
            window_s: (number | null);
        };
        /** Every login's rate scopes. */
        RateLimits: {
            /** One row per login holding a rate scope this run, by provider then login; a key unlinked this run stays listed until a restart. */
            logins: components["schemas"]["LoginRateLimits"][];
        };
        /** `/ws/live`'s `rate_limits`, compared once a second: the first lists every login, each later one only the logins whose rows changed and a login gone as its row with `limits: []`. */
        RateLimitsChanged: {
            /** Every login on the socket's first, then those whose rows changed or went. */
            logins: components["schemas"]["LoginRateLimits"][];
            /** `rate_limits`. */
            type: "rate_limits";
        };
        /** The data products Taji reads today, off each source's `READS`. */
        Reads: {
            /** Products Taji asks of it for a span. */
            history: string[];
            /** Products Taji streams from it. */
            live: string[];
            /** The `more` words it sends. */
            more: string[];
            /** A now ask, answered on request. */
            realtime: string[];
        };
        /** The recording `ui/snapshot` wrote. */
        Recorded: {
            /** The directory it went in. */
            dir: string;
            /** What it wrote there, relative to `dir`. */
            files: string[];
        };
        /** Where the app's state is recorded. */
        Recording: {
            /** An absolute path, created if it is not there: the recording goes in it. The client is not in the app's working directory, so a relative path would land somewhere neither named. */
            dir: string;
        };
        /**
         * Rectangle — an axis-aligned box spanning two opposite corners. `a` / `b` are
         * [`Anchor::TimePrice`]; the box is the min/max bounds of the two.
         */
        RectangleV1: {
            /** One corner, as a time/price anchor (`{"kind":"time_price","time":<utc_seconds>,"price":<price>}`). The rectangle is the axis-aligned bounding box of the two corners, so corner order does not matter. */
            a: components["schemas"]["Anchor"];
            /** The opposite corner, as a time/price anchor (same shape as `a`). */
            b: components["schemas"]["Anchor"];
        };
        /** What `link/venue/redirect` answers: the pasted URL was handed to the sign-in in flight. */
        RedirectHanded: {
            /** Always `true`. */
            redirect: boolean;
        };
        /** A refresh of the venue's state that failed. */
        RefreshFailure: {
            /** An ISO 8601 UTC time. */
            at: string;
            /** The failure's words. */
            why: string;
        };
        /** Every refusal's body: further members are the ones its row names. */
        Refusal: {
            /** What was refused, as a code. */
            error: components["schemas"]["Code"];
            /** The words that say what to change. */
            reason: string;
        };
        /** One refusal a route may answer. */
        RefusalCode: {
            /** Its `error`. */
            code: components["schemas"]["Code"];
            /** Its HTTP status. */
            status: number;
        };
        /** The rows a route's refusal names. */
        RefusedRows: (components["schemas"]["RouteVerdict"][] | string[]);
        /**
         * What the register answers, the same for a fresh write and for bytes already
         * held: the id a reader pins, and the span it covers.
         */
        Registered: {
            /** The id a reader pins. */
            dataset_id: string;
            /** The first row's time, UTC seconds. */
            from_utc: (number | null);
            /** Rows held. */
            rows: number;
            /** The content's hash. */
            sha256: (string | null);
            /** The last row's time, UTC seconds. */
            to_utc: (number | null);
            /** The name's version; a changed content takes the next. */
            version: (number | null);
        };
        /** A table or a file the agent declares as its own data. */
        Registration: {
            /** When a row becomes knowable; required for `bars` and `series`, with no default. */
            available: (components["schemas"]["AvailableAsk"] | null);
            /** The value columns to keep, else every column but the timestamp and the availability one. */
            columns: (string[] | null);
            /** The Desk the registration is made against: a relative `path` is read from its directory. */
            desk_id: string;
            /** How it was made, a word: recorded, never executed. */
            how: (string | null);
            /** What the dataset is: `bars` (the five bar columns), `series` (any numbers) or a `file`, hashed and never served. */
            kind: components["schemas"]["DatasetKind"];
            /** The dataset's name, 1 to 64 of `[a-z0-9_-]`; the `series:<name>` item. */
            name: string;
            /** The file: absolute, or relative to the desk (one that climbs out is refused). */
            path: string;
            /** Where the data came from, a word: recorded, never executed. */
            source: string;
            /** Where it was fetched from, a word: recorded, never executed. */
            url: (string | null);
        };
        /** What `groups/{create,update,split,merge}` answer once the holder has. */
        Regrouped: {
            /** The ids of the groups the edit left; `[]` where it left none. */
            ids: string[];
        };
        /** Every record re-sealed under a new backup password. */
        Rekeying: {
            /** The backup password now; blank is 400, absent or `null` 409 `wrong password`. */
            current?: (string | null);
            /** The new backup password; blank is 400. */
            password: string;
        };
        /** Another route's answer, relayed as that route gave it: its own row declares its type. */
        Relayed: unknown;
        /** A newer release than this kernel, as the update page names it. */
        Release: {
            /** Its version, three dotted numbers. */
            version: string;
        };
        /** A phone a passkey paired. */
        RemoteDevice: {
            /** The kernel's id for it, 16 hex characters. */
            id: string;
            /** The name the phone gave. */
            name: string;
            /** UTC seconds it paired at. */
            paired_utc: number;
            /** UTC seconds of its passkey's last sign-in. */
            seen_utc: number;
            /** Its open sessions, newest sign-in first. */
            sessions: components["schemas"]["RemoteSession"][];
            /** The passkey's BS flag: it also opens Taji from that account's other devices. */
            synced: boolean;
        };
        /** `POST /verb/remote/forget`'s body. */
        RemoteForget: {
            /** The phone's id, as `GET /read/remote` lists it. */
            device: string;
        };
        /** `GET /read/remote`: the arm and the phones paired through it; never a code. */
        RemoteNode: {
            devices: components["schemas"]["RemoteDevice"][];
            /** Why the arm last failed, its sentence or else its refusal word; `null` once it links. */
            error: (string | null);
            /** UTC seconds the arm's sign-in lapses at, where it does. */
            expires_utc: (number | null);
            /** The public host the phone opens, once linked. */
            host: (string | null);
            /** A page the user opens to go on linking (a sign-in, a consent), while `linking`. */
            open: (string | null);
            /** The account the arm signed in as, once linked. */
            owner: (string | null);
            /**
             * Where the arm stands: `unset` before any link, `linking`, `on` serving the
             * phone's door, `reconnecting` while the arm starts its serving again (the
             * door kept open, `error` why), `off` once its serving ended.
             */
            state: ("unset" | "linking" | "off" | "on" | "reconnecting");
            /** The arm's name (`Tailscale`). */
            via: string;
        };
        /**
         * What `POST /verb/remote/link` answers, as `channels/link` does: the live
         * code, and the QR's URL carrying it in its fragment so no log holds it.
         */
        RemotePairCode: {
            /** `https://<host>/app/#pair=<code>`, what the QR carries. */
            hint: string;
            /** The code a person types on the pairing page. */
            pair: string;
        };
        /** One sign-in's chain of device tokens, each step-up's inheriting it; listed while one is live. */
        RemoteSession: {
            /** Its sign-in's `User-Agent`, at most 256 bytes; `null` where none was sent. */
            agent: (string | null);
            /** It signed in from a Home Screen app, not a browser tab. */
            app: boolean;
            /** It is the session of the token this read came with, on the phone's door; on the window's, never. */
            current: boolean;
            /** The kernel's id for it, 16 hex characters; never a token. */
            id: string;
            /** Its last request's source address, as the arm told it; `null` where it told none. */
            ip: (string | null);
            /** UTC seconds of its last request. */
            seen_utc: number;
            /** UTC seconds of the pairing or sign-in that opened it. */
            signed_in_utc: number;
            /** How its last request came; `null` where the arm told none. */
            via: ("internet" | "tailnet" | null);
        };
        /** `POST /verb/remote/sign_out`'s body. */
        RemoteSignOut: {
            /** The session's id, as `GET /read/remote` lists it. */
            session: string;
        };
        /**
         * The Trigger: Once only, or Every time (at most once a minute
         * while the condition holds).
         */
        Repeat: ("once" | "every");
        /** Whether the venue re-prices a working equity order of each shape in place. */
        Replace: {
            /** A limit. */
            lmt: components["schemas"]["Tri"];
            /** A stop, `No` where no standalone stop rests at the venue. */
            stp: components["schemas"]["Tri"];
        };
        /** The user's words and the agent's diagnosis of a problem or a wish. */
        Report: {
            /** The Desk `tree/` is of, by its id on `GET /read/desks`; else the active one. */
            desk_id: (string | null);
            /** The agent's diagnosis, labelled as its own in the report. */
            diagnosis: (string | null);
            /** Whether the report is a problem or a wish. */
            kind: components["schemas"]["ReportKind"];
            /** The user's own words, verbatim; blank is 400. */
            words: string;
        };
        /** One linked account as a report names it. */
        ReportAccount: {
            /** Whether the account's state is `bound`. */
            bound: boolean;
            /** The account's handle, `<venue>_<paper|live>_<last four>` (`taji_sim` for the in-process book). */
            handle: string;
            /** Why it is not bound, `null` while it is. */
            reason: (string | null);
        };
        /** One row of the report list. */
        ReportEntry: {
            /** When it was written, RFC 3339 UTC. */
            at_utc: string;
            /** What its directory holds. */
            bytes: number;
            /** The report's id, its directory's name. */
            id: string;
            kind: components["schemas"]["ReportKind"];
            /** The site's receipt, `null` until `report/send` lands it. */
            receipt: (string | null);
            /** When the site took it, `null` until `report/send` lands it. */
            sent_at: (string | null);
        };
        /** What a report is. */
        ReportKind: ("issue" | "suggestion");
        /** One report as read: its `report.json` and whether it was sent. */
        ReportRecord: {
            /** Each linked account's handle, whether it is bound and why not, never a secret. */
            accounts: components["schemas"]["ReportAccount"][];
            /** When it was written, RFC 3339 UTC to the millisecond. */
            at_utc: string;
            /** When this process took `taji.lock`, `null` before it has. */
            booted_at: (string | null);
            /** The Desk `tree/` is of, `null` with none. */
            desk_id: (string | null);
            /** The agent's diagnosis, `null` with none. */
            diagnosis: (string | null);
            /** The report's id, its directory's name: the time it was written and three random bytes. */
            id: string;
            /** This install's id, minted on first need and never rewritten. */
            install_id: string;
            kind: components["schemas"]["ReportKind"];
            /** The operating system and architecture. */
            os: string;
            /** The site's receipt. */
            receipt: (string | null);
            /** When the site took it, RFC 3339 UTC to the millisecond. */
            sent_at: (string | null);
            /** The kernel's version. */
            version: string;
            /** The user's own words, verbatim. */
            words: string;
        };
        /** A report written. */
        ReportWritten: {
            /** Its size in bytes. */
            bytes: number;
            /** What it holds, relative to `path`, `report.json` first. */
            files: string[];
            /** `<at_utc>-<6 hex>`, the directory's name under `reports/`. */
            id: string;
            /** The directory, absolute. */
            path: string;
        };
        /** Every report under the state dir, newest first, `[]` with none. */
        Reports: components["schemas"]["ReportEntry"][];
        /** A working order re-priced: its entry, or with `leg` that exit of `tranche`. */
        Repricing: {
            /** `take` or `stop`: that exit moves, absent the entry. A plan leg's order ignores it. */
            leg: (components["schemas"]["ExitKind"] | null);
            /** The live-intent rule, per order: `true` acts on a live account, 409 `not_live` on a paper or sim one; absent or `null` is `false`, 409 `live_intent` on a live one. */
            live: (boolean | null);
            /** As [`OneClick`]'s. */
            one_click: (boolean | null);
            /** The new price. */
            price: (string | number);
            /** Whose leg, absent 0; without `leg` 400 `tranche names a leg's; add leg`. A plan leg's order ignores it. */
            tranche: (number | null);
        };
        /**
         * Will the venue hold a standalone resting protective, and under what
         * conditions. The scope is a variant PAYLOAD rather than a field beside the
         * answer, so "a `Yes` without its scope" is unrepresentable and the two can
         * never drift apart.
         */
        RestingProtective: (("No" | "Unverified") | "Yes" | {
            Scoped: components["schemas"]["ProtectiveScope"];
        });
        /** What `data/cache/set` answered: the quote of a dry run, else the handle with its target written. */
        Retained: (components["schemas"]["RetentionQuote"] | components["schemas"]["Handle"]);
        /** How far back a handle is kept. */
        Retention: {
            /** Answer what reaching back to `target_from` would take and write nothing. */
            dry_run: (boolean | null);
            /** A handle's `id` off `data/cache`. */
            id: string;
            /** The first day to keep, `YYYY-MM-DD`: not after the handle's `held_from`, not before its `reach_from`. */
            target_from: string;
        };
        /** What reaching back to `target_from` would take, nothing written. */
        RetentionQuote: {
            /** `sessions` x `symbols` x the rows a session takes, at the measured bytes a stored row takes. */
            bytes: number;
            /** The handle's `id`. */
            id: string;
            /** The slowest linked free source's requests to fetch that many rows; `null` where none is. */
            minutes: (number | null);
            /** The weekdays from `target_from` to `held_from`; holidays fall inside the estimate. */
            sessions: number;
            /** The symbols the handle holds. */
            symbols: number;
        };
        /** How far an algo trades price for speed. */
        RiskAversion: ("get_done" | "aggressive" | "neutral" | "passive");
        /**
         * What `GET /` answers. [`RootSource::root_reply`] writes it piece by piece,
         * with no [`Value`] of the whole, so this type is its schema alone, held to
         * those bytes by `conforms`.
         */
        Root: ({
            /** The active Desk's id, `null` with no Desk. */
            active: (string | null);
            /** `GET /read/agent` less `hands`. */
            agent: components["schemas"]["AgentRegistration"];
            /** As `GET /read/busy` reads it. */
            busy: components["schemas"]["Running"];
            /** What history is reachable. */
            data: components["schemas"]["Data"];
            /** The active Desk's whole tree ([`Tree::snapshot`]), `null` with no Desk. */
            desk: (components["schemas"]["Node"] | null);
            desks: components["schemas"]["Desks"];
            /** What is linked. */
            link: components["schemas"]["Link"];
            /** As `GET /read/plugins` reads it. */
            plugins: components["schemas"]["Plugins"];
            /**
             * One node per bound account keyed by handle (`taji_sim` among them), each
             * `{account, orders, draft, plans, capability, fills, ticket}` as its
             * `read/trading/<acct>/<path>` answers; `null` with no book and never a
             * default row (a client picks a handle off `link.accounts`).
             */
            trading: ({ [key: string]: components["schemas"]["Node"] } | null);
            /** The window's own state. */
            ui: components["schemas"]["WindowState"];
            /**
             * A newer release while the update page names one (three dotted numbers
             * compared as numbers; asked at boot and every 24 h, sending nothing about
             * the user, and never under `TAJI_NO_UPDATE_CHECK=1`), else `null`; framed
             * `changed update` when it moves and read alone at `GET /read/update`.
             */
            update: (components["schemas"]["Release"] | null);
            /**
             * This kernel's own (`taji::VERSION`), which every answer's head also
             * carries as `x-taji-version`.
             */
            version: string;
        } & { [key: string]: unknown });
        /** One round trip. Decimals as text. */
        RoundTrip: {
            /** `None` while open. */
            closed_at: (number | null);
            /** The desk of `owner`'s seat; `None` on any other owner. */
            desk_id: (string | null);
            /** Quantity-weighted, `None` when any part of the side is unpriced. */
            entry_price: (string | null);
            /** Quantity-weighted over the exit side; `null` while open or when any part of the side is unpriced. */
            exit_price: (string | null);
            /**
             * Σ the fills' stated fees, a positive cost, a flip's split by quantity
             * between its two trades; `None` when none states one.
             */
            fees: (string | null);
            /** Execution ids, oldest first; a flip's fill is in both trades. */
            fills: string[];
            /**
             * The first fill's execution id; `seed:<instrument>:<at>` for a trade
             * that opened on a lot no fill moved (the anchor's seed, an adoption).
             */
            id: string;
            instrument: components["schemas"]["Instrument"];
            /** UTC seconds of the last write to the trade's lot. */
            last_at: number;
            /** `None` on a trade opened by a lot older than the journal. */
            opened_at: (number | null);
            /**
             * Who placed the first of its fills an owner is known for, as
             * `projection::source_key` spells one (`human`, `agent:<id>`,
             * `seat:<desk>/<name>`); `None` on a trade the venue's own fills
             * alone make (placed outside Taji) and on a seed's.
             */
            owner: (string | null);
            /** Gross, as `realized` is; `None` when a closing fill booked none. */
            pnl: (string | null);
            /** The entry side's quantity. */
            qty: string;
            /** Percent move from `entry_price` to `exit_price`, signed so a profit is positive on a `short` too; `null` without either price. */
            return_pct: (string | null);
            /** `long` or `short`. */
            side: string;
            /** The instrument's id: the symbol, or the OCC-21 compact id of an option. */
            symbol: string;
        };
        /** An account's round trips, newest first by `last_at`, cut to a `limit`. */
        RoundTrips: {
            rows: components["schemas"]["RoundTrip"][];
            /** How many there were before the cut. */
            rows_total: number;
        };
        /** One route an agent can find, as `GET /read/routes` lists it. */
        Route: {
            /** The header cell's Answer verbatim; a chart `<tool>` row's is the tool's description, a newline, the cell's Answer; a data product's or a plugin product's then a line `Columns: <name> <type>, …`, `?` after a nullable one. */
            doc: string;
            /** Which tool calls it; absent on a `GET` under `/ws/`, `/app/` or `/plugin/`, which no tool calls. */
            effect?: components["schemas"]["Effect"];
            method: components["schemas"]["Method"];
            /** The id of the plugin that adds it. */
            plugin?: string;
            /** The refusals its header row names; any route may also answer the `Catalog`'s `refusals`. */
            refusals: components["schemas"]["RefusalCode"][];
            /** The path as the header table spells it (`<x>` binds a segment); a plugin verb's `{x}` is spelled `<x>`. */
            route: string;
            /** The input schema: a core `POST`'s JSON body with `$ref`s to `#/components/schemas/<Name>` in `GET /read/openapi`; a plugin verb's; a core data read's typed query words; a plugin product's `{symbols, from, to, limit, provider}` and its words, each `{}`. */
            schema?: components["schemas"]["Schema"];
            /** The tokens the route admits. */
            scopes: components["schemas"]["Scope"][];
            /** Its first clause, at most 160 chars. */
            summary: string;
        };
        /**
         * What `orders/<class>/route` answers: where the order would land, and who
         * on that row holds its `activate` rules.
         */
        RouteAnswer: {
            /** The chosen row's handle. */
            account: string;
            /** The user's own name for the chosen row. */
            alias: string;
            /**
             * The estimated cost of this order on this row, `null` for a venue whose
             * fee is not measured.
             */
            fee: (string | null);
            /** `taji` for a rule naming `judge`, else the row's `capability.activate` for the order; `null` beside `refusal`. */
            held_by?: (components["schemas"]["ActivateHolder"] | null);
            /** Whether the chosen row trades real money. */
            live: boolean;
            /** `<acct> does not hold <words>`; absent where the row holds them. */
            refusal?: (string | null);
            /** Every bound row, the chosen one included, in link order. */
            rows: components["schemas"]["RouteVerdict"][];
            rule: components["schemas"]["RouteRule"];
            /** The deciding rule's words alone. */
            why: string;
        };
        /** A route's refusal as its body reads, beyond the envelope. */
        RouteRefusal: {
            /** The refusal's code, such as `account`, `not_bound`, `ambiguous`, `no_route` or `account_required`. */
            error: components["schemas"]["Code"];
            /** `ambiguous`'s two holders. */
            holders?: (string[] | null);
            /** The refusal in a sentence. */
            reason: string;
            /** `no_route`'s verdict per row, or `account_required`'s bound handles. */
            rows?: (components["schemas"]["RefusedRows"] | null);
        };
        /** Which rule decided a route. */
        RouteRule: ("named" | "owner" | "prefer" | "auto" | "explicit");
        /** A row's part in a route. */
        RouteStanding: ("chosen" | "passed" | "skipped");
        /**
         * One bound row's part in a route: `chosen`, `passed` (it qualified and
         * lost; `reason` says to what) or `skipped` (it cannot take the order;
         * `reason` says why). `fee` is the row's estimate, `None` on a skipped row or
         * one whose fee is not measured.
         */
        RouteVerdict: {
            /** The row's handle. */
            account: string;
            /** The user's own name for the row. */
            alias: string;
            /** The estimated cost of this order on this row, `null` on a skipped row or one whose fee is not measured. */
            fee: (string | null);
            /** `null` on the chosen row; a passed row's what it lost to (`account named: <acct>`, `<acct> owns it`, `link.prefer names <acct>`, `fee $0 tie: link order`, `fee $0.65 > $0`, `fee not measured`, `the sim row only when nothing else is`), a skipped row's why it cannot take the order. */
            reason: (string | null);
            verdict: components["schemas"]["RouteStanding"];
        };
        /** Whether the router may choose an account. */
        Routing: ("auto" | "explicit");
        /** Whether the router may choose a live row for an order that names no account. */
        RoutingConsent: {
            /** The click is the consent; a paper or sim row takes it and stays approved. */
            approved: boolean;
        };
        /**
         * One activation rule. Untagged: its keys pick its kind, so a price rule
         * written before the others reads as one; no kind's keys are a subset of
         * another's, so a rule missing a key is an error, never another kind.
         */
        Rule: (components["schemas"]["PriceRule"] | components["schemas"]["VolumeRule"] | components["schemas"]["ChangeRule"] | components["schemas"]["MarginRule"] | components["schemas"]["FillRule"]);
        /**
         * One activation rule. Untagged: its keys pick its kind, so a price rule
         * written before the others reads as one; no kind's keys are a subset of
         * another's, so a rule missing a key is an error, never another kind.
         */
        RuleAsk: (components["schemas"]["PriceRuleAsk"] | components["schemas"]["VolumeRuleAsk"] | components["schemas"]["ChangeRuleAsk"] | components["schemas"]["MarginRuleAsk"] | components["schemas"]["FillRuleAsk"]);
        /** The increment a price moves in from `from` up. */
        Rung: {
            /** The price from which `increment` applies, up to the next rung's. */
            from: string;
            /** The tick: the step a price moves in on this rung. */
            increment: string;
        };
        /** What Quit would stop; each `[]` with none. */
        Running: {
            /**
             * One line per exit, held order and walking chase Taji works itself,
             * which stop until Taji is open again: `AAPL stop 182.50 on rh-main`.
             */
            held: string[];
            /** One name per running thing as its plugin names it. */
            running: string[];
        };
        /**
         * A scale ladder: `level_size` shares at the limit, then each next level
         * `increment` further off; the other fields are the venue's extended scale.
         */
        Scale: {
            /** Seconds between price adjustments. */
            adjust_interval_secs?: (number | null);
            /** The amount the ladder's price adjusts by every `adjust_interval_secs`. */
            adjust_value?: (string | null);
            /** The ladder restarts once all of it has filled and been taken off. */
            auto_reset?: boolean;
            /** How far each level is from the one before it. */
            increment: string;
            /** The initial quantity to fill, in shares. */
            init_fill_qty?: (number | null);
            /** The ladder's initial position, in shares. */
            init_position?: (number | null);
            /** Shares at the first level. */
            level_size: number;
            /** A filled level's profit-taking order this far off its price. */
            profit_offset?: (string | null);
            /** The venue adjusts the position by a random percent. */
            random_percent?: boolean;
            /** Each level after the first; `level_size` when `None`. */
            sub_level_size?: (number | null);
        };
        /**
         * A scale ladder: `level_size` shares at the limit, then each next level
         * `increment` further off; the other fields are the venue's extended scale.
         */
        ScaleAsk: {
            /** Seconds between price adjustments. */
            adjust_interval_secs?: (number | null);
            /** The amount the ladder's price adjusts by every `adjust_interval_secs`. */
            adjust_value?: (string | number | null);
            /** The ladder restarts once all of it has filled and been taken off. */
            auto_reset?: boolean;
            /** How far each level is from the one before it. */
            increment: (string | number);
            /** The initial quantity to fill, in shares. */
            init_fill_qty?: (number | null);
            /** The ladder's initial position, in shares. */
            init_position?: (number | null);
            /** Shares at the first level. */
            level_size: number;
            /** A filled level's profit-taking order this far off its price. */
            profit_offset?: (string | number | null);
            /** The venue adjusts the position by a random percent. */
            random_percent?: boolean;
            /** Each level after the first; `level_size` when `None`. */
            sub_level_size?: (number | null);
        };
        /**
         * The Notification schedule, in the display timezone (`ui/display_tz`): `24/7`,
         * `weekdays`, `working` (Mo-Fr 09:00-18:00), or days and a `HH:MM` span (one
         * past midnight when `to` is before `from`, the whole day when equal).
         */
        Schedule: (components["schemas"]["Hours"] | {
            days: components["schemas"]["Weekday"][];
            /** The span's start, `HH:MM`. */
            from: string;
            /** The span's end, `HH:MM`; before `from` it runs past midnight. */
            to: string;
        });
        Schema: (Record<string, never> | boolean);
        /**
         * Who is calling, one per-launch token each: `local` the window's main
         * process, `taji-link` and scripts, `agent` the MCP bridge, `page` the
         * window's page, `sheet` its sheet.
         */
        Scope: ("local" | "agent" | "page" | "sheet");
        /** Which env records of a venue are held. */
        Sealed: {
            /** Whether the live env's record is sealed. */
            live: boolean;
            /** Whether the paper env's record is sealed. */
            paper: boolean;
        };
        /** An account row a link just sealed, as `link.accounts` reads it now. */
        SealedAccount: {
            /** Whether `state` is `bound`. */
            bound: boolean;
            /** The handle, as `link.accounts` names the row. */
            id: string;
            /** Why the row is not bound, one line; `null` when it is. */
            reason: (string | null);
            /** True on a bound row the root it replaces held while a carry reboot flies. */
            settling: boolean;
            state: components["schemas"]["AccountState"];
        };
        /** A vault sealed for the first time. */
        Sealing: {
            /** `true` seals a device slot too, the kernel asking the device first. */
            device: boolean;
            /** The backup password to seal under; absent or `null` mints one. Blank is 400. */
            password?: (string | null);
        };
        /** One symbol's seasonals: each year's closes against the share of the year gone. */
        Seasonals: {
            /** The item as `get/bars` takes it (`equity:AAPL`). */
            symbol: string;
            /** Newest first; empty with no bars. */
            years: components["schemas"]["Year"][];
        };
        /**
         * One provider's stretch of a stitched part (composed bars, a tick span over
         * days), `[from_utc, to_utc)`.
         */
        Segment: {
            /** The stretch's start, Unix seconds, inclusive. */
            from_utc: number;
            /** Who answered this stretch. */
            provider: string;
            /** The stretch's end, Unix seconds, exclusive. */
            to_utc: number;
        };
        /** The report to send off the machine. */
        Sending: {
            /** The report's id, as `GET /read/reports` serves it. */
            id: string;
        };
        /** A registered `series:<name>` column bound to a chart pane as an indicator. */
        SeriesAddition: {
            /** The table's column to draw; may be left out only where the table carries one. */
            column: (string | null);
            /** The registered series dataset, `series:<name>`. */
            dataset: string;
            /** The chart pane's numeric id. */
            pane_id: number;
        };
        /** A registered column drawn on a pane as an indicator. */
        SeriesBinding: {
            /** The column drawn. */
            column: string;
            /** `series:<name>`. */
            dataset: string;
            /** The dataset version the last bind resolved, which moves when the name is registered again. */
            dataset_id: string;
            /** The binding's id, a UUID. */
            id: string;
            /** The indicator node it reads its values at, so `get/indicators` carries it like any other binding. */
            node: string;
            /** The pane it is drawn on. */
            pane_id: number;
        };
        /** A Desk's bound registered columns. */
        SeriesBindings: components["schemas"]["SeriesBinding"][];
        /**
         * One registered column bound to a pane, as `desk.json` holds it: what to
         * draw and where. The dataset is named, never pinned by id — a re-registration
         * of the same name is the row's new version.
         */
        SeriesRecord: {
            /** The dataset's column drawn. */
            column: string;
            /** `series:<name>`. */
            dataset: string;
            /** The binding's id, a UUID. */
            id: string;
            /** The pane the column is drawn in. */
            pane_id: number;
        };
        /** A bound series row to remove from a Desk. */
        SeriesRemoval: {
            /** The bound row's own UUID. */
            id: string;
        };
        /**
         * Which venue's session calendar a seat's time alerts schedule against.
         *
         * # What the CME arm differs by
         *
         * CME **trades on seven NYSE holidays**: MLK Day, Presidents' Day, Memorial Day, Juneteenth,
         * Independence Day, Labor Day and Thanksgiving all run a shortened RTH to 13:00 ET while NYSE is
         * shut. Under the NYSE calendar those dates are not session days at all, so `next_fire` scans
         * PAST them — a futures seat holding a position on Memorial Day would receive no flatten
         * alert that day.
         *
         * | NYSE says | CME RTH |
         * |---|---|
         * | `FullSession` | 09:30-16:15 ET |
         * | `EarlyClose` (13:00) | 13:15 ET |
         * | `Holiday`, one of the seven above | TRADES, shortened to 13:00 ET |
         * | `Holiday`: New Year's Day / Good Friday / Christmas | closed |
         * | `Holiday`: a one-off national closure | closed |
         * | `Weekend` | closed |
         *
         * # Where each figure comes from
         *
         * The holiday transform is measured, not assumed: a day-by-day measurement of NQ continuous
         * 1-minute bars, 2017-04-03..2026-06-11, joined against the NYSE holiday fixture. The full
         * day's 16:15 ET close (08:30-15:15 CT) is the `us_regular` session on ES, YM, ZN, 6E, CL, GC
         * and CME:BTC1!.
         *
         * A `MarketDay` variant this module has not measured REFUSES rather than picking a plausible
         * treatment: the CME arm returns `None`/`false` only for days it knows are closed.
         */
        SessionCalendar: ("us-equities" | "cme-equity-index-futures" | "cme-globex" | "cme-grains" | "cme-crypto" | "cme-livestock");
        /** One session day. */
        SessionDay: {
            /** The regular session's close, a UTC second. */
            close_utc: number;
            /** `yyyy-mm-dd`. */
            date: string;
            /** A close before the calendar's full day's. */
            early: boolean;
            /** The extended session's close; `null` where `ext_open_utc` is. */
            ext_close_utc: (number | null);
            /**
             * The extended session's open (on CME the Globex day); `null` for an index, an
             * option and a one-session root.
             */
            ext_open_utc: (number | null);
            /** The regular session's open, a UTC second. */
            open_utc: number;
        };
        /**
         * Which of the five sessions a fact holds in. A bool per session rather than
         * a set type: the axis is closed, so a field per session is the whole
         * vocabulary and a missing one fails to compile at every declaration site.
         */
        SessionSet: {
            /** Holds in the `24h` session: every hour of the 24/5 week. */
            "24h": boolean;
            /** Holds in the `extended` session. */
            extended: boolean;
            /** Holds in the post-market alone, 16:00-20:00 ET. */
            post: boolean;
            /** Holds in the pre-market alone, 08:00-09:30 ET. */
            pre: boolean;
            /** Holds in the `regular` session. */
            regular: boolean;
        };
        /**
         * One held `[from, to)` and the session whose minutes it holds, `None` on a
         * chain or a span held in no one session. An extended span covers the regular,
         * but on 1h and 4h, where the regular session's bars start at 09:30 and the
         * others' on the clock, a span covers only its own grid.
         */
        SessionSpan: {
            /** UTC seconds the span starts at, inclusive. */
            from: number;
            /** The session whose minutes the span holds: `regular`, `extended`, `24h`, `pre` or `post`; `null` on a chain or a span held in no one session. */
            session: (string | null);
            /** UTC seconds the span ends at, exclusive. */
            to: number;
        };
        /** The session days a class, a futures root or an option series trades on. */
        Sessions: {
            calendar: components["schemas"]["SessionCalendar"];
            sessions: components["schemas"]["SessionDay"][];
        };
        /** One 13F set a `holdings` buy would download. */
        SetBytes: {
            /** Its `Content-Length`, `null` where SEC states none. */
            bytes: (number | null);
            /** The set's name. */
            name: string;
        };
        /** One slot assignment: which of the preset's stacks to bind, and what to show there. Omit `symbol`/`timeframe` to keep/inherit; supply `window` to freeze the slot to a historical range. */
        SetLayoutSlot: {
            /** What the slot shows; omitted = an existing pane keeps its kind, a new one is a chart. */
            kind: (components["schemas"]["AgentPaneKind"] | null);
            /** The preset's stack, 0-based in reading order (e.g. quad_grid slots are 0..3: top-left, top-right, bottom-left, bottom-right). */
            slot: number;
            /** The item for this slot, `kind:symbol`: e.g. `equity:AAPL`, `index:SPX` or `continuous:@MNQ`. Omit to keep the slot's current symbol (or inherit the active pane's for a newly-created slot). */
            symbol: (string | null);
            /** The timeframe for this slot, as `set_timeframe` takes it (`5m`, `3h`, `D`). Omit to keep/inherit. */
            timeframe: string;
            /** Optional frozen historical window — makes this slot a static evidence exhibit of [start_utc, end_utc]. Omit for an ordinary live pane. */
            window?: (components["schemas"]["AgentWindow"] | null);
        };
        /** One window setting to set. */
        Setting: {
            /** The setting's name. */
            key: string;
            /** Any JSON; `null` removes the key. */
            value: unknown;
        };
        /** What `ui/settings/set` answers: the key set. */
        SettingSet: {
            /** The key set or, for a `null` value, removed. */
            key: string;
            /** The `/ws/live` number of the last frame the write sent, which shows it. */
            seq: number;
        };
        /** The window's settings, key to value, `{}` on a fresh state dir. */
        SettingValues: { [key: string]: unknown };
        Settlement: ("am" | "pm");
        /** The drawings an alert is set on. */
        Shape: ("trend_line" | "ray" | "extended_line" | "horizontal_line" | "horizontal_ray" | "parallel_channel" | "rectangle" | "vertical_line");
        /** The link sheet's address, asked for by the window's main process or a script. */
        SheetOpening: {
            /** This run's window key: the nonce then buys the by-hand sheet token. */
            key?: (string | null);
        };
        /** A list not shown: its name and rows. */
        ShelvedList: {
            /** The list's name. */
            name: string;
            rows: components["schemas"]["Listed"][];
        };
        /** When a group of the chart's buttons shows. */
        Shown: ("hover" | "always" | "never");
        /** Which way an order or one of a spread's legs trades. */
        Side: ("Buy" | "Sell");
        /** `buy` or `sell`, in any case. */
        SideWord: string;
        /** The address an OAuth sign-in's browser stopped on. */
        SignInRedirect: {
            /**
             * The address bar's URL after the sign-in, its `https://127.0.0.1` page
             * never loaded; it carries the code, so it is never echoed or logged.
             */
            url: string;
        };
        /** The sign-in a browser hands over unasked. */
        SignInStart: {
            /**
             * A venue that signs in as a public client, or a provider whose sign-in
             * is captured off the user's browser.
             */
            venue: string;
        };
        /** The order an algo's slice goes out as. */
        SliceOrder: ("limit" | "market" | "relative");
        /**
         * One expiry's `[strike, iv]`, ascending, each strike's out-of-the-money
         * contract's IV (the call at or above spot, the put below), the other's
         * where it has none.
         */
        Smile: {
            /** Calendar days from today to the expiry; 0 on the day. */
            dte: number;
            /** Expiry date, `YYYY-MM-DD`. */
            expiry: string;
            /** `[strike, iv]` pairs, ascending by strike; `iv` a fraction (0.21 is 21%). */
            points: [string, string][];
            /** The OCC series root (`SPX` beside `SPXW`). */
            root: string;
        };
        /** The sound to remove. */
        SoundName: {
            /** The name it was added under. */
            name: string;
        };
        /** Who sent an order: an order's source, or the actor who moved a plan's leg. */
        Source: (components["schemas"]["OrderSource"] | components["schemas"]["Actor"]);
        /** What one provider serves of one class, on the linked key's plan, rendered as `docs/reference/coverage/<provider>.md`. */
        SourceCoverage: {
            /** The bars adjustments it takes, least to most adjusted. */
            adjustments: string[];
            /** One of `classes`. */
            class: string;
            cost: components["schemas"]["Cost"];
            /** How far back its bars reach per served interval (`1m`, `D`), the one declaration routing reads too, narrowed by the linked key's plan; `null` where unmeasured. `{}` where it serves the class no bars. */
            depth: { [key: string]: (components["schemas"]["BarsDepth"] | null) };
            /** Per product it reads of the class, the optional columns of its rows the provider fills (a chain's `iv` and greeks, a print's `aggressor`), as its code declares and its tests hold; `[]` fills none, and a product absent is not declared yet. */
            fills: { [key: string]: string[] };
            /** What the linked key's plan grants the class; `null` unlinked or where Taji models no plan for the provider and class. */
            grant: (components["schemas"]["Grant"] | null);
            /** The bars intervals it serves for the class, empty where it serves no bars. */
            intervals: string[];
            /** The `fundamentals` kinds it serves for the class, whether linked or not; empty where it reads none. */
            kinds: string[];
            /** Whether the provider is linked on this device. */
            linked: boolean;
            /** Whether its stream closed a 1m bar for the class, as its vendor doc's dated line measured it; `null` unmeasured. */
            live_1m: (boolean | null);
            /** The `plugins/<provider>/README.md` its measured facts come from, or `not measured`. */
            measured: string;
            /** What the vendor's own spec offers; `null` where unaudited. */
            offered_data: (components["schemas"]["OfferedData"] | null);
            /** The provider's word, as a read's `provider` takes it. */
            provider: string;
            /** Whether it serves quotes for the class, as its vendor doc measured; `null` unmeasured. */
            quotes: (boolean | null);
            /** Requests a minute its bars row allows. */
            rate_per_min: number;
            /** The data products Taji reads today. */
            reads: components["schemas"]["Reads"];
            /** Whether Taji reads any product of the class off the source (its `reads`), bars or not. */
            serves: boolean;
            /** Why a source whose data is on did not seat (`<provider> is not running: <why>`, the words a read of it is refused 501 in); `null` where it seated or was never asked. */
            unseated: (string | null);
        };
        /** Each provider that links a record of its own, `null` with none held; any other linked provider is here only while its data is switched off. */
        Sources: { [key: string]: (components["schemas"]["LinkedSource"] | null) };
        SplitNode: ({
            split: {
                /** Left of `b` in a `row`, above it in a `col`. */
                a: components["schemas"]["SplitNode"];
                /** The boundary's canvas line along `dir`, of the 24. */
                at: number;
                /** Right of `a` in a `row`, below it in a `col`. */
                b: components["schemas"]["SplitNode"];
                dir: components["schemas"]["Dir"];
                /** The split's id, from the desk's pane-id counter. */
                id: number;
            };
        } | {
            stack: {
                /** The tab drawn, one of `panes`. */
                active: number;
                /** The tabs' panes, in tab order. */
                panes: number[];
            };
        });
        /** A split's line moved. */
        SplitResize: {
            /** The canvas line, 0 to 24, along the split's direction: from the left for a `row` split, from the top for a `col` one. */
            at: number;
            /** The split's id, as the layout read gives it. */
            split: number;
        };
        Spot: "price";
        /**
         * Each leg's figures off its quoted row, in the legs' order, and their net per
         * combo. Per share, never times the multiplier.
         */
        SpreadGreeks: {
            /** In the order's leg order, verbatim off the rows a `spread:` quote answers. */
            legs: components["schemas"]["LegGreeks"][];
            net: components["schemas"]["NetGreeks"];
            /** The provider that quoted the legs' rows. */
            provider: string;
        };
        /** One leg of a spread item. */
        SpreadLeg: {
            /** The leg's contract, its instrument's id. */
            contract: string;
            /** How many units of the leg make one unit of the spread; at least 1. */
            ratio: number;
            /** `buy` or `sell`. */
            side: string;
        };
        /** A spread's net market: its legs' net `bid`/`ask`/`mid` at `ts`. */
        SpreadQuote: {
            /** The net the legs can be bought at. */
            ask: string;
            /** The net the legs can be sold at. */
            bid: string;
            /** Halfway between `bid` and `ask`. */
            mid: string;
            /**
             * The legs' summed `theo`, sold legs negative, to the cent a half away
             * from zero; `null` where a leg has none.
             */
            theo: (string | null);
            /** The oldest of the legs' quote times. */
            ts: string;
        };
        /** A spread draft's face: one combo price, the legs in place of pairs, no budget or bracket. */
        SpreadTicket: {
            /** `routed: <acct>`, the handle alone beside a refused route. */
            account: string;
            /** An agent's proposal; `null` on the hand's. */
            actor: (components["schemas"]["Proposal"] | null);
            /** False while `drops` is not `null`, once the gate refused, and while `route` is a refusal. */
            can_send: boolean;
            class: (components["schemas"]["InstrumentClass"] | null);
            controls: components["schemas"]["Controls"];
            /** The word on the button that drops the draft: `Discard`. */
            discard: string;
            disposition: components["schemas"]["Disposition"];
            /** `null`, or the words why this row cannot send the pairs (`<acct> does not send a crypto bracket`, `<acct> does not send bracket`, `a bracket's entry is market, limit, stop or stop limit`, `a bracket is day or gtc`, the extended-hours words, `a bracket rides an entry on a flat <symbol>` over shares the row holds; first true wins). */
            drops: (string | null);
            /** The rows the risk gate answered: `[label, value, the row's key or ""]`; a spread's a row per tranche `exits` `<n> combo[s] · stop <stop> <word> · take <take> <word>` (no take, no ` · take`); under a `notice` its `session` row `regular — bracket works from <open>` (`notice`'s `<open>`). */
            gate: [string, string, string][];
            /** `<symbol> · <BUY|SELL> · <TYPE> <price>`, the price at the instrument's precision; a spread's `<symbol> · SPREAD · <DEBIT|CREDIT|EVEN> <net>`. */
            header: string;
            /** The order `draft/place` sends, which the window's live Confirm previews at `trading/orders/<class>/preview`. */
            kind: components["schemas"]["OrderKind"];
            /** The bracket row, and what the click actually sends; a spread's `+1 <contract> · −1 <contract>`. */
            legs: string;
            /** While the clock is outside the regular session, `<open>` the next regular open as `Mon 09:30 ET` (the date beside the weekday when it is more than six days away, `Mon Dec 28 09:30 ET`): for an extended-hours entry carrying pairs, which goes in the regular session, `<venue> can't attach take-profit/stop-loss to extended-hours orders. This bracket goes live at the open, <open>.`; for a stop or a stop limit on an equity or an option sent in the regular session, `<venue> holds this stop until the open, <open>; it can't trigger before then.`; for a limit, a market or a spread sent there, `<venue> takes this order in the regular session only. It queues for the open, <open>.`, or `It queues for the open, <open>.` alone where the draft chose the regular session. Then, while the account's journal and its venue disagree on the drafted instrument (an open break, a crypto fee's excepted), after a space, `Taji shows <expected> <symbol>, <venue> shows <actual>. Your order still goes to <venue>; the position and P&L shown here may be off until they agree.` (an order break's: `Taji's book and <venue> disagree on <symbol>. Your order still goes to <venue>; ...`). Else `null`. A spread's is the session one, then, with exits, after a space, `Taji holds this spread's exits itself, at every venue, and only while Taji runs; <venue> rests the entry only.` */
            notice: (string | null);
            /** The entry's word; a spread's `limit`. */
            order_type: components["schemas"]["OrderType"];
            /** What `orders/option/preview` previews of the draft at the last evaluation (with no quote, `payoff` off the draft's net and Taji's multiplier), its refusal, or `null` until it lands; a re-quote re-sets `net`, `natural` and `fill`. */
            preview: (components["schemas"]["TicketPreview"] | null);
            prices: components["schemas"]["NetPrices"];
            /** The staged draft's, which its Send names to `draft/place`. */
            rev: string;
            /** What `trading/orders/<class>/route` answers for this draft named to this row over the facts the last evaluation read from its venue, or its refusal: the live-intent rule and the venue's certain refusals (a price at or under 0, an off-tick price, an off-step or under-minimum qty, an order under the minimum, a time in force the class does not take, fractional on a whole-share name) read before the click. */
            route: components["schemas"]["TicketRoute"];
            /** What the click sends: `Send bracket — <Buy|Sell> <qty> <symbol> <type> <price> · TP <take> · SL <stop>` (`· <n> exits` for several pairs, `· from <open>` under a `notice`, `notice`'s `<open>`), `Send — <qty> <symbol> <TYPE>` without pairs, `Replace — …` in place of either for a draft that `replaces` an order (`Replace — <Buy|Sell> <qty> <symbol> <TYPE>` without pairs), `Cannot send — <drops>; clear the pairs` while `drops` is not `null`; a spread's `Send — <n> combo[s] <symbol> <debit|credit|even> <net>`, suffixed ` · SL <stop>` and ` · TP <take>` for one tranche, ` · <n> exits` for several. */
            send: string;
            /** `true`. */
            staged: boolean;
            /** Every figure with the basis it was derived from: `Quantity`; `Risk to stop` Σ qtyᵢ·|anchor − stopᵢ| (a spread's Σ qtyᵢ·|stopᵢ − net|·multiplier in dollars, none without a multiplier); `Reward to take`; `R multiple`; `Cost` qty × price × point value (none without a point value; a future's is `Notional`, no margin guessed; a pair's names its dollars); `Breakeven` a single leg's strike ± premium; `Tick` dollars per tick at the anchor's rung, per contract or share; `Notional` an equity's at the price seen. A pair's units print as the draft carries them. */
            stats: components["schemas"]["Stat"][];
            /** A trailing stop's trail as stated and `line`, its trigger at the spot; `null` otherwise. */
            trail: (components["schemas"]["TrailFace"] | null);
        };
        /**
         * One exit tranche of a spread as `orders/<id>` shows it: `take` and `stop`
         * in the entry's word, `net` the spread's quote last judged, `sent` the
         * reversed spread's intent id.
         */
        SpreadTranche: {
            /** The spread's quote last judged; `null` before one. */
            net: (components["schemas"]["NetQuote"] | null);
            /** Why it was suspended, failed or ended, or why no quote judged it; `null` otherwise. */
            note: (string | null);
            /** The combos it exits. */
            qty: string;
            /** The intent id of the reversed spread it sent; `null` until it sends. */
            sent: (string | null);
            state: components["schemas"]["TrancheState"];
            /** The stop net price. */
            stop: string;
            /** The take net price; `null` on a runner. */
            take: (string | null);
            /** Its index among the spread's tranches. */
            tranche: number;
        };
        /** One pane of a chart's stack, top to bottom: the price's (`main`) or indicators' own, each with its price axis. `ViewPane` as a body, whose absent members default. */
        StackedPane: {
            /** Collapsed; the price pane never is, and some pane stays open. */
            collapsed: boolean;
            /** The indicator ids drawn in it. */
            indicators: string[];
            /** An indicator pane's own log scale (its axis foot's `L`); the price pane's is `scale`. */
            log: boolean;
            /** The price's own pane. */
            main: boolean;
            /** Drawn alone, filling the stack; at most one pane is. */
            maximized: boolean;
            /** Its height against the others' (its stretch factor), > 0. */
            share: number;
        };
        /**
         * Which accounts a book spans: `paper` every row that is not live, the sim's
         * included. No stage spans both: paper money never adds to live.
         */
        Stage: ("live" | "paper");
        /** Which accounts the window's Book and ticket show. */
        StageChoice: {
            /** `paper` or `live`. */
            stage: components["schemas"]["Stage"];
        };
        /** The stage now set. */
        StageSet: {
            stage: components["schemas"]["Stage"];
        };
        /** Where a flow stands. */
        Standing: {
            /** `link.last.reason`, the vendor's own words, on a `link.last` refusal; else `null`. */
            detail: (string | null);
            /**
             * The sentence for `word`: the form's `refusals` (`relink` for `due`), else the kernel's for the
             * link vocabulary, else the word as written.
             */
            say: (string | null);
            /** The step it stands on. */
            step: string;
            /**
             * The second it is worth trying again or looking: a `link.last` refusal's plus the form's
             * `holds[err]`, a `due` sign-in's `refresh_by_utc`, a mark's `at_utc` plus the next step's
             * `wait_s`; else `null`.
             */
            until_utc: (number | null);
            /**
             * The refusal word that put it there: a kept refusal's, `link.last.err`, a lapsed sign-in's `due`
             * or `expired`, the agent flow's `move_first`; else `null`.
             */
            word: (string | null);
        };
        /** One figure, its value and what it was derived from. */
        Stat: {
            /** What the figure was derived from, in words. */
            basis: string;
            label: components["schemas"]["StatLabel"];
            /** The figure formatted for display: dollars, points, `<n>R` or a count. */
            value: string;
        };
        /** Which figure a stat row is. */
        StatLabel: (("Quantity" | "Risk to stop" | "Reward to take" | "R multiple" | "Cost") | "Notional" | "Tick" | "Breakeven");
        /** One step of a flow. */
        Step: ({
            /** Whether the flow is past it: a step before `at` is, and with no `at` every step is as the flow. */
            done: boolean;
            /** The refusal words that land on the step. */
            fails: string[];
            /** The step's id, unique within its flow; `at.step` names one. */
            id: string;
            /** The place `flow/open` opens for the step, else `null`. */
            open: (components["schemas"]["Open"] | null);
            /** The sentence the sheet shows under the heading. */
            say: string;
            /** The step's heading in the sheet. */
            title: string;
            /**
             * Whether the user's own hand is required: the manifest's on `do`; `true` on `vault`,
             * `sign_in` and `pair`; `false` on `type`.
             */
            yours: boolean;
        } & ({
            kind: "vault";
        } | {
            /**
             * The form's `on` fields that name the step, `[]` when none: they are no `type`, no vault
             * and not in `brief.fields`.
             */
            fields: components["schemas"]["StepField"][];
            kind: "do";
        } | {
            kind: "type";
        } | {
            kind: "pair";
        } | {
            kind: "sign_in";
        }));
        /** A field a `do` step asks aside. */
        StepField: {
            /** The manifest's line under it, `null` for none. */
            help: (string | null);
            /** What the sheet calls it. */
            label: string;
            /** The name its value is posted under. */
            name: string;
        };
        /**
         * The underlying's range a [`Exec::Vol`] works inside, `0 < lower <
         * upper`.
         */
        StockRange: {
            /** The range's floor, > 0. */
            lower: string;
            /** The range's ceiling. */
            upper: string;
        };
        /**
         * The underlying's range a [`Exec::Vol`] works inside, `0 < lower <
         * upper`.
         */
        StockRangeAsk: {
            /** The range's floor, > 0. */
            lower: (string | number);
            /** The range's ceiling. */
            upper: (string | number);
        };
        /** A stop covering a position: an order the venue works, or a level Taji holds. */
        Stop: {
            held: components["schemas"]["StopHolder"];
            /** The intent id of an order of ours, the venue's own id on one it holds that Taji did not place, `null` on a level Taji holds. */
            order_id: (string | null);
            /** The stop's trigger price. */
            price: string;
            /** The quantity it covers. */
            qty: string;
        };
        /** Who works a stop. */
        StopHolder: ("venue" | "taji");
        /** A stop: a price, a distance off the anchor, or a level on another symbol. */
        StopPoint: (components["schemas"]["ExitPoint"] | components["schemas"]["OnLevel"]);
        /** A client's subscription under its own `id`; a `stream` under an open id replaces it. */
        Stream: ({
            /** A `positions` stream's account handles, each once. */
            accounts: (string[] | null);
            /** A bars stream's basis, one of `get/bars`' four; absent the provider's own. */
            adjustment: (string | null);
            /** The style's box size, as `get/bars` takes it. */
            box?: (components["schemas"]["StyleWord"] | null);
            /** An `indicators` stream's chart, `desk/<id>/chart[/<pane>]`. */
            chart: (string | null);
            /** A feature product's fold step in seconds, 0.25 to 3600, as `get/<product>`'s `every`: a `cells` product's columns, a `values` or `profile` product's last row a slice (the newest `forming`), a `marks` product's sizes summed by price and side a slice (each sent once, closed). */
            every?: (components["schemas"]["StyleWord"] | null);
            /** A `chains` stream's expiry, `YYYY-MM-DD`, as the live `get/chains` takes it. */
            expiry: (string | null);
            /** A bars stream's reach: the first load goes back to this UTC second. */
            from: (number | null);
            /** The client's own id for the subscription. */
            id: string;
            /** A `depth` stream's best rows a side, 1 to 1000, as `get/depth` takes it. */
            levels: (number | null);
            /** Line break's line count, as `get/bars` takes it. */
            lines?: (components["schemas"]["StyleWord"] | null);
            /** Point & figure's one-step-back, as `get/bars` takes it. */
            one_step_back?: (components["schemas"]["StyleWord"] | null);
            /** `bars`, `indicators`, `positions`, `quotes`, `depth`, `trades`, `status`, `imbalance`, `statistics`, `chains` or a plugin's product, `<id>.<name>`. */
            product: string;
            /** A pin as a read's: a provider word or an account handle, linked and on; absent none. */
            provider: (string | null);
            /** Point & figure's reversal count, as `get/bars` takes it. */
            reversal?: (components["schemas"]["StyleWord"] | null);
            /** A `chains` stream's `call` or `put`; absent both. */
            right: (string | null);
            /** `regular`, `extended`, `24h`, `pre` or `post`: required of an equity's bars, `quotes`, `trades` and `depth`; a `timeframe` fold's bars' session, absent the item's bars default. */
            session: (string | null);
            /** A `chains` stream's highest strike, decimal text. */
            strike_max: (string | null);
            /** A `chains` stream's lowest strike, decimal text. */
            strike_min: (string | null);
            /** A styled bars stream's style, as `get/bars` takes it. */
            style?: (components["schemas"]["StyleWord"] | null);
            /** Each item `kind:text` as a read's, once: one subscription per item under the `id`. Every product's but `indicators`' and `positions`'. */
            symbols: (string[] | null);
            /** A `depth` stream's rows of this many ticks, 1 to 1000, as `get/depth` takes it. */
            ticks: (number | null);
            /** A bars stream's timeframe word, as `get/bars` takes it; on a feature product with a shape, an intraday one folds its rows onto that chart's bars instead of `every`, as `get/<product>`'s `timeframe`. */
            timeframe: (string | null);
            /** `stream`. */
            type: "stream";
        } & { [key: string]: string });
        /** Which position structures the venue will hold a protective over. */
        StructureScope: ("Any" | "SingleLegOnly");
        Style: ("american" | "european");
        /** A style word's value, read as its text. */
        StyleWord: (string | number | boolean);
        /** What a row's first column reads: the ticker or the instrument's name. */
        SymbolDisplay: ("symbol" | "name");
        /**
         * A Symbol note; `symbol: None` is a "Non-symbol
         * related note".
         */
        SymbolNote: {
            /** When it was made, UTC seconds. */
            created_utc: number;
            /** When it was last edited, UTC seconds. */
            edited_utc: number;
            /** The note's id, a UUID. */
            id: string;
            /** The item the note is on, `null` on a note on no symbol. */
            symbol: (string | null);
            /** The note verbatim. */
            text: string;
        };
        /** A symbol note added to a Desk. */
        SymbolNoteDraft: {
            /** An item as a watchlist row spells it (`equity:AAPL`), or `null` for a note on no symbol. */
            symbol: (string | null);
            /** The note's text; blank is 400. */
            text: string;
        };
        /** An edit to an existing symbol note. */
        SymbolNoteEdit: {
            /** The note's id. */
            id: string;
            /** The note's new text, made newest; blank is 400. */
            text: string;
        };
        /** A symbol note to remove. */
        SymbolNoteId: {
            /** The note's id. */
            id: string;
        };
        /** The Desk's Symbol notes, newest edit first. */
        SymbolNotes: components["schemas"]["SymbolNote"][];
        /** A chart pane's symbol. */
        SymbolPick: {
            /** The numeric id of the chart pane to switch, as learned from the chart read model. */
            pane_id?: number;
            /** The item to show, `kind:symbol`: e.g. `equity:AAPL`, `index:SPX`, `continuous:@MNQ`, `option:AAPL261218C00300000`, or a spread of 2-4 legs, `spread:buy:1:<OCC>,sell:1:<OCC>`. */
            symbol: string;
        };
        /**
         * Per-layout pane sync, the layout toggles: a symbol or interval
         * change on one chart pane moves the others; the crosshair is drawn on every
         * pane at the hovered time; `time` and `date_range` are the window's to
         * apply across its charts.
         */
        Sync: {
            /** The crosshair is drawn on every pane at the hovered time. */
            crosshair: boolean;
            /** The window applies one date range across its charts. */
            date_range: boolean;
            /** An interval change on one chart pane moves the others. */
            interval: boolean;
            /** A symbol change on one chart pane moves the others. */
            symbol: boolean;
            /** The window applies one time across its charts. */
            time: boolean;
        };
        /** The five chart-syncing groups, by their emoji: 🔶 🍀 💧 ❤ 💩. */
        SyncGroup: ("rhomb" | "leaf" | "drop" | "heart" | "poo");
        /** `set_sync`'s toggles, the active layout's, at least one; an absent one keeps its value. */
        SyncPatch: {
            /** The hovered time draws on every pane in the window. */
            crosshair: (boolean | null);
            /** The others take a preset's or zoom's visible dates (the window's). */
            date_range: (boolean | null);
            /** A `set_timeframe` on one chart pane moves the others too, each keeping its own symbol. */
            interval: (boolean | null);
            /** A `set_symbol` on one chart pane moves the Desk's other chart panes too, each keeping its own interval. */
            symbol: (boolean | null);
            /** The others scroll to a scrolled chart's right-edge time (the window's). */
            time: (boolean | null);
        };
        /** A flow taken back from its chat. */
        Taking: {
            /** The flow's id, as `GET /read/flows` serves it. */
            flow: string;
        };
        /** Which lots a closing order sells. */
        TaxLot: ("fifo" | "lifo" | "high_cost" | "low_cost" | "average_cost" | "specific_lot" | "loss_harvester");
        /**
         * One leg of a template: `right` `None` is the underlying's shares (one
         * multiplier of them per ratio), `offset` in widths from the strike nearest
         * the spot.
         */
        TemplateLeg: {
            /** Widths from the strike nearest the spot; negative is below it. */
            offset: number;
            /** The leg's multiple of the combo's quantity. */
            ratio: number;
            /** `call` or `put`; `null` is the underlying's shares. */
            right: (components["schemas"]["OptionRight"] | null);
            /** `buy` or `sell`. */
            side: components["schemas"]["Side"];
        };
        /**
         * A tenor's ATM IV, straight in total variance (σ²·days) between the listed
         * expiries around it, which `from` names (one where one lists on the day);
         * `None` and no `from` outside the listed expiries: never extrapolated.
         */
        Tenor: {
            /** The tenor in calendar days. */
            days: number;
            /** The listed expiries the IV is read from: one where one lists on the day, two where it is straight between them, none where `iv` is `null`. */
            from: string[];
            /** Implied volatility as a fraction (0.21 is 21%); `null` outside the listed expiries. */
            iv: (string | null);
            /** The tenor's label: `1W`, `2W`, `1M`, `2M`, `3M`, `6M`, `9M` or `1Y`. */
            tenor: string;
        };
        TestResult: {
            /** Why it failed. */
            message: (string | null);
            /** The test's name; `compile` when the author's suite failed to compile. */
            name: string;
            /** Whether the test passed. */
            ok: boolean;
        };
        /** A note's or callout's text settings, as the Note and Callout dialogs set them. Colors are `#RRGGBB` or `#RRGGBBAA` hex. */
        TextStyle: {
            /** The label's background color, or null for none. */
            background: (string | null);
            /** Bold words; false when absent. */
            bold: boolean;
            /** The label's border color, or null for none. */
            border: (string | null);
            /** The border's thickness, 1 to 4. */
            border_width: number;
            /** The words' color. */
            color: string;
            /** Italic words; false when absent. */
            italic: boolean;
            /** Font size in px: 8, 10, 11, 12, 14, 16, 18, 20, 22, 24, 28, 32 or 40. */
            size: number;
            /** The drawing's own name, or null for the tool's. */
            title: (string | null);
            /** The intervals it shows on, or null for all. */
            visibility: (components["schemas"]["Visibility"] | null);
            /** Wrap the words (a callout's Text wrap). */
            wrap: boolean;
        };
        /** Text note — one point; the content is [`Annotation::label`]. */
        TextV1: {
            /** Where the note sits, as a time/price anchor (`{"kind":"time_price","time":<utc_seconds>,"price":<price>}`). */
            anchor: components["schemas"]["Anchor"];
        };
        /**
         * What `trading/<acct>/ticket` reads: the staged draft's face, what the
         * window's ticket draws, or nothing staged.
         */
        Ticket: (components["schemas"]["OrderTicket"] | components["schemas"]["SpreadTicket"] | components["schemas"]["Unstaged"]);
        /** A spread draft's last evaluated preview, or why there is none. */
        TicketPreview: (components["schemas"]["Preview"] | components["schemas"]["PreviewRefusal"]);
        /** What the ticket's `route` carries: the route, or its refusal. */
        TicketRoute: (components["schemas"]["OrderRoute"] | components["schemas"]["RouteRefusal"]);
        /**
         * A tick ladder, `from` ascending and the first at 0. Built through [`Ticks::one`]
         * or [`Facts::table`]: an empty ladder is a bug.
         */
        Ticks: components["schemas"]["Rung"][];
        /** What a venue's link buys: its plan, or per class what its sign-in lets it read. */
        Tier: (string | { [key: string]: (components["schemas"]["Access"] | null) });
        /**
         * **`Tif` is the time dimension of CONTINUOUS-market shapes only. Auction
         * participation is a SHAPE, never a duration** -- it is spelled
         * [`Exec::Moc`] / [`Exec::Moo`] / [`Exec::Loo`] / [`Exec::Loc`], and the adapter that talks to a
         * venue owns the mapping onto whatever field that venue happens to carry it in
         * (one brokerage puts it in `time_in_force=cls|opg`, which is exactly the coincidence
         * this rule exists to stop the model from inheriting).
         *
         * Adding
         * `Tif::Cls`/`Tif::Opg` would create a SECOND spelling of one wire fact
         * (`Moc` would equal `Market` + `Tif::Cls`), and one of the two spellings would
         * then have to be refused everywhere it appeared. Redundant encodings of a single
         * wire fact are how divergence starts. The consequence, enforced by that
         * adapter and testable there: an auction exec stamped with a non-`Day` `Tif` is
         * REFUSED loudly rather than silently ignored, because a stamped-then-dropped
         * field is dead data that reads as meaningful.
         */
        Tif: (("Day" | "Gtc" | "Ioc" | "Fok") | {
            Gtd: components["schemas"]["GoodTill"];
        } | "Dtc" | "Gtx" | "Minutes" | "EndOfWeek" | "EndOfMonth" | "NextEndOfMonth");
        /**
         * **`Tif` is the time dimension of CONTINUOUS-market shapes only. Auction
         * participation is a SHAPE, never a duration** -- it is spelled
         * [`Exec::Moc`] / [`Exec::Moo`] / [`Exec::Loo`] / [`Exec::Loc`], and the adapter that talks to a
         * venue owns the mapping onto whatever field that venue happens to carry it in
         * (one brokerage puts it in `time_in_force=cls|opg`, which is exactly the coincidence
         * this rule exists to stop the model from inheriting).
         *
         * Adding
         * `Tif::Cls`/`Tif::Opg` would create a SECOND spelling of one wire fact
         * (`Moc` would equal `Market` + `Tif::Cls`), and one of the two spellings would
         * then have to be refused everywhere it appeared. Redundant encodings of a single
         * wire fact are how divergence starts. The consequence, enforced by that
         * adapter and testable there: an auction exec stamped with a non-`Day` `Tif` is
         * REFUSED loudly rather than silently ignored, because a stamped-then-dropped
         * field is dead data that reads as meaningful.
         */
        TifAsk: (("Day" | "Gtc" | "Ioc" | "Fok") | {
            Gtd: components["schemas"]["GoodTill"];
        } | "Dtc" | "Gtx" | "Minutes" | "EndOfWeek" | "EndOfMonth" | "NextEndOfMonth");
        /** A TIF a draft arms, as the ticket's chips spell it. */
        TifChip: ("DAY" | "GTC" | "IOC" | "FOK");
        /** [`Tif`] with the `Gtd` end erased. */
        TifWord: ("day" | "gtc" | "gtd" | "ioc" | "fok" | "dtc" | "gtx" | "minutes" | "end_of_week" | "end_of_month" | "next_end_of_month");
        /** A chart pane's timeframe. */
        TimeframePick: {
            /** The numeric id of the chart pane to switch, as learned from the chart read model. */
            pane_id?: number;
            /** The chart timeframe, one bar's duration, in the words the chart node writes back: Nm minutes (1-1439, no whole hour), Nh (1-24), D or ND (2-365), W or NW (2-52), M or NM (2-12), Y; no seconds. `7m`, `3h`, `2D`, `D`. */
            timeframe: string;
        };
        /** What the legend's title reads. */
        TitleSource: ("description" | "ticker");
        /** A control that is on or off with a reason. */
        Toggle: {
            /** Whether the take and stop cannot be switched on. */
            disabled: boolean;
            /** Why it is disabled. */
            reason?: (string | null);
        };
        /** How the gate's chip reads. */
        Tone: ("mute" | "bad" | "ok");
        /** Every account's round trips, newest first by `last_at`. */
        Trades: {
            /** Cut to `limit`. */
            rows: components["schemas"]["BookTrade"][];
            /** How many matched, before the cut. */
            rows_total: number;
        };
        /**
         * How far a trailing stop trails the market: a price amount, a percent or a
         * number of ticks.
         */
        Trail: ({
            /** A price amount. */
            Amount: string;
        } | {
            /** A percent of the price, `2` for 2 %. */
            Percent: string;
        } | {
            /** The tick count. */
            Ticks: string;
        });
        /**
         * How far a trailing stop trails the market: a price amount, a percent or a
         * number of ticks.
         */
        TrailAsk: ({
            /** A price amount. */
            Amount: (string | number);
        } | {
            /** A percent of the price, `2` for 2 %. */
            Percent: (string | number);
        } | {
            /** The tick count. */
            Ticks: (string | number);
        });
        /** A trailing stop's trail: `amount` or `percent`, as stated. */
        TrailFace: {
            /** The trail in price units; absent when it was stated as a percent. */
            amount?: (number | null);
            /** The trigger's price at the spot, `null` where it cannot be placed. */
            line: (string | null);
            /** The trail in percent; absent when it was stated as an amount. */
            percent?: (number | null);
        };
        /**
         * One exit of an [`OrderKind::Order`]: the qty it exits, a take-profit limit
         * and a stop, both on the closing side. Prices are venue prices; the venue
         * mints the leg orders.
         */
        Tranche: {
            /** What a fill of one exit does to the other. */
            oca?: components["schemas"]["OcaMode"];
            /** What this exit closes, in the order's units. */
            qty: string;
            stop: components["schemas"]["TrancheStop"];
            /** The take-profit limit price; `None` is a stop alone. */
            take?: (string | null);
        };
        /**
         * One exit of an [`OrderKind::Order`]: the qty it exits, a take-profit limit
         * and a stop, both on the closing side. Prices are venue prices; the venue
         * mints the leg orders.
         */
        TrancheAsk: {
            /** What a fill of one exit does to the other. */
            oca?: components["schemas"]["OcaMode"];
            /** What this exit closes, in the order's units. */
            qty: (string | number);
            stop: components["schemas"]["TrancheStopAsk"];
            /** The take-profit limit price; `None` is a stop alone. */
            take?: (string | number | null);
        };
        /** Where an exit tranche of a spread stands. */
        TrancheState: (("supervised" | "sent" | "failed" | "ended") | "suspended");
        /** A tranche's stop: a stop, or a stop-limit with `limit`. */
        TrancheStop: {
            adjust?: (components["schemas"]["Adjust"] | null);
            /** Makes the stop a stop-limit: once triggered it rests at this limit. */
            limit?: (string | null);
            /** The price the stop triggers at. */
            price: string;
        };
        /** A tranche's stop: a stop, or a stop-limit with `limit`. */
        TrancheStopAsk: {
            adjust?: (components["schemas"]["AdjustAsk"] | null);
            /** Makes the stop a stop-limit: once triggered it rests at this limit. */
            limit?: (string | number | null);
            /** The price the stop triggers at. */
            price: (string | number);
        };
        /** The canvas's split tree and the pane that holds focus. */
        Tree: {
            /** The pane that holds focus; one of the tree's panes. */
            focused: number;
            /** The canvas's outermost split, or its only stack. */
            root: components["schemas"]["SplitNode"];
        };
        /**
         * Trendline — a segment between two anchors, optionally extended past either
         * endpoint to the viewport edge. `a` / `b` are [`Anchor::TimePrice`].
         */
        TrendlineV1: {
            /** The first endpoint, as a time/price anchor (`{"kind":"time_price","time":<utc_seconds>,"price":<price>}`). `time` is UTC seconds; `price` is in the symbol's quote currency. */
            a: components["schemas"]["Anchor"];
            /** The second endpoint, as a time/price anchor (same shape as `a`). */
            b: components["schemas"]["Anchor"];
            /** When true, project the line past the earlier-time endpoint to the left chart edge. Default false (segment stops at the anchor). */
            extend_left: boolean;
            /** When true, project the line past the later-time endpoint to the right chart edge. Default false. */
            extend_right: boolean;
        };
        /**
         * A declared fact with an explicit "not established" value. `Unverified` is
         * never a `No` in disguise: it renders as `Unverified` rather than degrading
         * silently to the safe path, which is also why two states
         * will not do — an undeclared venue has to read as something other than `No`.
         */
        Tri: ("Yes" | "No" | "Unverified");
        /**
         * What prices a stop or a price rule: the last print or the quote, once or
         * twice in a row, or the midpoint.
         */
        Trigger: ("double_bid_ask" | "last" | "double_last" | "bid_ask" | "last_or_bid_ask" | "midpoint");
        /** The price a TWAP's slices take. */
        TwapPricing: ("marketable" | "matching_midpoint" | "matching_same_side" | "matching_last");
        /**
         * `[[ui.items]]`: a row in a host menu, `slot` its `<name>@<n>`; a slot the
         * window does not know stays dormant.
         */
        UiItem: {
            /**
             * A second line under the row, at most 200 characters; a `composer.command@1`
             * row's, what its argument is.
             */
            hint?: (string | null);
            /** The row's full word, `<plugin id>.<word>`. */
            id: string;
            /** The row's text, 1 to 40 characters. */
            label: string;
            /** Position among the rows, lowest first. */
            order: number;
            /** The menu slot the row joins, `<name>@<n>`. */
            slot: string;
        };
        /** What each vendor with no adapter offers, in the built rows' `offered_*` shapes; every row reads `not measured`. */
        UnadaptedCoverage: {
            data: components["schemas"]["UnadaptedSource"][];
            execution: components["schemas"]["UnadaptedVenue"][];
        };
        /** One data vendor with no adapter, for one class. */
        UnadaptedSource: {
            /** One of `classes`. */
            class: string;
            /** Always `not measured`: no doc of ours measures a vendor with no adapter. */
            measured: string;
            offered_data: (components["schemas"]["OfferedData"] | null);
            /** The vendor's word, which is no `ProviderId`. */
            provider: string;
        };
        /** One venue with no adapter, for one class. */
        UnadaptedVenue: {
            /** One of `classes`. */
            class: string;
            /** Always `not measured`: no doc of ours measures a vendor with no adapter. */
            measured: string;
            /** Whether the vendor takes multi-leg options, per its spec; `null` unaudited. */
            offered_multi_leg: (boolean | null);
            offered_orders: (components["schemas"]["OfferedOrders"] | null);
            /** The vendor's word, which is no `Venue`. */
            venue: string;
        };
        /** An item with no class (a registered series): its spelling alone. */
        Unclassed: {
            /** Always `null`. */
            class: null;
            /** The item, `kind:key`. */
            item: string;
        };
        /** A desk write's place in the Desk's undo stack. */
        Undo: {
            /** The desk written. */
            desk: string;
            /** The `/ws/live` frame of `desk/<desk>/undo`. */
            seq: number;
        };
        /** A chart step in the words `chart/undo` and `chart/redo` answer it with. */
        UndoAct: ("add indicator" | "edit indicator" | "remove indicator" | "add drawing" | "restyle drawing" | "move drawing" | "delete drawing" | "copy drawing" | "show" | "hide" | "lock" | "unlock" | "reorder" | "move pane" | "move indicator" | "log scale" | "resize pane" | "collapse pane" | "maximize pane" | "restore pane" | "edit settings");
        /** A chart step undone or redone. */
        UndoStep: {
            /** The change in words; `null` when there was nothing to step. */
            act: (components["schemas"]["UndoAct"] | null);
            /** The node it changed: `desk/<id>/chart`. */
            node: string;
        };
        /** Whether the next `chart/undo` and `chart/redo` would act. */
        Undoable: {
            /** By the same arbitration, for `chart/redo`. */
            redo: boolean;
            /** By the same arbitration over the same last-interacted pane. */
            undo: boolean;
        };
        /** What a column's numbers count. */
        Unit: ("price" | "usd" | "shares" | "contracts" | "ratio" | "percent" | "count");
        /** What `watchlist/remove` answers: the row it unlisted. */
        Unlisted: {
            /** The row as listed: the item, or `###<name>` for a section. */
            removed: string;
            /** The `/ws/live` number of the frame the verb sent: a frame at or past it covers the change. */
            seq: number;
        };
        /** The backup password that opens the vault. */
        Unlocking: {
            /** Blank is 400. */
            password: string;
        };
        /** The word a cell reads where no doc measures it. */
        Unmeasured: "not measured";
        /** What `plugins/uninstall` answers: the plugin taken out. */
        Unplugged: {
            /** The plugin's id. */
            id: string;
        };
        /** A queued message removed. */
        Unqueued: {
            /** The removed message's id. */
            id: string;
            /** The chat's id. */
            session: string;
        };
        /** What `sounds/remove` answers: the name of the sound removed. */
        Unsounded: {
            /** The name removed. */
            name: string;
        };
        /** A row with nothing staged. */
        Unstaged: {
            /** `false`. */
            staged: boolean;
        };
        /** The handles each total leaves out. */
        Unstated: {
            /** The rows `totals.cash` sums none of. */
            cash: string[];
            /** The rows `totals.day_pnl` sums none of. */
            day_pnl: string[];
            /** The rows `totals.equity` sums none of. */
            equity: string[];
            /** The rows `totals.open_risk` sums none of. */
            open_risk: string[];
            /** The rows `totals.realized_today` sums none of. */
            realized_today: string[];
            /** A row with a position that states none. */
            unrealized: string[];
        };
        /** A client's end of its subscription `id`. */
        Unsubscribe: {
            /** The client's id for the subscription. */
            id: string;
            /** `unsubscribe`. */
            type: "unsubscribe";
        };
        /** What `watches/remove` answers: the id of the watch removed. */
        Unwatched: {
            /** The removed watch's id. */
            removed: string;
        };
        /** A class `classes` has no word for, per vendor: whether it trades or serves it. */
        UnwordedClass: {
            /** The day it was read. */
            as_of: string;
            /** The vendor's own word for the class (`cfd`). */
            class: string;
            /** What it offers short of trading (`outside the US; metals too`), else `null`. */
            note: (string | null);
            /** Whether the vendor trades or serves it. */
            offered: boolean;
            /** The vendor spec that says so. */
            source: string;
            /** The vendor's word, a venue's or a data provider's. */
            venue: string;
        };
        /** One open vendor upstream, one per (provider, symbol, timeframe) however many seats want it. */
        Upstream: {
            /** The closed bars this upstream has fanned out: a socket that subscribed and delivered nothing reads 0. */
            bars: number;
            /** How many consumers hold it; the last to let go closes it. */
            consumers: number;
            /** The newest fanned-out bar's minute, `null` for none. */
            last_bar_utc: (number | null);
            /** The wall second anything last arrived, a forming minute included, `null` for none. */
            last_tick_utc: (number | null);
            /** The provider's wire word. */
            provider: string;
            /** When it opened, an ISO 8601 UTC time. */
            since: string;
            status: components["schemas"]["UpstreamStatus"];
            /** The item as a read spells it, `equity:AAPL`. */
            symbol: string;
            /** The bar timeframe it streams. */
            timeframe: ("1m" | "5m" | "15m" | "30m" | "1h" | "4h" | "D" | "W" | "M" | "Y");
        };
        /** Where an upstream's socket is. */
        UpstreamStatus: ("live" | "dialing" | "lapsed");
        /** The open vendor upstreams, one row each, sorted by provider, symbol and timeframe; empty until something subscribes. */
        Upstreams: components["schemas"]["Upstream"][];
        /** The vault as the `link` node reads it. */
        Vault: {
            device: components["schemas"]["VaultDevice"];
            /** The Unix second the open vault locks, `null` when locked or the TTL is off. */
            locks_at: (number | null);
            state: components["schemas"]["VaultState"];
            /** Hours the vault stays open after an unlock, never extended: `12` or `null` for none (`vault/ttl`). */
            ttl_hours: (number | null);
        };
        /** The device slot of the vault. */
        VaultDevice: {
            /** Whether this build's device slot is bound to Taji's signature. */
            bound: boolean;
            /** Whether the vault holds a device slot, read without a prompt. */
            enrolled: boolean;
            /** `touchid` where this device's sensor can seal and open the vault (probed once at boot), `null` before then, with no sensor or no `taji-unlock` beside the kernel binary. */
            kind: (string | null);
        };
        /** What `vault/mint` answers: the backup password, the one answer that ever carries a secret. */
        VaultMinted: {
            /** The password the vault is sealed under, shown once. */
            password: string;
        };
        /** What the vault verbs `unlock`, `lock`, `forget`, `unlock_device`, `enroll_device`, `rekey` and `prove` answer: where the vault stands. */
        VaultStanding: {
            state: components["schemas"]["VaultState"];
        };
        /** Whether this device has a vault and whether this run holds it open. */
        VaultState: ("unsealed" | "locked" | "unlocked");
        /** What `vault/ttl` answers: the absolute lock after an unlock. */
        VaultTtl: {
            /** `12`, or `null` for none. */
            ttl_hours: (number | null);
        };
        /** A buy of a product but bars, `chains`, `quotes` and `trades`: the vendor's own row, as given. */
        VendorRow: { [key: string]: unknown };
        /**
         * Whether the venue is open, and when it next is — the venue's clock, not the
         * machine's. `next_open`/`next_close` are RFC-3339 as sent, at the venue's own
         * offset.
         */
        VenueClock: {
            /** When the venue answered, Unix seconds. */
            asof_utc: number;
            /** Whether the venue's market is open now. */
            is_open: boolean;
            /** The next close, RFC-3339. */
            next_close: string;
            /** The next open, RFC-3339. */
            next_open: string;
        };
        /** What one venue trades of one class, off what its adapters declare. */
        VenueCoverage: {
            /** The handles of the venue's `link.accounts` rows reading `approved: true`. */
            approved: string[];
            /** One of `classes`. */
            class: string;
            /** The order constraint words the adapter sends. */
            constraints: (string[] | null);
            /** Whether the adapter reads data. */
            data: (boolean | null);
            /** `not measured` where no doc states them. */
            fees: components["schemas"]["Fees"];
            /** Whether it takes fractional share quantities. */
            fractional: (boolean | null);
            /** Whether options on an index underlying are sent. */
            index_underlyings: (boolean | null);
            /** Whether the venue is linked on this device. */
            linked: boolean;
            /** Whether this build holds a live credential record. */
            live: boolean;
            /** The `plugins/<venue>/README.md` its measured facts come from, or `not measured`. */
            measured: string;
            /** Whether the adapter sends multi-leg options. */
            multi_leg: (boolean | null);
            /** Whether it takes dollar-sized orders. */
            notional: (boolean | null);
            /** Whether the venue itself trades the class, per its doc's `## Trades`; `null` unaudited. */
            offered: (boolean | null);
            /** Whether the venue itself takes multi-leg options, per the same. */
            offered_multi_leg: (boolean | null);
            /** What the vendor's own spec offers; `null` where unaudited. */
            offered_orders: (components["schemas"]["OfferedOrders"] | null);
            /** The words `orders/<class>/place` sends: `market`, `limit`, `stop`, `stop_limit`, `trailing_stop`, `moc`, `moo`, `loo`, `loc`, `bracket`, `oto`, `oco`, `multi_leg`. */
            order_kinds: (string[] | null);
            /** Whether this build holds a paper credential record. */
            paper: boolean;
            /** Off the declaration `trading/<acct>/capability` reads. */
            protection: (components["schemas"]["Protection"] | null);
            /** `regular`, `extended`, `24h`. */
            sessions: (string[] | null);
            /** Whether the credential may open a short; `null` where unverified. */
            short: (boolean | null);
            /** `day`, `gtc`, `gtd`, `ioc`, `fok`. */
            tif: (string[] | null);
            /** What Taji's adapter sends; `null` on the `index` row, which routes no order, as is every cell that reads the declaration. */
            trade: (boolean | null);
            /** The venue's word. */
            venue: string;
        };
        /** A venue's credential, sealed under its record for `env`. */
        VenueLink: ({
            /**
             * Absent: `paper` where the venue has a paper account, else `live`; on the
             * agentic venue it is live either way.
             */
            env: (components["schemas"]["LinkEnv"] | null);
            /**
             * The API key; a gateway's scripted `host:port`, the agentic venue's
             * refresh token. Absent with `secret` on a gateway: the ceremony finds it.
             */
            key?: (string | null);
            /**
             * A gateway venue's the live-intent rule: `true` is the user's yes to a live link, and
             * refused on paper.
             */
            live: (boolean | null);
            /** The API secret; a gateway's client id, the agentic venue's DCR client id. */
            secret?: (string | null);
            /** A venue this build links, as `link.venues` keys it. */
            venue: string;
        } & { [key: string]: string });
        /** What `link/venue/{link,oauth,start,redetect}` answer once the record is sealed and its rows minted, before the boot that binds them. */
        VenueLinked: {
            /** The rows that record seals. */
            accounts: components["schemas"]["SealedAccount"][];
            /** The record sealed. */
            record: string;
            /** The plan or per-class access `link.venues` reads for the venue, `null` until detected or probed. */
            tier: (components["schemas"]["Tier"] | null);
            /** The venue's word. */
            venue: string;
        };
        /**
         * An order the venue holds that Taji did not place: the body of
         * `orders/<venue order_id>`. Everything it was asked for is `null` where the
         * adapter could not say (an mleg parent, a notional order).
         */
        VenueOrder: {
            /** Whether the venue still holds it to cancel. */
            cancelable: boolean;
            /** A stop limit's `STP LMT`, its `price` its stop. */
            exec: (components["schemas"]["Glyph"] | null);
            /** The other orders of its venue group, `[]` for a plain order. */
            group: components["schemas"]["GroupLink"][];
            /** `symbol` as an item. */
            item: (string | null);
            /** A stop limit's limit price. */
            limit: (string | null);
            /** The venue's own id: no intent names it. */
            order_id: string;
            /** The price it rests at; a stop limit's its stop. */
            price: (string | null);
            /** The quantity it was asked for. */
            qty: (string | null);
            /** The side it was asked on. */
            side: (components["schemas"]["Side"] | null);
            /** The venue's own word. */
            state: string;
            /** A stop limit's stop price. */
            stop: (string | null);
            /** The venue's symbol for it. */
            symbol: (string | null);
            /** Its time in force as Taji spells a `Tif`'s variant. */
            tif: (string | null);
            /** Always `true`: the flag a reader forks on. */
            venue_held: boolean;
        };
        /** The venue's half, a sentence where it has none. */
        VenuePreview: ({
            /** The sentence itself, `<handle> has no preview`. */
            unsupported: string;
        } | {
            /** What the venue said in refusing the preview, verbatim. */
            error: string;
        } | components["schemas"]["OrderPreview"]);
        /** One route the venue lists, as sent: `id` is the word an order names. */
        VenueRoute: {
            /** The asset types the route takes, in the venue's words. */
            asset_types: string[];
            /** The word an order names to take this route. */
            id: string;
            /** The route's display name, as the venue lists it. */
            name: string;
        };
        /** The user's own app on an OAuth venue, signed in in the browser. */
        VenueSignIn: {
            /**
             * The callback registered with the user's app, `https://127.0.0.1:<port>`
             * and an optional path, on a venue that takes one (default
             * `https://127.0.0.1:8182`).
             */
            callback: (string | null);
            /**
             * The user's API key, the sign-in's `client_id`. Absent with `secret` on
             * a venue that bounds a sign-in's life: the sealed record's key, secret
             * and callback sign in again.
             */
            key?: (string | null);
            /**
             * A refresh token the user already holds, on the venue that takes one:
             * the sign-in page and the loopback are skipped.
             */
            refresh_token?: (string | null);
            /** The user's API secret, the sign-in's `client_secret`. */
            secret?: (string | null);
            /** A venue this build signs in by OAuth, as `link.venues` keys it. */
            venue: string;
        };
        /** What `link/venue/start` answers: a public client's sign-in sealed as `link/venue/link` seals a record, or a captured provider's `taji-link` running. */
        VenueStart: (components["schemas"]["VenueLinked"] | components["schemas"]["WebStarted"]);
        /** A venue's credential to take out of the vault. */
        VenueUnlink: {
            /** That env's record alone; absent, every env's. */
            env: (components["schemas"]["LinkEnv"] | null);
            /** A `link.venues` key. */
            venue: string;
        };
        /** What `link/venue/unlink` answers. */
        VenueUnlinked: {
            /** Always `null`: the key has left the vault. */
            venue: null;
        };
        /** The venues this device has linked, by the venue's own word. */
        Venues: { [key: string]: components["schemas"]["LinkedVenue"] };
        /**
         * Vertical time line — spans the full visible price range at a fixed time.
         * `anchor` is an [`Anchor::TimeOnly`].
         */
        VerticalV1: {
            /** The moment the line sits at, as a time-only anchor (`{"kind":"time_only","time":<utc_seconds>}`). The line spans the full visible price range. */
            anchor: components["schemas"]["Anchor"];
        };
        /**
         * One pane of a chart's stack, top to bottom:
         * the price's (`main`) or indicators' own, each with its price axis.
         */
        ViewPane: {
            /** Collapsed; the price pane never is, and some pane stays open. */
            collapsed: boolean;
            /** The indicator ids drawn in it. */
            indicators: string[];
            /** An indicator pane's own log scale (its axis foot's `L`); the price pane's is `PaneView::scale`. */
            log: boolean;
            /** Whether it is the price pane. */
            main: boolean;
            /** Drawn alone, filling the stack; at most one pane is. */
            maximized: boolean;
            /** Its height against the others' (its stretch factor). */
            share: number;
        };
        /** A pane's view picks, the `view` node's words: at least one. An absent one keeps its value. */
        ViewPicks: {
            /** A stock's bars on the provider's dividend-adjusted basis (`split-dividend-spinoff`, stored apart; Taji computes none; another class keeps its provider's own); the pane loads again. Refused on a frozen window pane. */
            adjust_dividends: (boolean | null);
            /** The side of the price axis. */
            axis: (components["schemas"]["Axis"] | null);
            /** A renko, kagi or point-and-figure box size, > 0; `null` returns to the ATR box. */
            box: (number | null);
            /** Items compared on the pane, at most 3, replacing the list whole (`[]` clears); not the pane's own symbol. */
            compare: (string[] | null);
            /** The price axis inverted. */
            invert: (boolean | null);
            /** A spread's legs drawn apart; a pane that is not a spread refuses it. */
            legs: (boolean | null);
            /** The pane's link group; `null` leaves it. */
            link: (components["schemas"]["SyncGroup"] | null);
            /** The stack of panes, replaced whole (`[]` the default stack): exactly one `main`, each `share` > 0, at most one `maximized`, no indicator id twice, `log` off the main pane. */
            panes?: (components["schemas"]["StackedPane"][] | null);
            /** The volume profile. */
            profile: (boolean | null);
            /** The price-to-bar ratio, > 0; `null` unlocks it. */
            ratio: (number | null);
            /** The price scale. */
            scale: (components["schemas"]["PriceScale"] | null);
            /** The bars' session, as `/ws/market` reads it; the pane loads again. Refused on a pane that is not an intraday stock's or future's, or a frozen window. */
            session: (components["schemas"]["EquitySession"] | null);
            /** The pane settings' own fields to set, each at its own words; the rest keep their values. One undo step (`edit settings`). */
            settings: ({ [key: string]: unknown } | null);
            /** The chart style; the tick styles (`volume_footprint`, `tpo`, `session_volume_profile`) are refused, Taji charts 1m and up. */
            style: (components["schemas"]["ChartStyle"] | null);
        };
        /** One row of a view stream. */
        ViewRow: {
            /** The row as `…/account`'s `positions` row (the totals `{unrealized, day}`), the view's own figures; `null` a row closed. */
            body: unknown;
            /** `<account>/<symbol>`, or `<account>/*` the account's totals. */
            id: string;
        };
        /** The intervals a drawing shows on: per unit an inclusive `[from, to]` count, or null to hide it on that unit. */
        Visibility: {
            /** Days, 1 to 366. */
            days?: (number[] | null);
            /** Hours, 1 to 24. */
            hours?: (number[] | null);
            /** Minutes, 1 to 59. */
            minutes?: (number[] | null);
            /** Months, 1 to 12. */
            months?: (number[] | null);
            /** Whether it shows on range intervals; Taji has none. */
            ranges: boolean;
            /** Seconds, 1 to 59. */
            seconds?: (number[] | null);
            /** Whether it shows on tick intervals; Taji has none. */
            ticks: boolean;
            /** Weeks, 1 to 52. */
            weeks?: (number[] | null);
        };
        /** A span of bar times, UTC seconds. */
        VisibleRange: {
            /** The last visible bar's time, UTC seconds. */
            end_utc: number;
            /** The first visible bar's time, UTC seconds. */
            start_utc: number;
        };
        /**
         * Mirror of [`VisibleRangeSnapshot`](taji_chart_objects::VisibleRangeSnapshot)
         * (`start_utc` / `end_utc`, both `i64` UTC seconds).
         */
        VisibleRangeRecord: {
            /** Window end, UTC seconds. */
            endUtc: number;
            /** Window start, UTC seconds. */
            startUtc: number;
        };
        /** The voice's speech: this header, then PCM s16le mono at `ready.output_hz`. */
        VoiceAudio: {
            /** The `caption` id of the utterance the audio belongs to. */
            id: string;
            /** This frame's number on the socket, counting from 1. */
            seq: number;
            /** `audio`. */
            type: "audio";
        };
        /** One utterance so far; a later caption with the same `id` replaces it. */
        VoiceCaption: {
            /** The agent's name on an `agent` caption, else null. */
            from: (string | null);
            /** The utterance's id on this socket. */
            id: string;
            /** `you` the user's speech, `voice` the voice's, `agent` what Taji told the voice. */
            role: ("you" | "voice" | "agent");
            /** This frame's number on the socket, counting from 1. */
            seq: number;
            /** The utterance whole so far. */
            text: string;
            /** `caption`. */
            type: "caption";
        };
        /**
         * The user began to speak over the voice, or the kernel cut a stuck turn: the
         * client stops what is playing and drops what is queued; every `audio` after
         * this frame is a later turn's.
         */
        VoiceCut: {
            /** This frame's number on the socket, counting from 1. */
            seq: number;
            /** `cut`. */
            type: "cut";
        };
        /** The session's end; the socket closes after it. */
        VoiceEnded: {
            /**
             * `not_linked` no voice provider linked (or not the one named), `vault_locked` its key
             * sealed in a vault this session has not opened, `no_agent` no conversation to bind,
             * `replaced` a newer `start` on another socket, `provider` the provider ended it, `hung_up`
             * the user hung up, `idle` the call was quiet too long, `voice` the provider lists no such voice.
             */
            reason: ("not_linked" | "vault_locked" | "no_agent" | "replaced" | "provider" | "hung_up" | "idle" | "voice");
            /** The sentence for the user. */
            say: string;
            /** This frame's number on the socket, counting from 1. */
            seq: number;
            /** `ended`. */
            type: "ended";
        };
        /**
         * A `/ws/voice` client's `audio` header: binary, in the kernel's frame layout,
         * then PCM s16le mono at `ready.input_hz`: the open microphone, heard from
         * `ready` to the socket's end.
         */
        VoiceHeard: {
            /** `audio`. */
            type: "audio";
        };
        /**
         * A voice provider linked by its row's fields. Beside `provider`: the row's
         * `fields`, each a non-empty string, and no other key.
         */
        VoiceLink: ({
            /** The voice provider's id, as `GET /read/voice` serves it. */
            provider: string;
        } & { [key: string]: string });
        /** What `voice/link` answers: the voice provider linked. */
        VoiceLinked: {
            /** The voice provider's id. */
            provider: string;
        };
        /** What `GET /read/voice` answers: one [`VoiceProvider`] per voice provider this build holds. */
        VoiceList: components["schemas"]["VoiceProvider"][];
        /** A voice provider, by its id. */
        VoiceName: {
            /** The voice provider's id, as `GET /read/voice` serves it. */
            provider: string;
        };
        /**
         * How much of a cut utterance the client played, sent after a `cut`; one naming
         * another utterance than the one the last cut ended is ignored.
         */
        VoicePlayed: {
            /** The `caption` id of the utterance the cut ended. */
            id: string;
            /** Milliseconds of its audio the client played. */
            ms: number;
            /** `played`. */
            type: "played";
        };
        /** A voice a provider offers. */
        VoicePreset: {
            /** The provider's word for the voice, what `start`'s `voice` names. */
            id: string;
            /** The voice's display name. */
            name: string;
            /** The provider's own descriptor of the voice, where it publishes one. */
            tone: (string | null);
        };
        /** A voice provider. */
        VoiceProvider: {
            /** The arm's last sentence, `null` once a link lands. */
            error: (string | null);
            /** The secret fields its link takes. */
            fields: string[];
            /** The wire word (`openai`), what `voice/*` verbs name it by. */
            id: string;
            /** The provider as a person writes it (`OpenAI`). */
            name: string;
            state: components["schemas"]["VoiceState"];
            /** The voices a session can speak in, the provider's recommended one first. */
            voices: components["schemas"]["VoicePreset"][];
        };
        /** The voice session bound: on `start`, and again on each re-bind. */
        VoiceReady: {
            /** The desk whose conversation the voice speaks for. */
            desk: string;
            /** The PCM s16le mono rate the client's `audio` is sent at, in hertz. */
            input_hz: number;
            /** The voice provider as a person writes it. */
            name: string;
            /** The PCM s16le mono rate of the kernel's `audio`, in hertz. */
            output_hz: number;
            /** The voice provider's id. */
            provider: string;
            /** This frame's number on the socket, counting from 1. */
            seq: number;
            /** That conversation's chat. */
            session: string;
            /** `ready`. */
            type: "ready";
            /** The voice in use, one of the provider's `voices` ids. */
            voice: string;
        };
        /**
         * A `/ws/voice` client's `start`: the voice session on `desk`'s conversation; sent
         * again, it re-binds to that desk with no new provider session.
         */
        VoiceStart: {
            /** The desk whose conversation the voice speaks for. */
            desk: string;
            /** A voice provider's id, as `GET /read/voice` serves it; absent, the first linked one. */
            provider: (string | null);
            /** `start`. */
            type: "start";
            /** One of that provider's `voices` ids; absent, its first. Read on the first `start` only. */
            voice: (string | null);
        };
        /**
         * Where a voice provider's link stands: `unlinked`; `locked` (linked, its secret sealed under
         * vault record `voice_<id>` in a vault this session has not opened); `linked`.
         */
        VoiceState: ("unlinked" | "locked" | "linked");
        /** The provider's connection: `reconnecting` while the arm has none, `listening` once it is back. */
        VoiceStatus: {
            /** A reply was cut by the reconnect, framed `cut` just before. */
            cut: boolean;
            /** This frame's number on the socket, counting from 1. */
            seq: number;
            /** `reconnecting` while the arm has no connection, `listening` once it is back. */
            state: ("reconnecting" | "listening");
            /** `status`. */
            type: "status";
        };
        /** What `voice/unlink` answers: the voice provider unlinked. */
        VoiceUnlinked: {
            /** The voice provider's id. */
            provider: string;
        };
        /** The delta-neutral order a [`Exec::Vol`] fill sends on the underlying. */
        VolHedge: {
            /** A `Market` or a `Limit`. */
            exec: components["schemas"]["Exec"];
        };
        /** The delta-neutral order a [`Exec::Vol`] fill sends on the underlying. */
        VolHedgeAsk: {
            /** A `Market` or a `Limit`. */
            exec: components["schemas"]["ExecAsk"];
        };
        /** What a [`Exec::Vol`]'s volatility is per. */
        VolPer: ("daily" | "annual");
        /**
         * The underlying's price a [`Exec::Vol`] is computed off: the NBBO's
         * average or its own side's.
         */
        VolReference: ("nbbo_average" | "nbbo");
        /** One underlying's volatility and volume off one chain read. */
        VolatilitySurface: {
            /**
             * When the chain read's figures stood, its `snapshot_dt`: its newest
             * row's quote time, else when it was fetched; `null` where it holds no row.
             */
            as_of: (string | null);
            atm: components["schemas"]["Atm"][];
            /** Which of the provider's feeds quoted the chain. */
            feed: (string | null);
            /** Who answered the chain. */
            provider: (string | null);
            smiles: components["schemas"]["Smile"][];
            /** The underlying's last trade the chain read states. */
            spot: string;
            tenors: components["schemas"]["Tenor"][];
            /** The chain's underlying, bare (`SPX` for `$SPX.X`). */
            underlying: string;
            /** Calls' and puts' volume by expiry and strike. */
            volume: components["schemas"]["Volume"][];
        };
        /** One strike's traded contracts on one expiry, by right. */
        Volume: {
            /** The call's volume in contracts; `null` where the vendor states none or the strike has no call. */
            calls: (number | null);
            /** Expiry date, `YYYY-MM-DD`. */
            expiry: string;
            /** The put's volume in contracts; `null` where the vendor states none or the strike has no put. */
            puts: (number | null);
            /** The OCC series root (`SPX` beside `SPXW`). */
            root: string;
            /** Strike price, shared by the call and the put. */
            strike: string;
        };
        /** A volume profile: row `k` spans `low + k·row_height` to `low + (k+1)·row_height`. */
        VolumeProfile: {
            /** Each row's volume from bars that closed below their open. */
            down: number[];
            /** The price at row 0's bottom, `null` where it is not finite. */
            low: (string | null);
            /** The busiest row. */
            poc: number;
            /** The busiest row's middle. */
            poc_price: (string | null);
            /** Each row's height in price, `null` where it is not finite. */
            row_height: (string | null);
            /** Each row's volume from bars that closed at or above their open. */
            up: number[];
            /** The value area's high edge. */
            vah: (string | null);
            /** The value area's low edge. */
            val: (string | null);
            /** The value area's first and last rows. */
            value_area: number[];
        };
        /** The symbol's volume today against `volume` shares. */
        VolumeRule: {
            join: components["schemas"]["Join"];
            predicate: components["schemas"]["Predicate"];
            /** The symbol whose volume is watched. */
            symbol: string;
            /** What the symbol's volume is compared with, in shares. */
            volume: number;
        };
        /** The symbol's volume today against `volume` shares. */
        VolumeRuleAsk: {
            join: components["schemas"]["Join"];
            predicate: components["schemas"]["Predicate"];
            /** The symbol whose volume is watched. */
            symbol: string;
            /** What the symbol's volume is compared with, in shares. */
            volume: number;
        };
        /** What a modified order rested at before. */
        Was: {
            /** Its resting price; a decimal string. */
            price: (string | null);
            /** Its stop; a decimal string. */
            stop: (string | null);
        };
        /**
         * One alert the Desk holds: a level or an instant, its
         * [`Alert`] options, its [`State`] and every fire. Each fire is also a desk note.
         */
        Watch: ({
            /** When the alert was made, UTC seconds. */
            added_utc: number;
            /** `None` is Open-ended. */
            expires_utc: (number | null);
            fires: components["schemas"]["Fired"][];
            /** The watch's id, a UUID. */
            id: string;
            /** Empty is [`Watch::message`]'s default. */
            message: string;
            /** The alert's own name, `None` for none. */
            name: (string | null);
            notify: components["schemas"]["Notify"];
            state: components["schemas"]["WatchState"];
            trigger: components["schemas"]["Repeat"];
        } | ({
            /** At most one. */
            and?: components["schemas"]["Condition"][];
            /** The interval word a move is counted in bars of, `None` with no move. */
            interval?: (string | null);
            /**
             * The alert's one session: its spot's ticks, and a drawing's or an
             * indicator's bars.
             */
            session: components["schemas"]["BarSession"];
            /** The item watched, `kind:key`. */
            symbol: string;
        } | {
            /** Closed bars back the move is measured from, for a moving `when`; `None` otherwise. */
            bars?: (number | null);
            of: components["schemas"]["Operand"];
            price?: (components["schemas"]["Operand"] | null);
            upper?: (components["schemas"]["Operand"] | null);
            /** The size of the move, for a moving `when`; `None` otherwise. */
            value?: (number | null);
            when: components["schemas"]["When"];
        } | {
            /** The price compared with; a channel's one bound, `upper` its other. */
            price: number;
            /** A channel's second price; `None` for a level. */
            upper?: (number | null);
            when: components["schemas"]["When"];
        } | {
            /** Closed bars back the move is measured from, 1 to 300. */
            bars: number;
            /** The move that trips it: price units, or percent of the close `bars` back for a `_pct` `when`. */
            value: number;
            when: components["schemas"]["When"];
        } | {
            /** The annotation's id, a UUID. */
            drawing: string;
            /** The drawing's kind, as its extend flags now make it. */
            shape: components["schemas"]["Shape"];
            when: components["schemas"]["When"];
        }) | {
            calendar: components["schemas"]["SessionCalendar"];
            fire: components["schemas"]["AlertFire"];
        });
        /** A watchlist column after the symbol, declared in the standard order. */
        WatchColumn: (("last" | "change" | "change_pct" | "volume") | "ext");
        /** The fires to mark read. */
        WatchFires: {
            /** With exactly one id, only that watch's fire at this UTC second (a log row clicked). */
            at_utc: (number | null);
            /** The watches whose fires are read; absent, every watch's. */
            ids: (string[] | null);
        };
        /** One watch. */
        WatchId: {
            /** The watch's id, a UUID. */
            id: string;
        };
        /** The watches to copy. */
        WatchIds: {
            /** The watches' ids, at least one: a new `active` watch per id, with its source's trigger and options and no fires, whatever the source's state. */
            ids: string[];
        };
        /** An alert a Desk holds, as the Alerts list reads it: what it fires on, its options, its state and what the last poll saw. */
        WatchRow: {
            /** When it was added, UTC seconds. */
            added_utc: number;
            /** The second condition, `[]` with none. */
            and: components["schemas"]["Condition"][];
            /** How many closed bars back a move counts. */
            bars: (number | null);
            /** The session calendar an instant fires on. */
            calendar: (components["schemas"]["SessionCalendar"] | null);
            /** A drawing condition's annotation id. */
            drawing: (string | null);
            /** When it expires, UTC seconds; `null` is open-ended. */
            expires_utc: (number | null);
            /** When an instant fires. */
            fire: (components["schemas"]["AlertFire"] | null);
            /** The last fire, `null` with none. */
            fired: (components["schemas"]["Fired"] | null);
            /** Every fire, oldest first. */
            fires: components["schemas"]["Fired"][];
            /** The watch's id, a UUID. */
            id: string;
            /** The interval word a move is counted in bars of. */
            interval: (string | null);
            /** A drawing or indicator condition's level at the open of the bar now this poll; `null` while `waiting` or `refused` says why, and on a price. */
            level: (components["schemas"]["Level"] | null);
            /** What a fire says; its default is built from the condition. */
            message: string;
            /** The alert's own name, `null` with none. */
            name: (string | null);
            /** The first instant an active instant lands on, UTC seconds; `null` on a level or a stopped watch. */
            next_utc: (number | null);
            /** The path of the watch, `desk/<id>/watches/<watch>`. */
            node: string;
            /** Who hears a fire. */
            notify: components["schemas"]["Notify"];
            /** An indicator condition's source. */
            of: (components["schemas"]["Operand"] | null);
            /** The source's value this poll, the spot for `price`. */
            of_value: (number | null);
            /** A price condition's price (a channel's lower), or an indicator condition's bound. */
            price: (components["schemas"]["Operand"] | null);
            /** Why no provider streams it, `null` while one does. */
            refused: (string | null);
            /** The display timezone `notify.schedule`'s hours are read in. */
            schedule_tz: string;
            /** The session its spot, a drawing's or an indicator's bars read in, `null` on an instant. */
            session: (components["schemas"]["BarSession"] | null);
            /** A drawing condition's kind, as its extend flags now make it. */
            shape: (components["schemas"]["Shape"] | null);
            /** The provider word streaming the symbol, `null` while none does. */
            source: (string | null);
            /** The newest price the feed answered. */
            spot: (number | null);
            /** Only an `active` watch is polled. */
            state: components["schemas"]["WatchState"];
            /** The item watched, `null` on an instant. */
            symbol: (string | null);
            /** How often it fires. */
            trigger: components["schemas"]["Repeat"];
            /** A channel's other price or bound. */
            upper: (components["schemas"]["Operand"] | null);
            /** A move's size in price units, or percent for a `_pct` word. */
            value: (number | null);
            /** Why a move cannot be judged yet, `null` while it can. */
            waiting: (string | null);
            /** The condition's word, `null` on an instant. */
            when: (components["schemas"]["When"] | null);
        };
        /** Only an `Active` watch is polled; the rest wait for an edit to re-arm them. */
        WatchState: ("active" | "paused" | "triggered" | "expired");
        /** A Desk's alerts, in the order they were added. */
        Watches: components["schemas"]["WatchRow"][];
        /** A Desk's watchlist: the active list's rows, every list, and how rows show. */
        Watchlist: {
            /** The figures every list shows after the symbol, in the standard order; default `last`, `change`, `change_pct`. */
            columns: components["schemas"]["WatchColumn"][];
            /** The Desk's flag per item across every list (`{"equity:NFLX": "green"}`), a flag dropped with its symbol's last row. */
            flags: { [key: string]: components["schemas"]["Flag"] };
            /** Every list, the active first. */
            lists: components["schemas"]["ListSummary"][];
            /** Whether the symbol's logo disc is shown, default `true`. */
            logo: boolean;
            /** The active list's name, `Watchlist` until renamed. */
            name: string;
            /** The active list in its order. */
            rows: components["schemas"]["WatchlistRow"][];
            /** What the symbol cell reads, `symbol` or `name`. */
            show: components["schemas"]["SymbolDisplay"];
        };
        /** One row of the active list. */
        WatchlistRow: (components["schemas"]["WatchlistSection"] | components["schemas"]["WatchlistSymbol"]);
        /** A section row. */
        WatchlistSection: {
            /** The section's name. */
            section: string;
            /** `###<name>`. */
            symbol: string;
        };
        /** A symbol row. */
        WatchlistSymbol: {
            /** `session_close` (else `last`) less `prev_close`. */
            change: (string | null);
            /** `change` in percent. */
            change_pct: (string | null);
            /** The symbol's class word, `null` for an item with none. */
            class: (string | null);
            /** `last - session_close` where the symbol trades past that close (an equity or option: an index has one session). */
            ext_change: (string | null);
            /** `ext_change` in percent. */
            ext_change_pct: (string | null);
            /** What the chart node's `view` carries as `instrument`. */
            instrument: components["schemas"]["InstrumentSpec"];
            /** The newest price off the hub's quote upstream on the symbol (the watches' one). */
            last: (string | null);
            /** The quote day's previous close, as `get/quotes` serves it: the trading day before's daily bar. */
            prev_close: (string | null);
            /** Why no provider streams it, `null` while one does. */
            refused: (string | null);
            /** The session's regular close once it ended, an equity's, option's or index's alone. */
            session_close: (string | null);
            /** The provider word streaming the symbol, `null` while none does. */
            source: (string | null);
            /** The item, `kind:key`. */
            symbol: string;
            /** The session's minutes' so far, else the latest daily bar's through `get/bars`, none bought. */
            volume: (string | null);
        };
        /**
         * What the watchlist keeps beside the active list's rows. Every field
         * defaults to the standard set, so a `desk.json` written before it reads as it
         * was.
         */
        Watchlists: {
            /** The figures each row shows after its symbol, in the standard order. */
            columns: components["schemas"]["WatchColumn"][];
            /**
             * The Desk's flag per item, across every list; the flagged lists are
             * read off it.
             */
            flags?: { [key: string]: components["schemas"]["Flag"] };
            /** Whether each row shows the item's logo. */
            logo: boolean;
            /** The active list's; `None` reads `Watchlist`. */
            name?: (string | null);
            /** The other lists, in the order made. */
            shelved?: components["schemas"]["ShelvedList"][];
            show: components["schemas"]["SymbolDisplay"];
        };
        /** A captured provider's `taji-link`, running. */
        WebStarted: {
            /** The provider's word. */
            started: string;
        };
        /** Monday first, as the schedule's chips are. */
        Weekday: ("mo" | "tu" | "we" | "th" | "fr" | "sa" | "su");
        /** One what-if's curve, at `current`'s points. */
        WhatIfCurve: {
            /** `[underlying, dollars]` at the payoff's `current` points. */
            curve: [string, string][];
            /** Days from now the legs are valued at. */
            days: number;
            /** Points added to each leg's IV (`10` is 0.25 to 0.35), floored at zero; negative lowers it. */
            iv_shift_pct: string;
        };
        /**
         * How a level [`Watch`] compares the spot with its price, the
         * conditions in menu order.
         */
        When: ("crosses" | "crosses_up" | "crosses_down" | "above" | "below" | "entering_channel" | "exiting_channel" | "inside_channel" | "outside_channel" | "moving_up" | "moving_down" | "moving_up_pct" | "moving_down_pct");
        /** A pane's measure, posted when the pane is measured and on resize: kept with the pane's view, it sizes the pane's later loads (a first paint one viewport + 100 bars, the reach and a scroll-back three viewports each; 300 bars a viewport while no window has said). */
        Width: {
            /** The default frame's px a bar, > 0. */
            spacing: number;
            /** The plot's width in px, > 0. */
            width: number;
        };
        /** `start` to `end`. */
        Window: {
            /** When the window closes. */
            end: string;
            /** When the window opens. */
            start: string;
        };
        /** `start` to `end`. */
        WindowAsk: {
            /** When the window closes. */
            end: string;
            /** When the window opens. */
            start: string;
        };
        /** The kernel's own window, started. */
        WindowStart: {
            /** `taji ui`'s flags: `--gl`, `--form <form>`, `--target <desk_id>/<name>`. */
            args: string[];
        };
        /** The window the kernel started. */
        WindowStarted: {
            /** Whether it holds this run's window key: `false` where `TAJI_UI_DIR` serves a page from disk. */
            keyed: boolean;
            /** Whether a page held a socket before the start: a second window hands its flags to that one and exits. */
            open: boolean;
        };
        /** The window's own state, `ui`. */
        WindowState: {
            /** The IANA zone the window shows times in. */
            display_tz: string;
            /** Which accounts its Book and ticket show; `paper` at every launch. */
            stage: components["schemas"]["Stage"];
        };
        /** A typed word: a product's query word or a layer's style. */
        Word: {
            /** Of `type`, within `min` and `max`. */
            default: unknown;
            /** One sentence on what the word changes. */
            doc?: (string | null);
            /** An `int` or `float` word's upper bound, inclusive. */
            max?: (number | null);
            /** An `int` or `float` word's lower bound, inclusive. */
            min?: (number | null);
            /** `^[a-z_]+$`; a product's, none of [`READ_WORDS`]. */
            name: string;
            /** What the word's value is. */
            type: components["schemas"]["WordType"];
            /** A `string` word's choices, 1 to 32 distinct, `default` one of them. */
            values?: (string[] | null);
        };
        /** A word's value type. */
        WordType: ("int" | "float" | "bool" | "string");
        /** One calendar year (UTC) of closes. */
        Year: {
            /** The year `now` is in. */
            current: boolean;
            /**
             * `[x, pct]`: `x` the share of the year gone (0 at Jan 1, 1 at the next),
             * `pct` the change since the year's first close, percent, six places.
             */
            points: [number, string][];
            /** The calendar year (UTC). */
            year: number;
        };
    };
}
