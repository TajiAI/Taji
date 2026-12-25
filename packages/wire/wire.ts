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
    "/get/calc": {};
    "/get/chains": {};
    "/get/constituents": {};
    "/get/corporate_actions": {};
    "/get/depth": {};
    "/get/details": {};
    "/get/earnings": {};
    "/get/economic": {};
    "/get/estimates": {};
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
    "/get/political_trades": {};
    "/get/quotes": {};
    "/get/ratings": {};
    "/get/screener": {};
    "/get/search": {};
    "/get/series": {};
    "/get/statistics": {};
    "/get/status": {};
    "/get/taji.paths": {};
    "/get/taji.sessions": {};
    "/get/trades": {};
    "/get/transcripts": {};
    "/held": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Held"] } } } } };
    "/plugin/{id}/frame": {};
    "/plugin/{id}/layer/{name}": {};
    "/plugin/{id}/mark": {};
    "/plugin/{id}/shader/{word}": {};
    "/plugin/{id}/shot/{n}": {};
    "/plugin/{id}/ui/{file}": {};
    "/read/agent": { get: { responses: { 200: { content: { "application/json": components["schemas"]["AgentSetup"] } } } } };
    "/read/agent/adapters": { get: { responses: { 200: { content: { "application/json": components["schemas"]["AgentOffers"] } } } } };
    "/read/agent/chats/{desk}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["ChatSessions"] } } } } };
    "/read/agent/clients/{desk}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["ClientSessions"] } } } } };
    "/read/agent/requests": { get: { responses: { 200: { content: { "application/json": components["schemas"]["AgentRequests"] } } } } };
    "/read/agent/search": { get: { responses: { 200: { content: { "application/json": components["schemas"]["ChatMatches"] } } } } };
    "/read/agent/wakes": { get: { responses: { 200: { content: { "application/json": components["schemas"]["WakeLog"] } } } } };
    "/read/approvals": { get: { responses: { 200: { content: { "application/json": components["schemas"]["ApprovalList"] } } } } };
    "/read/approvals/{id}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Approval"] } } } } };
    "/read/busy": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Running"] } } } } };
    "/read/calendar/{class}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Sessions"] } } } } };
    "/read/catalog": { get: { responses: { 200: { content: { "application/json": components["schemas"]["CatalogRows"] } } } } };
    "/read/catalog/{kind}/{id}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["CatalogRow"] } } } } };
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
    "/read/desk/{id}/badge": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Badge"] } } } } };
    "/read/desk/{id}/catalog": { get: { responses: { 200: { content: { "application/json": components["schemas"]["CatalogRows"] } } } } };
    "/read/desk/{id}/catalog/{kind}/{part}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["CatalogRow"] } } } } };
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
    "/read/desk/{id}/indicators/{name}/versions": { get: { responses: { 200: { content: { "application/json": components["schemas"]["DeskVersions"] } } } } };
    "/read/desk/{id}/instructions": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Instructions"] } } } } };
    "/read/desk/{id}/layout": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Arrangement"] } } } } };
    "/read/desk/{id}/layouts": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Layouts"] } } } } };
    "/read/desk/{id}/layouts/{lid}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Layout"] } } } } };
    "/read/desk/{id}/meta": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Meta"] } } } } };
    "/read/desk/{id}/notes": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Notes"] } } } } };
    "/read/desk/{id}/playbooks": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Playbooks"] } } } } };
    "/read/desk/{id}/playbooks/runs/{run}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["PlaybookRun"] } } } } };
    "/read/desk/{id}/playbooks/{playbook}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Playbook"] } } } } };
    "/read/desk/{id}/playbooks/{playbook}/versions": { get: { responses: { 200: { content: { "application/json": components["schemas"]["DeskVersions"] } } } } };
    "/read/desk/{id}/recipe": { get: { responses: { 200: { content: { "application/json": components["schemas"]["DeskRecipe"] } } } } };
    "/read/desk/{id}/series": { get: { responses: { 200: { content: { "application/json": components["schemas"]["SeriesBindings"] } } } } };
    "/read/desk/{id}/studies": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Studies"] } } } } };
    "/read/desk/{id}/studies/{study}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["StudyRun"] } } } } };
    "/read/desk/{id}/symbol_notes": { get: { responses: { 200: { content: { "application/json": components["schemas"]["SymbolNotes"] } } } } };
    "/read/desk/{id}/tables": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Tables"] } } } } };
    "/read/desk/{id}/tables/{table}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Table"] } } } } };
    "/read/desk/{id}/takeaway": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Takeaway"] } } } } };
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
    "/read/playbooks": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Playbooks"] } } } } };
    "/read/playbooks/{playbook}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Playbook"] } } } } };
    "/read/plugins": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Plugins"] } } } } };
    "/read/plugins/index": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Offers"] } } } } };
    "/read/plugins/{id}/health": { get: { responses: { 200: { content: { "application/json": components["schemas"]["PluginHealth"] } } } } };
    "/read/plugins/{id}/live": { get: { responses: { 200: { content: { "application/json": components["schemas"]["PluginLive"] } } } } };
    "/read/plugins/{id}/upstream": { get: { responses: { 200: { content: { "application/json": components["schemas"]["PluginUpstream"] } } } } };
    "/read/plugins/{id}/versions": { get: { responses: { 200: { content: { "application/json": components["schemas"]["PluginVersions"] } } } } };
    "/read/plugins/{id}/{n}/files": { get: { responses: { 200: { content: { "application/json": components["schemas"]["PluginFiles"] } } } } };
    "/read/recorder": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Recordings"] } } } } };
    "/read/remote": { get: { responses: { 200: { content: { "application/json": components["schemas"]["RemoteNode"] } } } } };
    "/read/reports": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Reports"] } } } } };
    "/read/reports/{id}": { get: { responses: { 200: { content: { "application/json": components["schemas"]["ReportRecord"] } } } } };
    "/read/routes": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Catalog"] } } } } };
    "/read/seasonals": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Seasonals"] } } } } };
    "/read/strategies": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Strategies"] } } } } };
    "/read/strategies/{desk}/{id}/{name}/arm": { get: { responses: { 200: { content: { "application/json": components["schemas"]["StrategyForm"] } } } } };
    "/read/trading/book": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Book"] } } } } };
    "/read/trading/book/fills": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Fills"] } } } } };
    "/read/trading/book/orders": { get: { responses: { 200: { content: { "application/json": components["schemas"]["BookOrders"] } } } } };
    "/read/trading/book/trades": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Trades"] } } } } };
    "/read/trading/exits": { get: { responses: { 200: { content: { "application/json": components["schemas"]["HeldExits"] } } } } };
    "/read/trading/{acct}/account": { get: { responses: { 200: { content: { "application/json": components["schemas"]["AccountBook"] } } } } };
    "/read/trading/{acct}/analytics": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Analytics"] } } } } };
    "/read/trading/{acct}/awaiting": { get: { responses: { 200: { content: { "application/json": components["schemas"]["AwaitingOrders"] } } } } };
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
    "/read/ui/sources": { get: { responses: { 200: { content: { "application/json": components["schemas"]["ToolSources"] } } } } };
    "/read/ui/takeaway": { get: { responses: { 200: { content: { "application/json": components["schemas"]["Takeaway"] } } } } };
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
    "/verb/agent/sign_in": {};
    "/verb/agent/start": {};
    "/verb/agent/stop": {};
    "/verb/agent/undo": {};
    "/verb/agent/unqueue": {};
    "/verb/agent/wakes/read": {};
    "/verb/approvals/{id}/approve": {};
    "/verb/approvals/{id}/decline": {};
    "/verb/approvals/{id}/edit": {};
    "/verb/channels/link": {};
    "/verb/channels/send": {};
    "/verb/channels/unlink": {};
    "/verb/clock/start": {};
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
    "/verb/desk/{id}/indicators/compare": {};
    "/verb/desk/{id}/indicators/write": {};
    "/verb/desk/{id}/indicators/{name}/seat": {};
    "/verb/desk/{id}/instruments/compare": {};
    "/verb/desk/{id}/layout/add_pane": {};
    "/verb/desk/{id}/layout/close_pane": {};
    "/verb/desk/{id}/layout/focus_pane": {};
    "/verb/desk/{id}/layout/keep": {};
    "/verb/desk/{id}/layout/move_pane": {};
    "/verb/desk/{id}/layout/popup": {};
    "/verb/desk/{id}/layout/remove_pane": {};
    "/verb/desk/{id}/layout/resize": {};
    "/verb/desk/{id}/layout/set_kind": {};
    "/verb/desk/{id}/layout/set_layout": {};
    "/verb/desk/{id}/layout/set_link": {};
    "/verb/desk/{id}/layout/set_props": {};
    "/verb/desk/{id}/layout/set_sync": {};
    "/verb/desk/{id}/layouts/add": {};
    "/verb/desk/{id}/layouts/copy": {};
    "/verb/desk/{id}/layouts/order": {};
    "/verb/desk/{id}/layouts/pick": {};
    "/verb/desk/{id}/layouts/remove": {};
    "/verb/desk/{id}/layouts/rename": {};
    "/verb/desk/{id}/notes/add": {};
    "/verb/desk/{id}/playbooks/run": {};
    "/verb/desk/{id}/playbooks/write": {};
    "/verb/desk/{id}/playbooks/{playbook}/run": {};
    "/verb/desk/{id}/playbooks/{playbook}/seat": {};
    "/verb/desk/{id}/rename": {};
    "/verb/desk/{id}/series/add": {};
    "/verb/desk/{id}/series/remove": {};
    "/verb/desk/{id}/studies/run": {};
    "/verb/desk/{id}/studies/{study}/cancel": {};
    "/verb/desk/{id}/switch": {};
    "/verb/desk/{id}/symbol_notes/add": {};
    "/verb/desk/{id}/symbol_notes/edit": {};
    "/verb/desk/{id}/symbol_notes/remove": {};
    "/verb/desk/{id}/tables/{table}/cancel": {};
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
    "/verb/link/data/reopen": {};
    "/verb/link/data/sign_out": {};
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
    "/verb/plugins/budget": {};
    "/verb/plugins/disable": {};
    "/verb/plugins/enable": {};
    "/verb/plugins/install": {};
    "/verb/plugins/live": {};
    "/verb/plugins/uninstall": {};
    "/verb/plugins/{id}/check": {};
    "/verb/plugins/{id}/dismiss": {};
    "/verb/plugins/{id}/edit": {};
    "/verb/plugins/{id}/provisional": {};
    "/verb/plugins/{id}/seat": {};
    "/verb/plugins/{id}/write": {};
    "/verb/remote/forget": {};
    "/verb/remote/link": {};
    "/verb/remote/sign_out": {};
    "/verb/remote/stop": {};
    "/verb/remote/unlink": {};
    "/verb/report/send": {};
    "/verb/report/write": {};
    "/verb/strategies/{desk}/{id}/{name}/arm": {};
    "/verb/strategies/{desk}/{id}/{name}/disarm": {};
    "/verb/strategies/{desk}/{id}/{name}/halt": {};
    "/verb/strategies/{desk}/{id}/{name}/resume": {};
    "/verb/trading/orders/{class}/place": {};
    "/verb/trading/orders/{class}/preview": {};
    "/verb/trading/orders/{class}/route": {};
    "/verb/trading/resume": {};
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
    "/verb/ui/pane_fault": {};
    "/verb/ui/point": {};
    "/verb/ui/quit": {};
    "/verb/ui/settings/set": {};
    "/verb/ui/sheet": {};
    "/verb/ui/snapshot": {};
    "/verb/ui/sounds/add": {};
    "/verb/ui/sounds/remove": {};
    "/verb/ui/sources": {};
    "/verb/ui/stage": {};
    "/verb/ui/takeaway": {};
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
            /** Why the halt is on, kept across a restart; `null` while none is. */
            halt_reason: (string | null);
            /** The venue's own margin and liquidation state, `null` from a venue that states none. */
            margin: (components["schemas"]["Margin"] | null);
            /** The venue's own money, `null` until the venue first answers and forever on an arm with none to ask. */
            money: (components["schemas"]["Money"] | null);
            /** The dollars every row of ours' stops put at risk, the venue's and the levels Taji holds alike; `null` where no row of ours has both a basis and a stop. */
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
         * Who authored the draft. `Agent` carries the session that proposed it and
         * the reason it gave, which the ticket shows.
         */
        Actor: ("Human" | {
            Agent: {
                /** The reason the agent gave. */
                rationale: string;
                /** The proposing agent's session. */
                session_id: string;
            };
        } | {
            Pane: components["schemas"]["PaneRef"];
        });
        /** JSON Patch 'add' operation representation */
        AddOperation: {
            /**
             * JSON-Pointer value [RFC6901](https://tools.ietf.org/html/rfc6901) that references a location
             * within the target document where the operation is performed.
             */
            path: string;
            /** Value to add to the target location. */
            value: unknown;
        };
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
        /** What an adjusted stop leg becomes once its price trades. */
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
        /** What an adjusted stop leg becomes once its price trades. */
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
            /** `true`: the user was shown no confirmation (One-click trading), refused 409 `one_click_off` while the setting is off; absent or `false` a confirmed send. */
            one_click: (boolean | null);
            /** Why, kept with the adoption; absent or empty 409 `reason_required`. */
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
            /** Whether it can start: for the first two, Taji's Bun is found; for the rest, the vendor's CLI is on `PATH`. */
            installed: boolean;
            /** Whether it is the last Desk's agent (`false` on all before the Agent panel has opened). */
            last: boolean;
            /** The agent's name as the panel shows it. */
            name: string;
            /**
             * Its sign-in in the browser since a start was refused for want of one; `null` before, and on an agent whose
             * sign-in runs in a terminal.
             */
            sign_in: (components["schemas"]["SignIn"] | null);
            /** The sentence when not `installed`, else `null`. */
            why: (string | null);
        };
        /** Every agent the Agent panel offers. */
        AgentOffers: components["schemas"]["AgentOffer"][];
        /** What the pane shows: `chart`, `ladder` (the focused chart's price ladder), `book` (the account's equity, positions and orders), `watchlist`, `details` (the watchlist's picked row), `alerts`, `notes`, `chain` (the option chain), `ticket` (the order ticket), `table` (the focused chart's bars and indicators as a table), `news` (headlines for a symbol), `financials` (statements, ratios and executives), `filings` (SEC filings, holdings, stakes and insiders), `calendar`, `screener`, `agent` (the conversation), or an enabled plugin's pane kind, `<plugin>.<word>`. Only a `chart` pane takes `symbol`, `timeframe` and `window`. */
        AgentPaneKind: (("chart" | "ladder" | "book" | "watchlist" | "alerts" | "notes" | "calendar" | "screener") | "details" | "chain" | "ticket" | "table" | "news" | "financials" | "filings" | "agent" | string);
        /** Where the pane lands against the anchor: `left`, `right`, `above` or `below` halves the anchor's stack, the pane on that side (a half under a pane's least size cannot split: `no_room`; in the canvas's 24 lines, columns by rows, a chart takes 6x6, a ladder 5x7, a book 7x4, a chain 9x7, any other kind 3x3); `tab` adds it to the anchor's stack as its active tab. */
        AgentPanePosition: ("left" | "right" | "above" | "below" | "tab");
        /** This kernel as an MCP server and the platforms registered with it. */
        AgentRegistration: {
            /** This kernel's absolute path, which each platform's entry runs with the one argument `mcp`. */
            bridge: string;
            /** The first request on the `agent` token, the MCP bridge's, to this state dir (RFC3339 UTC), `null` before one. */
            first_at: (string | null);
            /** One row per platform `taji register list` finds, read at boot, after each verb and on `detect` and held between: a read never spawns. `null` where this kernel has no `taji-register` program. */
            platforms: (components["schemas"]["Platform"][] | null);
        };
        /** What one request changed and what of it stands. */
        AgentRequest: {
            /** The changes Undo can take back, in the order first made. */
            changed: components["schemas"]["RequestPart"][];
            /** The request's id, a UUID, as its `prompt` frame carries it. */
            id: string;
            /** How many of `changed` a Redo puts back now. */
            redo: number;
            /** The chat that asked. */
            session: string;
            /** The changes it cannot, in the order made. */
            stays: components["schemas"]["RequestStay"][];
            /** How many of `changed` an Undo takes back now. */
            undo: number;
        };
        /** What each request to a chat's agent changed (`GET /read/agent/requests`). */
        AgentRequests: {
            /** Oldest first. */
            rows: components["schemas"]["AgentRequest"][];
        };
        /** The bridge, its platforms and the chats open on the running agent. */
        AgentSetup: {
            /** This kernel's absolute path, which each platform's entry runs with the one argument `mcp`. */
            bridge: string;
            /** The first request on the `agent` token, the MCP bridge's, to this state dir (RFC3339 UTC), `null` before one. */
            first_at: (string | null);
            /**
             * Every chat open on the running agent that was asked or loaded, highest precedence first,
             * then by session; `[]` while no agent runs.
             */
            hands: components["schemas"]["Hand"][];
            /** One row per platform `taji register list` finds, read at boot, after each verb and on `detect` and held between: a read never spawns. `null` where this kernel has no `taji-register` program. */
            platforms: (components["schemas"]["Platform"][] | null);
        };
        /** The panel closed. */
        AgentStopped: {
            /** `false` when a turn was running, or waiting on a card: the agent was left to finish it. */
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
            of?: (components["schemas"]["Operand"] | null);
            /** A level, or a channel's lower edge: a positive number, `"price"` or an indicator's plot. */
            price?: (components["schemas"]["Operand"] | null);
            /** A channel's upper edge, as `price` is. */
            upper?: (components["schemas"]["Operand"] | null);
            /** A move's size, in price or for `_pct` words in percent of the close `bars` back (at least 0.01). */
            value?: (number | null);
            /** `crosses`, `crosses_up`, `crosses_down`, `above`, `below`, `entering_channel`, `exiting_channel`, `inside_channel`, `outside_channel`, `moving_up`, `moving_down`, `moving_up_pct` or `moving_down_pct`. */
            when?: (components["schemas"]["When"] | null);
        };
        /**
         * One condition of an alert: a price level, a move, a drawing's level or an
         * indicator's, by the members it states.
         */
        AlertConditionAsk: {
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
            and?: (components["schemas"]["AlertConditionAsk"][] | null);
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
            /** The interval word a move, a drawing, an indicator or a product's column is counted in; absent, the chart pane's, which a product's column does not take. */
            interval?: (string | null);
            /** What a fire says; empty, the default. */
            message?: (string | null);
            /** The alert's name. */
            name?: (string | null);
            /** How the window tells the user. */
            notify?: (components["schemas"]["NotifyKeysAsk"] | null);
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
            fire?: (components["schemas"]["AlertFire"] | null);
            /** The interval word a move, a drawing, an indicator or a product's column is counted in; absent, the chart pane's, which a product's column does not take. */
            interval?: (string | null);
            /** What a fire says; empty, the default. */
            message?: (string | null);
            /** The alert's name. */
            name?: (string | null);
            /** How the window tells the user. */
            notify?: (components["schemas"]["NotifyKeys"] | null);
            /** An indicator's plot the condition reads in place of the price; absent, `"price"`. */
            of?: (components["schemas"]["Operand"] | null);
            /** A level, or a channel's lower edge: a positive number, `"price"` or an indicator's plot. */
            price?: (components["schemas"]["Operand"] | null);
            /** The session its spot drains in and a drawing's or an indicator's bars are read in: `regular`, `extended` or `24h`; absent, the chart's. */
            session?: (components["schemas"]["BarSession"] | null);
            /** The item watched, `kind:key`; a drawing's absent is the symbol holding it. */
            symbol?: (string | null);
            /** `once` (the default: one fire, then `triggered`) or `every` (a level's alone: at most once a minute while the condition holds). */
            trigger?: (components["schemas"]["Repeat"] | null);
            /** A channel's upper edge, as `price` is. */
            upper?: (components["schemas"]["Operand"] | null);
            /** A move's size, in price or for `_pct` words in percent of the close `bars` back (at least 0.01). */
            value?: (number | null);
            /** `crosses`, `crosses_up`, `crosses_down`, `above`, `below`, `entering_channel`, `exiting_channel`, `inside_channel`, `outside_channel`, `moving_up`, `moving_down`, `moving_up_pct` or `moving_down_pct`. */
            when?: (components["schemas"]["When"] | null);
        };
        /**
         * An alert's members: what `watches/add` takes, and what `watches/edit` changes over the watch's own (`null` clears one).
         * A level states `symbol`, `when` and `price` (a channel's `upper` too); a move `when`, `value`, `bars` and `interval`; a
         * drawing `drawing` and `when`; an indicator's condition `of` or a plot for a bound; an instant `fire` and `calendar`.
         */
        AlertSpecAsk: {
            /** One more condition, a price's or a move's, both holding on one poll. */
            and?: (components["schemas"]["AlertConditionAsk"][] | null);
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
            /** The interval word a move, a drawing, an indicator or a product's column is counted in; absent, the chart pane's, which a product's column does not take. */
            interval?: (string | null);
            /** What a fire says; empty, the default. */
            message?: (string | null);
            /** The alert's name. */
            name?: (string | null);
            /** How the window tells the user. */
            notify?: (components["schemas"]["NotifyKeysAsk"] | null);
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
        /** A point or interval the annotation is pinned to in chart space. Choose the variant by `kind`: `time_price` (a point at a time AND a price), `price_only` (a price level, any time), `time_only` (a moment in time, any price), or `time_range` (a time interval). `time` values are UTC seconds; `price` values are as the symbol is quoted. */
        Anchor: ({
            kind: "time_price";
            /** Price component, as the symbol is quoted. Bounded to [0, 1e12]; strictly-positive enforcement is applied by the ingest gate. */
            price: number;
            /** Time component, in UTC seconds since the Unix epoch. Bounded to roughly the years 1900..2200 — a finite window that blocks `f64` overflow, not a data-availability claim. */
            time: number;
        } | {
            kind: "time_only";
            /** Time, in UTC seconds since the Unix epoch (years ~1900..2200). */
            time: number;
        } | {
            kind: "price_only";
            /** Price, as the symbol is quoted. Bounded to [0, 1e12]; strictly-positive enforcement is applied by the ingest gate. */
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
            /** The `summary` without its ` on <account>`: the act's words then, as in the `summary`, any `: <reaches>`; for a card that draws the account apart. */
            act: string;
            /** The chat that parked it, else `null`; `null` for a pane's. */
            agent: (components["schemas"]["ChatRef"] | null);
            /** What the verb is sent with, any verb's body: a `link` verb's only its `venue`, `provider`, `env`, `live`, `hours` and `approved`, `link/prefer`'s its `kind`, `class`, `product` and `value`, `link/account/alias`'s its `id` and `alias`, a strategy's `arm` its `digest` and its `resume` `{}`, every other field being sent on approval but never read back. */
            body: unknown;
            /** The scope that approved or declined it. */
            by: (components["schemas"]["Scope"] | null);
            /** The outside agent that parked it, by what it calls itself: a label, never a grant. `null` for a chat's, a pane's or one that told no name. */
            client: (components["schemas"]["ClientRef"] | null);
            /** Whether `approvals/<id>/edit` would take its order as it stands, into a ticket that holds none. */
            editable: boolean;
            /** The Unix second from which it can no longer be approved: an hour after it parked, or sooner the end of its order's session. */
            expires_at: number;
            /** The approval's id, a UUID. */
            id: string;
            /** The item the order it places trades, a spread's its `spread:` one, for a live quote beside it; `null` for any act that places none. */
            item: (string | null);
            /** Why nothing is sent once `expires_at` passes: what ended then. */
            missed: string;
            /**
             * Each Desk custom, with its badge as of the park, and each written
             * plugin version, with the hosts it reaches, the agent that asks read
             * since its own last order, oldest first; empty for none and for any act
             * but an order.
             */
            origin: components["schemas"]["Sourced"][];
            /** The pane that asked it, a pane's `draft/place`; else `null`. */
            pane: (components["schemas"]["PaneRef"] | null);
            /** The Unix second it parked. */
            parked_at: number;
            /** The `preview` answer of the order it places, `null` where that was refused; a strategy's `arm` its whole arm form (`StrategyForm`, whose `lines` are what you approve), its `resume` its row (`Strategy`); `null` for any other verb. */
            preview: unknown;
            /** The sent verb's answer, a refusal at the last moment included; an expired one's, why nothing was sent. */
            result: (components["schemas"]["ApprovalResult"] | null);
            /** The held verb's target. */
            route: string;
            /** What it puts at stake, in the person's words: its verb, one sentence, its figures and labelled rows. */
            stakes: components["schemas"]["Stakes"];
            state: components["schemas"]["ApprovalState"];
            /** The act in the ticket's words then ` on <account>` for an order, a link verb's act and its venue or provider and env, `<act> on <account>` for any other verb, a withdrawal's then `: withdraws <exit>; …; leaves <n> <symbol> share[s] bare`. */
            summary: string;
            /**
             * Why the act waits for the user, one sentence: for a live account,
             * a gated act, or a pane's place, which always waits.
             */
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
            /** `true`: the user was shown no confirmation (One-click trading), refused 409 `one_click_off` while the setting is off; absent or `false` a confirmed send. */
            one_click: (boolean | null);
            /** The plan node's `rev` as the sender read it: 409 `rev` when the plan reads another or none, nothing armed. */
            plan_rev: number;
            /** The staged draft's `rev`, exactly when the plan's entry is that draft, as `draft/place`'s. */
            rev: (string | null);
            /** An item as `draft/stage` takes it. */
            symbol: string;
        };
        /** One answer of an arrangement. */
        ArrangedAnswer: {
            /** When it opened, UTC seconds. */
            at_utc: number;
            /** Whether a study on the Desk ranked the stored table a `taji.table` answer shows, or tested any column of the written plugin's product a `taji.table` or `taji.card` answer reads; `null` for any other, and where the tree embeds the layout (`GET /`). */
            badge: (components["schemas"]["Badge"] | null);
            /** The agent thread that asked, where the wire knew it (`x-taji-chat`). */
            chat: (string | null);
            kind: components["schemas"]["PaneKindRecord"];
            /** When it was last focused, UTC seconds; it ends a day after. */
            last_focus_utc: number;
            lease: (components["schemas"]["ArrangedLease"] | null);
            /** The written plugin version whose product it shows (a `taji.table` or `taji.card` over the product, or a lease layer of its `[[ui.layers]]`): its `<id>@N` and the hosts it reaches, `badge` `null`; `null` for any other, and where the tree embeds the layout (`GET /`). */
            origin: (components["schemas"]["Sourced"] | null);
            /** Its id, which `focus_pane`, `close_pane`, `set_props` and `keep` take; kept, the pane's. */
            pane_id: number;
            /** Held to its kind's schema; `null` none, and where `unread` is there. */
            props: unknown;
            /** The provider it is pinned to, as a pane's `provider`; absent with none. */
            provider?: (string | null);
            /** As a pane's `sentence`: a view's, or the fault's, the wait's or the `unread` words; `null` while `live` and as `state` is. */
            sentence: (string | null);
            /** As a pane's `state` says it, for a `taji.view` (`ready`, `no_data`, `not_built`) and a `taji.table` or `taji.card` over a written plugin's product (`live`, `fault`, `checking`, `waiting`, `stale`; `ready` for a disabled plugin's); `unread` where `unread` is there; `null` for any other, and where the tree embeds the layout (`GET /`). */
            state: (components["schemas"]["State"] | null);
            /** The kernel's words for what it shows; `null` where it has none, which the window draws as its kind's label. */
            title: (string | null);
            /** As a pane's `unread`. */
            unread?: (string | null);
        };
        /** The layers an answer draws on one chart while it is shown. */
        ArrangedLease: {
            /** The chart pane's id; it may since have closed. */
            chart: number;
            layers: components["schemas"]["LeasedLayer"][];
            /**
             * The item its layers read, `kind:key`: the window draws them only while
             * the chart shows it; `null`, whatever the chart shows. Either way each
             * `read`'s query is prefixed with the chart's symbol as `symbols=`.
             */
            symbol: (string | null);
        };
        /** One pane of an arrangement: the store's own record of it. */
        ArrangedPane: {
            /** Whether a study on the Desk ranked the stored table a `taji.table` pane shows, tested the indicator a `taji.card` shows, or tested any column of the written plugin's product a `taji.table` or `taji.card` reads; `null` for any other, and where the tree embeds the layout (`GET /`). */
            badge: (components["schemas"]["Badge"] | null);
            /** The tool the pane was built from, as a recipe's `from` named it; absent for none. */
            from?: (string | null);
            /**
             * Per-pane indicator bindings (`ChartEngine.chart_objects`), each as the
             * persistence-safe `IndicatorBindingSnapshot` + the live object's z/visible/
             * locked. Sorted by `definition` then `z_index` for a deterministic order.
             */
            indicators: components["schemas"]["IndicatorRecord"][];
            kind: components["schemas"]["PaneKindRecord"];
            /** The link group the pane is in, on any kind (`layout/set_link`); absent in none. A non-chart pane follows its group's first chart in tree order, the popup last. */
            link?: (components["schemas"]["SyncGroup"] | null);
            /** The written plugin version whose product it shows (a `taji.table` or `taji.card` over the product, or a chart layer of its `[[ui.layers]]`, the first in definition order): its `<id>@N` and the hosts it reaches, `badge` `null`; `null` for any other, and where the tree embeds the layout (`GET /`). */
            origin: (components["schemas"]["Sourced"] | null);
            /** `u32` mirror of `PaneId`. */
            paneId: number;
            /** The pane's props, as its kind defines them; absent for a kind with none. */
            props?: unknown;
            /** The provider the pane is pinned to (`chart/<pane>/set_provider`), by its wire word, linked still or not: each of the pane's reads that takes a pin and names no provider asks it; absent with none. */
            provider?: (string | null);
            /** The `GET` routes the pane draws, as its plugin's `[[ui.panes]]` names them, `[]` for a core pane or a kind no plugin declares; absent where the tree embeds the layout (`GET /`), which holds no plugin. */
            reads?: (string[] | null);
            /** That item's sentence, `Needs order book on equities: link Schwab`; a written plugin's pane's the fault's or the wait's words (`mine@3 threw at main.py:12: ZeroDivisionError: division by zero`), `null` while `live`; an `unread` pane's, that it is kept as it was saved; `null` as `state` is. */
            sentence: (string | null);
            /** Whether its data is linked, as the Desk's own recipe's `GET /read/desk/<id>/recipe` item for it judges (`ready`, `no_data`, `not_built`), a `taji.view`, the popup too, on its parts, `not_built` where nobody holds what one reads; for a `taji.table` or `taji.card` over a written plugin's product, `checking` while a write of it checks (its sentence naming the version checked, `mine@4: checking`), `waiting` while its `[sign_in]` is unlinked, `stale` where its version seated no longer loads, `fault` where its health reads `fault`, or where that version threw since its seat on a read of the pane's product and words (`symbols` among them) and no such read was served after, `no_data` and `not_built` as judged (a disabled plugin's pane among them, never `fault`), else `live`; `unread` for any pane, the popup too, where `unread` is there; `null` for a pane no item judges (the popup, or any pane where that recipe does not check) and where the tree embeds the layout (`GET /`). */
            state: (components["schemas"]["State"] | null);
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
            /** The kernel's words for what a stock pane shows (its product's description, its study's lead, its table's title); `null` for any other kind, where it has none, and where the tree embeds the layout (`GET /`). */
            title: (string | null);
            /** Why this Taji cannot read the `props` stored for the pane, which are then absent here and kept as stored until `layout/set_props` replaces them whole; absent where it can. */
            unread?: (string | null);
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
            /** The providers, by id, unlinked or linked with their data off, that would serve the needs the sentence names unserved; absent when none would, and where `state` is not `no_data`. */
            would?: string[];
        };
        /**
         * What a Desk's panes are arranged as: the record's own topology, and one
         * object per pane beside it, the window whole as data.
         */
        Arrangement: {
            /** The panes an agent's reply opened, in no layout until kept, in the order they opened (`layout/add_pane {provisional}`). */
            answers: components["schemas"]["ArrangedAnswer"][];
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
            /** The answer focused last, which the window shows; `null` with none. */
            shown: (number | null);
            /** The active layout's pane sync. */
            sync: components["schemas"]["Sync"];
        };
        /** How a provider's live reads arrive: pushed, or asked every `every_s`. */
        Arrival: ("stream" | "poll");
        /** Per-asset-class capability flags. */
        AssetCapability: {
            /** Whether Taji reads the venue's data in this class. */
            data: boolean;
            /** Whether options on an index underlying are sent. */
            index_underlyings: boolean;
            /** Whether Taji sends the venue multi-leg options. */
            multi_leg: boolean;
            orders: components["schemas"]["OrderCoverage"];
            /** Whether Taji sends the venue orders in this class. */
            trade: boolean;
        };
        /** A parameter Taji defaulted (Guide11). */
        Assumed: {
            /** The spec member defaulted. */
            param: string;
            /** What it was taken as. */
            value: components["schemas"]["AssumedValue"];
        };
        /** What a defaulted parameter was taken as. */
        AssumedValue: (string | number | number[]);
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
            /** The wire's version the client speaks (`info.version`, `x-taji-api`): any but this kernel's closes 4400, saying both. */
            api: (string | null);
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
            /** The Unix second from which it can no longer be approved: an hour after it parked, or sooner the end of its order's session. */
            expires_at: number;
            /** What the card shows of it, the approval's `summary`. */
            summary: string;
            /** Whether a page holds `/ws/live` open to approve it in. */
            window: boolean;
        };
        /** A pending approval's order on one instrument, as a chart draws it. */
        AwaitingOrder: {
            /** The approval's id. */
            approval: string;
            /** The staged draft a `draft/place` names; `null` for any other. */
            draft_rev: (string | null);
            order_type: components["schemas"]["OrderType"];
            /** The limit, else the stop; `null` for a market order. */
            price: (string | null);
            /** How many it orders: shares, contracts or coins. */
            qty: string;
            side: components["schemas"]["AwaitingSide"];
            /** Each exit's stop, tranche order. */
            stops: string[];
            /** Its item, as `trading/<acct>/orders` rows spell it (`equity:AAPL`). */
            symbol: string;
            /** Each exit's take, tranche order. */
            takes: string[];
        };
        /** Each pending approval on an account that places one instrument, oldest first. */
        AwaitingOrders: {
            rows: components["schemas"]["AwaitingOrder"][];
        };
        /** An awaiting order's side. */
        AwaitingSide: ("buy" | "sell");
        /** The side the price axis draws on. */
        Axis: ("right" | "left");
        /** Whether a study tested a signal, and what it found. */
        Badge: {
            /** When that study ran, UTC seconds; `null` untested. */
            at_utc: (number | null);
            /** `<hits> of <n>` off that row's periods; absent untested. */
            short?: (string | null);
            /** That study's id; `null` untested. */
            study: (string | null);
            /** Whether a `done` study on the Desk holding a card names it. */
            tested: boolean;
            /**
             * `untested`, or `tested on <symbols>, <trigger words>: <lead>: <verdict>`
             * off the newest such study's first row; `tested on the source's times:
             * <symbols>, …` where that study held an event from a row its source
             * stated the time of.
             */
            text: string;
        };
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
            /** The capital the row's strategies in force set aside (`link.accounts[].allocated_usd`), dollars. */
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
            /** The classes the row's venue declares it trades. */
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
            /** The dollars every row of ours' stops put at risk, the venue's and the levels Taji holds alike; `null` where no row of ours has both a basis and a stop. */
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
            /** The venue's execution id; an execution is listed once per id. */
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
        /** What a depth book covers, each `null` where the source does not say. */
        BookScope: {
            /** The levels a side holds. */
            levels: (number | null);
            /** The venues the book joins, by MIC. */
            venues: (string[] | null);
        };
        /** Each figure the sum over the rows that state it, `null` where none does. */
        BookTotals: {
            /** How many rows the stage has. */
            accounts: number;
            /** The capital the rows' strategies in force set aside, dollars; `null` on a book with no rows. */
            capital_allocated_usd: (string | null);
            /** The rows' cash summed; the rows that state none are `unstated.cash`. */
            cash: (string | null);
            /** The `day_pnl` of the rows stating both over the equity their day started on. */
            day_pct: (string | null);
            /** Today's P&L of the rows that state it, summed; the others are `unstated.day_pnl`. */
            day_pnl: (string | null);
            /** The rows' equities summed; the rows that state none are `unstated.equity`. */
            equity: (string | null);
            /** The dollars every row of ours' stops put at risk, summed over the rows that state it; the others are `unstated.open_risk`. */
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
            /** Quantity-weighted over the exit side so far; `null` before its first fill or when any part of the side is unpriced. */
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
            /**
             * `null` on a trade opened by a lot older than Taji's record of the
             * account.
             */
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
        /** A bars buy of one item, written into the store. Members in name order. */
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
        /** What `breaks/<break_id>/adopt` answers once the adoption is recorded. */
        BreakAdopted: {
            /** `ADOPTED <instrument> <expected> -> <actual>`. */
            answer: string;
            /** The path of the node the verb acted on. */
            node: string;
            /** The `/ws/live` number of the last frame the verb sent, absent where it sent none: a frame at or past it covers the change. */
            seq?: number;
        };
        /** What kind of break it is: how Taji's book and the venue's differ. */
        BreakKind: (("SignFlipped" | "PositionMissing" | "QuantityShort" | "QuantityExcess" | "UnconfirmedQuantity") | "OrderMissing" | "CryptoFee" | "UnspelledLeg");
        /**
         * One open break between this account's book and its venue: the position
         * Taji records differs from the one the venue reports. Decimals as text.
         */
        BreakRow: {
            /** The venue's net. */
            actual: string;
            /** The break's id, the same across its sightings. */
            break_id: string;
            /** Seen identically twice: only a confirmed break can be adopted. */
            confirmed: boolean;
            /** The net position Taji's book records. */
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
        /** Who vouches for an expected answer. */
        By: ("trader" | "hand" | "last");
        /** What this device keeps: one handle per class and interval of bars. */
        Cache: {
            rows: components["schemas"]["Handle"][];
        };
        /**
         * A bars ask a stored series already covers: it bought nothing and cost nothing.
         * Members in name order.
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
        /** A `calendar` pane's props. */
        CalendarProps: {
            /** The today view's regime box, from the sign of this column's latest value. */
            regime: (components["schemas"]["ColumnRead"] | null);
            /** The symbols whose earnings the today view lists. */
            symbols: string[];
            /** The head's words; the kind's label when unset. */
            title: (string | null);
            /** What it draws; the week when unset. */
            view: components["schemas"]["CalendarView"];
        };
        /** A calendar's view. */
        CalendarView: ("week" | "today");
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
         * What the account's venue declares it supports for equities: what it
         * excludes is excluded here. The MCP bridge describes its trading tools from
         * this.
         */
        Capability: {
            /** Who holds an order's `constraints.activate` price rule, per class. */
            activate: components["schemas"]["Activation"];
            /**
             * What the venue trades and serves for equities, and the orders Taji
             * sends it.
             */
            capabilities: components["schemas"]["AssetCapability"];
            /** What the venue holds of a protective order over equities. */
            protection: components["schemas"]["ProtectionCapability"];
            /** Whether the venue re-prices a working order in place. */
            replace: components["schemas"]["Replace"];
        };
        /** What a capture answers: the pane's pixels or its text. */
        CaptureAs: ("png" | "text");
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
            /** `png` for the picture, `text` for the pane's rendered text. */
            as: components["schemas"]["CaptureAs"];
            /** The capture's id, which `ui/captured`'s `id` names. */
            id: string;
            /** The window or one pane. */
            of: components["schemas"]["CaptureOf"];
            /** The pane to capture, `null` for the active one or the window. */
            pane: (string | null);
        };
        /** The page's answer to `changed ui/capture`: a PNG, a pane's text, or why there is none. */
        Captured: {
            /** Why there is no answer; exactly one of `png`, `rendered` and `error` is sent. */
            error?: (components["schemas"]["CaptureFailure"] | null);
            /** The `id` the `changed` frame's `record` carried. */
            id: string;
            /** The PNG in base64. */
            png: (string | null);
            /** The pane's text, for an `as=text` ask. */
            rendered: (components["schemas"]["Rendered"] | null);
        };
        /** What a study answers. */
        Card: {
            /** Every parameter Taji defaulted (Guide11). */
            assumed: components["schemas"]["Assumed"][];
            /** One bar of it, singular: `day`, `hour`. */
            bar: string;
            /**
             * Where it measured more than one symbol, each one's rows in `symbols`'
             * order, as a study of that symbol alone reads them; empty otherwise. A
             * card linked to a chart draws its symbol's.
             */
            by_symbol: components["schemas"]["SymbolRows"][];
            /** Whether returns are net of costs. */
            costs: string;
            /**
             * The line every card carries: what it reports is the past, not
             * advice, each event judged at its bar's close.
             */
            fixed: string;
            /** The first bar measured, UTC seconds; `null` with none. */
            from_utc: (number | null);
            /**
             * Each symbol not measured, and why; and each measured one whose events
             * or base bars had no benchmark bar at the start or end of their span,
             * those not counted.
             */
            gaps: components["schemas"]["Gap"][];
            /**
             * An earnings study run with `each_event` beside a store: for how many
             * of its reports the options' implied move was recorded, and since when;
             * absent otherwise.
             */
            implied_moves?: (string | null);
            /**
             * `Events chosen by your agent.` where the agent chose the events;
             * `null` otherwise.
             */
            listed: (string | null);
            /** The spec's `only` in words, "Only where gap is above 0"; `null` unnarrowed. */
            narrowed: (string | null);
            /**
             * With `near`, the counted days most like today; `null` otherwise or
             * with nothing measured.
             */
            near?: (components["schemas"]["Near"] | null);
            /**
             * A rank study's: the ranking's inputs that were not point-in-time,
             * named; `null` with none.
             */
            not_point_in_time: (string | null);
            /** Other studies on these symbols on this desk in the last 90 days. */
            on_focus: number;
            /**
             * Where it reads products only the recorder holds (a stored plugin
             * product, a chain, a tape column), "Recorded history starts on
             * YYYY-MM-DD.", the latest New York day of their first held rows;
             * absent otherwise.
             */
            recorded_from?: (string | null);
            /** One per horizon in the spec's order. */
            rows: components["schemas"]["Row"][];
            /** A kept study's periods entering since Keep; `null` unkept. */
            since_kept: (components["schemas"]["SinceKept"] | null);
            /** What it read; empty on a card stored before cards carried it. */
            sources: components["schemas"]["CardSources"];
            /** Each of the spec's `splits`, its events scored apart by side. */
            splits?: components["schemas"]["SplitCard"][];
            /**
             * `On the source's own times, which Taji cannot check.` where an event
             * came from a row its source stated the time of; `null` otherwise.
             */
            stated: (string | null);
            /** Whether delisted symbols are in the sample. */
            survivorship: string;
            /** The symbols measured; each of the rest is one of `gaps`. */
            symbols: string[];
            /** The bars' interval word. */
            timeframe: string;
            /** The last bar measured. */
            to_utc: (number | null);
            /** This study's place in its lineage: variant k of n. */
            variant: number;
            /** Studies in its lineage when it ran, this one included. */
            variants: number;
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
        /** A part of a study's card shown alone. */
        CardPart: ("head" | "distribution" | "near" | "today" | "splits");
        /** The pick a permission card was answered with. */
        CardPicked: {
            /** The `optionId` sent. */
            option: string;
            /** The card's request id. */
            request: string;
        };
        /** A `taji.card` pane's props. */
        CardProps: (components["schemas"]["StudyCard"] | components["schemas"]["ProductCard"] | components["schemas"]["IndicatorCard"]);
        /** What a study read: one set for all its rows. */
        CardSources: {
            /** The provider ids whose bars or events it measured, in the hub's order. */
            providers: string[];
            /**
             * Each Desk custom, written plugin version or process plugin whose output
             * it read (a trigger operand, its events' product), `badge` `null`.
             */
            tools: components["schemas"]["Sourced"][];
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
            /** The wire's version. */
            api: string;
            /** The refusals every route may answer besides those its row names. */
            refusals: components["schemas"]["RefusalCode"][];
            /** One row per `GET` and per `POST` the header table documents, then each enabled plugin's verbs and products. */
            rows: components["schemas"]["Route"][];
            /** This kernel's version. */
            version: string;
        };
        /** One column of a product's rows. */
        CatalogColumn: {
            /** The column's name in each row. */
            name: string;
            /** Whether a row may hold no value there. */
            nullable: boolean;
            /** Its type's word. */
            type: string;
            /** Whether a watchlist takes it as a column of this product. */
            watch: boolean;
        };
        /** What a row is. */
        CatalogKind: (("indicator" | "pane" | "playbook" | "plugin") | "layer" | "product");
        /** One part a desk can be composed of. */
        CatalogRow: {
            /** What it is, one sentence; empty where nothing says. */
            about: string;
            /** Whether a study on the Desk tested it: an indicator or layer row of a Desk's catalog. */
            badge?: components["schemas"]["Badge"];
            /** A product's columns; `null` for a core product its route types none of. */
            columns?: (components["schemas"]["CatalogColumn"][] | null);
            /** A playbook's: whether it has a `## Desk`. */
            desk?: boolean;
            /** The expected answers this version of an indicator was held to; absent with none. */
            expected?: components["schemas"]["IndicatorAnswer"][];
            /** A pane's: whether `write {from: "<id>"}` starts a written plugin from it. */
            forkable?: boolean;
            /**
             * Unique within its kind: an indicator's `definition` (`name@<version>`,
             * a plugin's script's bare `name`, a Desk custom's `name@<N>`), a layer's
             * or plugin pane's `<plugin>.<word>`, a core pane's kind, a product's
             * word, a playbook's id, a plugin's id.
             */
            id: string;
            /** An indicator's or layer's face, what `add_indicator` binds. */
            indicator?: components["schemas"]["Indicator"];
            kind: components["schemas"]["CatalogKind"];
            /** What data it reads. */
            needs: components["schemas"]["DataNeed"][];
            origin: components["schemas"]["Origin"];
            /** The id of the plugin that adds it. */
            plugin?: string;
            /** On each class `needs` are read at, those no linked, on provider serves; empty where it reads none. */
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
                /**
                 * What it says to a person: `Ready: bars from Yahoo`, or
                 * `Needs order book on equities: link Schwab or turn on Alpaca`. A
                 * written plugin's product leads with its seated `<id>@N`
                 * (`mine@2: Ready: bars from Yahoo`), and reads `mine@2: checking` while
                 * a write of its id checks, and `mine@2: waiting for you to type its key`
                 * (or `to sign in`) while its `[sign_in]` is unlinked.
                 */
                sentence: string;
                /**
                 * The same in a list's few words: `Ready · Yahoo Finance`,
                 * `Needs a source · Alpaca, Databento +2` or `Not available`; a written
                 * plugin's product checking or waiting for you, its `sentence`.
                 */
                short: string;
            }[];
            /** An indicator's or layer's settings, a pane's props, a product's query words, a playbook's params, as a JSON Schema. */
            schema?: components["schemas"]["Schema"];
            /** The script's Rust source, a playbook's file text. */
            source?: string;
            /** A layer's: whether some source reads its product `live`; false, a history-only product, whose stream the hub refuses. */
            streams?: boolean;
            /** The word a list shows. */
            title: string;
            /** What it also reads when served; readiness judges `needs` alone. */
            uses: components["schemas"]["DataNeed"][];
            /** That plugin's version. */
            version?: string;
        };
        /** `GET /read/catalog`: the rows asked for. */
        CatalogRows: {
            rows: components["schemas"]["CatalogRow"][];
        };
        /**
         * A `chains` buy's answer: the read's `Answer`, each part's `rows` its chain
         * `{expiries, rows, spot, feed}`.
         */
        ChainAnswer: { [key: string]: unknown };
        /**
         * One contract of a chain. `contract` is its OCC-21 compact symbol,
         * `root` its OCC series (`SPX` beside `SPXW`). Every figure the vendor does
         * not state is absent: `facts` holds what the vendor states alone (its
         * `multiplier` never assumed 100), and `ts: None` is a listing with no quote.
         */
        ChainRow: {
            /** The best ask per share. */
            ask?: (string | null);
            /** σ solved from the ask, as `bid_iv` is from the bid. */
            ask_iv?: (string | null);
            /** Contracts at the best ask. */
            ask_size?: (number | null);
            /** The best bid per share. */
            bid?: (string | null);
            /**
             * σ solved from the bid and from the ask, always Taji's (`computed`): no
             * vendor states them.
             */
            bid_iv?: (string | null);
            /** Contracts at the best bid. */
            bid_size?: (number | null);
            /**
             * The underlying's price at expiry where a position opened at the mid breaks even: the
             * vendor's where it states one, else Taji's (`computed`), strike ± `mid`.
             */
            breakeven?: (string | null);
            /**
             * The figures Taji computed from an option model where the vendor
             * stated none; empty, every present figure is the vendor's. Not stored.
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
            /** Contracts in the last trade. */
            last_size?: (number | null);
            /** The last print's vendor time where the vendor dates only that. */
            last_ts?: (string | null);
            /** `(bid + ask) / 2`, absent unless both sides are above zero. */
            mid?: (string | null);
            /** Contracts open, as the vendor states it. */
            open_interest?: (number | null);
            /** The vendor's where it states them, else Taji's model. */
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
         * A verb that may wait for approval: its own answer when sent, else the
         * parked act awaiting the user.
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
        /** What `GET /read/channels` answers: one row per messaging channel this build holds. */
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
            /** The legend's chevron folded the price's rows into one line of their names. */
            indicators_folded: boolean;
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
            /** Why the pane's first load was refused, in the hub's words; `null` while it loads, once it has loaded, and on a Desk not active. */
            error: (string | null);
            /** What the symbol is and trades by, `null` with no symbol. */
            instrument: (components["schemas"]["InstrumentSpec"] | null);
            /** The price axis drawn top to bottom. */
            invert: boolean;
            /** A spread pane's legs drawn in dollars beside its net. */
            legs: boolean;
            /** The pane's chart-syncing group, `null` in none. */
            link: (components["schemas"]["SyncGroup"] | null);
            /** Whether the kernel is still reading history for the pane: its first load, an older read in flight, or a history floor not yet met. `false` once nothing more arrives without a new verb or scroll: after a refused first load (`error` says why), and on a Desk not active, whose panes the kernel reads nothing for until `POST /verb/desk/<id>/switch` makes it active. */
            loading: boolean;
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
            /** The event's payload as the agent gave it; `null` when it was not JSON. */
            data: components["schemas"]["ChatData"];
            /** The chat's event name as the agent frames it (`prompt`, `update`, `question`, `done`, `turn`, `closed`, ...), whose payload `data` is. */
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
            /** The agent's id. */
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
            /** Six at most, each 5 MiB decoded and 10 MiB together, sent as ACP `image` blocks. */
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
        /** A chat of the running agent: the session, the agent's id and name. */
        ChatRef: {
            /** The agent's id. */
            agent: string;
            /** The agent's name. */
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
            /** The agent's id. */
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
            /** The agent's id. */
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
        /** How far back each read reaches for one class, one row per product and granularity some provider serves: a product none holds a past of is `today`. */
        ClassCoverage: {
            /** One of `classes` on `data/coverage`. */
            class: string;
            /** The session an intraday chart of the class is born on and an alert naming none reads: the last chosen on a chart of the class (`chart.session.<class>`), else a future's `extended` and any other class's `regular`. */
            default_session: components["schemas"]["EquitySession"];
            rows: components["schemas"]["HistoryRow"][];
        };
        /** A class a source serves a minute or more late. */
        ClassDelay: {
            /** One of `classes` on `data/coverage`. */
            class: string;
            /** The source's least `lag_s` over the class's products. */
            lag_s: number;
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
         * Tri-state label edit for a patch's `label`: `Set` writes a label,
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
            /** The first id of the Agent panel's agents that the lowercased `name` holds. */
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
            /** The Agent panel agent's id its name holds, for the mark beside it. */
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
        /** The test clock, started. */
        ClockStarted: {
            /** The clock's reading after the start, RFC 3339. */
            now: string;
        };
        /** What `watches/clone` answers: the copies made. */
        ClonedWatches: {
            /** The copies' ids, in the order of the ids asked. */
            ids: string[];
            /** The path of the Desk's watches. */
            node: string;
        };
        /** The side a `touches` close is judged on. */
        Closes: ("below" | "above");
        /** A refusal's code: one condition, answered with one status. */
        Code: ("action" | "alias" | "approved" | "at_utc" | "bad_agent" | "bad_args" | "bad_ask" | "bad_column" | "bad_config" | "bad_desk" | "bad_device" | "bad_props" | "bad_recipe" | "bad_session" | "class" | "content" | "continuous" | "current" | "data_budget" | "edit" | "env" | "fields" | "hours" | "id" | "ids" | "images" | "kind" | "lookahead" | "mentions" | "name" | "no_props" | "on" | "option" | "password" | "q" | "reads" | "source" | "target_from" | "text" | "title" | "too_many" | "upgrade" | "url" | "value" | "venue" | "wrong_class" | "code" | "login" | "passkey" | "token" | "unauthorized" | "budget" | "hand" | "not_forkable" | "origin" | "plugin_disabled" | "reports_off" | "scope" | "secret" | "state_dir" | "account" | "chat" | "desk" | "device" | "field" | "flow" | "layout" | "list" | "no_approval" | "no_binding" | "no_capture" | "no_channel" | "no_code" | "no_dataset" | "no_expiry" | "no_group" | "no_node" | "no_pane" | "no_plan" | "no_product" | "no_verb" | "not_found" | "not_listed" | "note" | "pane" | "proposal" | "provider" | "queued" | "report" | "request" | "series" | "session" | "sound" | "step" | "symbol" | "task" | "unknown" | "unknown_pane" | "unknown_route" | "unknown_split" | "version" | "wake" | "watch" | "not_a_proxy" | "account_required" | "already_sealed" | "ambiguous" | "arming" | "base" | "bounds" | "budget_unset" | "busy" | "callback" | "cancelled" | "captcha" | "changed" | "claim" | "class_required" | "class_unsupported" | "client_id" | "closing" | "consent" | "declined" | "denied" | "device_invalid" | "device_unavailable" | "draft_occupied" | "duplicate" | "editing" | "env_mismatch" | "exchange" | "expired" | "extended_bracket" | "fetch_first" | "fetching" | "flat" | "full" | "gateway" | "halted" | "held" | "held_exits" | "history_loading" | "holds_exits" | "holds_secret" | "idle" | "in_flight" | "incapable" | "installed" | "invalid_key" | "journal" | "key" | "last_layout" | "linking" | "list_full" | "list_shown" | "live_closed" | "live_grant" | "live_intent" | "locked" | "manifest" | "many_agentic" | "method" | "move_first" | "moved" | "no_accounts" | "no_agent" | "no_agentic" | "no_basis" | "no_desk" | "no_device" | "no_feed" | "no_images" | "no_multiplier" | "no_room" | "no_route" | "no_sessions" | "no_source" | "no_spot" | "no_window" | "node" | "not_active" | "not_adoptable" | "not_bound" | "not_by_hand" | "not_comparable" | "not_confirmed" | "not_halted" | "not_installed" | "not_live" | "not_open" | "not_reopenable" | "not_running" | "not_sealed" | "not_sighted" | "not_signed_in" | "not_working" | "parked" | "partly_filled" | "nothing_staged" | "nothing_to_compare" | "one_click_off" | "penalized" | "popup_open" | "port" | "queue" | "reach" | "reason_required" | "record" | "redirect" | "refused" | "register_refused" | "rejected" | "report_url" | "rev" | "seam" | "sent" | "settling" | "stale_draft" | "starting" | "state" | "stateless" | "still_halted" | "stopped" | "storage_failed" | "stored_older" | "superseded" | "through_market" | "unlinked" | "unsealed" | "unsupported" | "vault" | "vault_busy" | "vault_locked" | "venue_closed" | "write" | "wrong_agent" | "wrong_password" | "agent_quit" | "cursor_expired" | "lapsed" | "image" | "mention" | "too_large" | "not_text" | "host" | "check" | "compile" | "fault" | "intent_id_reused" | "no_replay" | "not_linked" | "not_macos" | "too_many_rows" | "approvals_full" | "rate_limited" | "head_too_large" | "checker" | "internal" | "io" | "no_window_build" | "panicked" | "registration" | "restore" | "rows" | "spawn" | "store" | "unknowable" | "unsaved" | "no_bundle" | "no_register" | "not_served" | "agent" | "artifact" | "channel" | "config" | "mode" | "no_chain" | "register" | "registry" | "remote" | "send_failed" | "signature" | "start" | "unreachable" | "vendor" | "voice" | "app_gone" | "network" | "no_answer" | "no_registry" | "not_ready" | "capture" | "start_timeout" | "timeout");
        /** One key of a product's row objects. */
        ColumnDecl: {
            /** One sentence on what the column holds. */
            doc?: (string | null);
            /** Computed under the product's `model`, not observed. */
            estimated?: boolean;
            /**
             * How the kernel folds the column over a time slice; a `cells` column or
             * a `values` scalar alone. `sum`: summed per price (a list) or over the
             * slice (a scalar); absent: the shape's fold.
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
        ColumnLevel: {
            /** The price column. */
            column: string;
            /** The level's name. */
            label: string;
            /** Its word, `<plugin>.<name>`. */
            product: string;
            tone: components["schemas"]["LevelTone"];
            /** Its query words but `symbols`, which are the chart's. */
            words: { [key: string]: string };
        };
        /** One column of a product's rows. */
        ColumnRead: {
            /** The served column's name. */
            column: string;
            /** Its word, `bars` or `<plugin>.<name>`. */
            product: string;
            /** Its query words, `symbols` among them, each as the query string carries it. */
            words: { [key: string]: string };
        };
        /**
         * A column's type, each its one JSON form in a row: a string, an integer, a
         * number, a decimal string, a boolean, a `YYYY-MM-DD` string, or an array of
         * its item's form.
         */
        ColumnType: ("string" | "int" | "float" | "decimal" | "bool" | "date" | "list<float>" | "list<decimal>" | "list<int>");
        /**
         * One column's test in a `where`: every test set must hold, and a null
         * cell holds none.
         */
        Compare: {
            /** A number above this. */
            above: (number | null);
            /** A number below this. */
            below: (number | null);
            /** Equal to this string, number or boolean. */
            eq: (components["schemas"]["Equals"] | null);
            /** Equal to the latest row's cell, that row picked as for `like_latest`. */
            eq_latest?: boolean;
            /**
             * Within `within` of the latest row's value's size, of its sign: the
             * latest of the rows the other tests pass,
             * the symbol's own unless the rows name none.
             */
            like_latest: (components["schemas"]["LikeLatest"] | null);
        };
        /**
         * One column's test in a `where`: every test set must hold, and a null
         * cell holds none.
         */
        CompareAsk: {
            /** A number above this. */
            above: (number | null);
            /** A number below this. */
            below: (number | null);
            /** Equal to this string, number or boolean. */
            eq: (components["schemas"]["Equals"] | null);
            /** Equal to the latest row's cell, that row picked as for `like_latest`. */
            eq_latest?: boolean;
            /**
             * Within `within` of the latest row's value's size, of its sign: the
             * latest of the rows the other tests pass,
             * the symbol's own unless the rows name none.
             */
            like_latest: (components["schemas"]["LikeLatestAsk"] | null);
        };
        /** One plot of an indicator of the Desk. */
        ComparedPlot: {
            /** As `add_indicator`'s: a built-in, a Desk custom's `name` or `name@N`, or a plugin's script. */
            definition: string;
            /** Each param by name; the rest take their defaults. */
            params: { [key: string]: unknown };
            /** The definition's only plot when unset. */
            plot: (string | null);
        };
        /** An indicator's plot, or values given. */
        ComparedSide: (components["schemas"]["ComparedValues"] | components["schemas"]["ComparedPlot"]);
        /** Values worked out elsewhere: a trader's readings, or an old tool's. */
        ComparedValues: {
            /** One a bar at most; 50,000 at most over both sides. */
            values: components["schemas"]["GivenValue"][];
        };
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
         * indicator's plot, computed each poll over its chart's bars.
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
         * One condition on the spot: against a price (a channel's second price is
         * `upper`), a move over the last `bars` closed bars, `value` in price
         * units, or percent of the close `bars` back for a `_pct` word; or against
         * the annotation `drawing` on the watch's symbol, its level computed each
         * poll; or, `Indicator`, one whose source (`of`) or a bound is a built-in
         * indicator's plot, computed each poll over its chart's bars.
         */
        ConditionAsk: ({
            /** Closed bars back the move is measured from, for a moving `when`; `None` otherwise. */
            bars?: (number | null);
            of: components["schemas"]["OperandAsk"];
            price?: (components["schemas"]["OperandAsk"] | null);
            upper?: (components["schemas"]["OperandAsk"] | null);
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
         * One order constraint field, or one kind of `activate` rule: the word a
         * venue's `OrderCoverage.constraints` declares and a refusal names.
         */
        ConstraintWord: (("all_or_none" | "activate" | "activate_volume" | "activate_change" | "activate_margin" | "activate_fill" | "activate_at" | "trigger" | "rules_cancel" | "rules_outside_rth" | "route" | "peg" | "peg_offset" | "peg_offset_half" | "peg_min_qty" | "peg_compete_size" | "show_only" | "non_display" | "add_liquidity" | "book_only" | "discretionary_price" | "discretionary_to_limit" | "min_qty" | "sweep_to_fill" | "not_held" | "active" | "inactive" | "randomize_size" | "randomize_price" | "price_mgmt" | "marketable_to_bbo" | "imbalance_only" | "post_to_ats" | "duration_secs" | "scale" | "algo" | "block" | "delta_hedge" | "do_not_reduce" | "tax_lot" | "activation_price" | "stop_link" | "limit_link" | "all_shares") | "adjust" | "oca" | "cross_expiry");
        /**
         * The fill, activation, routing and pricing conditions a venue holds on an
         * order. Each field set is one constraint word; an order carrying one the
         * account's venue does not declare (`read/trading/<acct>/capability`) is
         * refused. A time the order is good until is a `Gtd` time in force, not a
         * constraint.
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
         * order. Each field set is one constraint word; an order carrying one the
         * account's venue does not declare (`read/trading/<acct>/capability`) is
         * refused. A time the order is good until is a `Gtd` time in force, not a
         * constraint.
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
            /** `Bid`, `Mid`, `Ask` posting `bid`, `mid`, `ask` as `track`, `on` the one the price follows, never disabled; `[]` on a draft that is neither a limit nor a spread. */
            track: components["schemas"]["Chip"][];
        };
        /** JSON Patch 'copy' operation representation */
        CopyOperation: {
            /**
             * JSON-Pointer value [RFC6901](https://tools.ietf.org/html/rfc6901) that references a location
             * to copy value from.
             */
            from: string;
            /**
             * JSON-Pointer value [RFC6901](https://tools.ietf.org/html/rfc6901) that references a location
             * within the target document where the operation is performed.
             */
            path: string;
        };
        /**
         * What a provider charges to be asked: `free` nothing, `plan` a paid subscription and then nothing a read,
         * `metered` each read.
         */
        Cost: ("free" | "plan" | "metered");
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
            /** Vendors the build audits and Taji has no integration for. */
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
        /** A Rust indicator, checked and stored on a Desk. */
        CustomIndicator: {
            /** The answers this version must give, each run on its own bars before it is stored: 16 cases and 256 KiB at most. Unset carries the newest version's over, a list replaces them, `[]` drops them. */
            expected: (components["schemas"]["IndicatorAnswerAsk"][] | null);
            /** `[a-z][a-z0-9_]*`, 64 at most, and no registered indicator's, but one the Desk already holds. */
            name: string;
            /** What this version changes, kept with it: 1 KiB at most. */
            note: (string | null);
            /** A Rust indicator: one file, `use taji::*;`, compiled on this machine to wasm, 256 KiB at most. */
            source: string;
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
            /** The provider's API key. Blank is 400. */
            key: string;
            /**
             * The provider's wire word: a metered, keyed or series source, or a
             * plugin whose `[sign_in]` is a key.
             */
            provider: string;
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
         * One input a product, an indicator, a study or a playbook reads: a core
         * product or another plugin's `<id>.<name>`, at `history` or `live`, on
         * `class` (absent, the chart's), the optional columns of it that it reads,
         * and how far back and how fresh.
         */
        DataNeed: {
            /**
             * How far back it reads: an earliest day, `YYYY-MM-DD`, or a span back
             * from now, `<n>d`, `w`, `m` or `y` (`10y`); absent, what is held.
             */
            back?: (string | null);
            /** An instrument class word; absent, the chart's class. */
            class?: (string | null);
            /**
             * A core product's optional columns it reads, each one a provider may
             * declare it fills.
             */
            fields?: string[];
            /** How fresh its rows must be; absent, as served. */
            fresh?: (components["schemas"]["Fresh"] | null);
            /**
             * It computes without this input, reading it where served: it names
             * its product for `[grants] reads` and is left out of readiness.
             */
            optional?: boolean;
            /** A core product's word (`depth`) or `<id>.<name>`. */
            product: string;
            /** `history` or `live`. */
            span: string;
        };
        /**
         * One data product a provider may serve, in the words `data/coverage` renders.
         * Account reads (fills, balances, watchlists, alerts) are not data products.
         */
        DataProduct: (("bars" | "trades" | "quotes" | "depth" | "chains" | "corporate_actions" | "news" | "screener" | "fundamentals" | "earnings") | "filings" | "filing_sections" | "insider_trades" | "holdings" | "ownership_stakes" | "executive_comp" | "political_trades" | "estimates" | "ratings" | "transcripts" | "search" | "statistics" | "imbalance" | "status" | "instrument" | "details" | "series" | "economic" | "ipos" | "index_daily" | "constituents" | "option_flow" | components["schemas"]["ProductSlot"]);
        /** What `link/data/reopen` answers: the provider whose source is starting again. */
        DataReopened: {
            /** The provider's word. */
            reopened: string;
        };
        /** What `link/data/sign_out` answers: the option whose kept sign-in was forgotten. */
        DataSignedOut: {
            /** The option's key, now off. */
            option: string;
            /** The provider's word. */
            provider: string;
        };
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
            /** `closed`, `unrealized` and `fees` together; `null` with no fill, fee or open row, and while an open row has no mark. */
            pnl: (string | null);
            /** What the executions booked against the average cost each met, Taji's fills and the venue's own folded in time order by one rule, gross of money fees (a buy's fee in kind is in the cost). */
            realized: string;
            /** Midnight America/New_York. */
            since_utc: number;
            /** How many of today's executions closed a lot whose basis Taji cannot state (opened outside Taji before today, or added to since midnight), which book no `realized`, or closed a part held into the day with no prior close, which adds nothing to `closed`; plus how many open rows have no mark, or hold a part into the day with no prior close, which add no `unrealized`. */
            unpriced: number;
            /** What the open rows made today by the same rule: the part held into the day from its prior close, the rest from today's entry. `null` where no row has one. */
            unrealized: (string | null);
            /** How many of those the venue reports of an order placed outside Taji. */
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
        /** A Desk founded, or planned. */
        DeskFounded: {
            /** The new Desk's id; `null` for `dry`. */
            desk: (string | null);
            /**
             * The requirements sheet, one item per pane, binding, tool, alert,
             * added column, custom and saved playbook; empty for a plain one.
             */
            items: components["schemas"]["RecipeItem"][];
            /**
             * Its directory; `null` for `dry` and where the kernel holds no state
             * directory.
             */
            path: (string | null);
            /**
             * The recipe as built, or as `dry` would build it, canonical; `null`
             * for a plain `desks/new`.
             */
            recipe: (components["schemas"]["RecipeDesk"] | null);
            /** The sheet as the agent quotes it; `null` for a plain one. */
            text: (string | null);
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
        /** A desk read back as a recipe, with what it leaves out. */
        DeskRecipe: {
            /**
             * What the desk holds that the recipe does not carry, each in a
             * sentence: drawings and the alerts on them, a popup, a chart's view or
             * frozen window, a card's question, on-focus count and count since
             * Keep, an alert ended, an alert's start of the agent, another version
             * of a custom, a custom's expected answers.
             */
            left_out: string[];
            recipe: components["schemas"]["RecipeDesk"];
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
        /** The version of a Desk custom or saved playbook to seat. */
        DeskSeat: {
            /** The version, as its `versions` read lists it. */
            version: number;
        };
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
        /** One version of a Desk custom or saved playbook. */
        DeskVersion: {
            /** When it was stored. */
            at_utc: number;
            /** Kernel-written sentences naming each expected-answer case this version changed or dropped against the one before it; empty for the first version, when none did, and for a playbook's. */
            expected_changed: string[];
            /** The note its write carried; empty with none. */
            note: string;
            /**
             * Whether it compiled: `false` for a custom's version held uncompiled,
             * which no seat takes; a playbook's always `true`.
             */
            runs: boolean;
            /** Its number, the first 1, each write's one above the last. */
            version: number;
        };
        /** A Desk custom's or saved playbook's versions, and the one that runs. */
        DeskVersions: {
            /** Kernel-written sentences naming each expected-answer case the seated version changes or drops against `head`'s; empty where `head` runs, and for a playbook. */
            expected_changed: string[];
            /** The newest version; `null` holding none. */
            head: (number | null);
            /** The version that runs: the seated one where it is held, else `head`. */
            seated: (number | null);
            /** Oldest first. */
            versions: components["schemas"]["DeskVersion"][];
        };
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
            /** What the compiler found wrong. */
            message: string;
        };
        /** A bar the two sides do not agree on. */
        DifferingBar: {
            /** `a`'s value on it. */
            a: number;
            /** The bar's open, UTC seconds; a daily one's date, midnight UTC. */
            at: number;
            /** `b`'s value on it. */
            b: number;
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
        /** The periods' moves binned beside the base's, on the same n. */
        Distribution: {
            /** The base's bars above the last bin, scaled to n as `base` is. */
            above: number;
            /** The base's bars (each eligible bar; under `touches`, each session open) in each same bin, as a share of all of them times n, rounded. Empty over several symbols: a period there averages its names, and no one symbol's bars do. */
            base: number[];
            /** The base's bars below the first bin, scaled to n as `base` is. */
            below: number;
            /** Periods per bin from `from` up: bin i is [from + i·width, from + (i+1)·width). */
            counts: number[];
            /** The first bin's lower edge, a multiple of `width`. */
            from: number;
            /** The periods' moves at QUANTILES, in `unit`. */
            quantiles: number[];
            /** What `width`, `from` and `quantiles` are in. */
            unit: components["schemas"]["DistributionUnit"];
            /** The spec's `bins`; 1 in percent. */
            width: number;
        };
        /**
         * What a distribution bins: moves in price units at the spec's `bins`, or,
         * a `path` without `bins`, its returns at the row's horizon in percent.
         */
        DistributionUnit: ("price" | "percent");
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
        /** A provider whose feed is down, as a bars `status` names it. */
        DownProvider: {
            /** The provider's word. */
            provider: string;
            /** Why it is down, the provider's words. */
            reason: string;
            /** Whether `POST /verb/link/data/reopen` `{provider}` starts it again. */
            reopen: boolean;
            /** Who acts: `starting` (nobody yet), `sign_in` (the person signs in), `retrying` (the provider, on its own) or `stopped` (the person reopens). */
            state: ("starting" | "sign_in" | "retrying" | "stopped");
        };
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
            /** `true`: the user was shown no confirmation (One-click trading), refused 409 `one_click_off` while the setting is off; absent or `false` a confirmed send. */
            one_click: (boolean | null);
            /** The entry's shape, overruling the quadrant; `null` infers it. */
            order_type: (components["schemas"]["OrderType"] | null);
            /** The exit pairs, the quantity split evenly over them, the remainder on the first; beside `stop` or `takes` 400 `pairs or stop and takes`. */
            pairs?: (components["schemas"]["PairPoints"][] | null);
            /** The entry price, on the instrument's tick; `null` is 400 `price is a price`. An `edit` of it carries every pair by the entry's delta. */
            price: (string | number | null);
            /** Shares, contracts, or a spread's combos (default 1), contracts and combos whole; above zero. */
            qty: (string | number | null);
            /** The agent's, as `stage`'s; absent keeps it. An edit of a draft the user staged keeps none. */
            rationale: (string | null);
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
            /** The side of the live quote a limit's price (a spread's net) follows until the place: `"bid"`, `"mid"` or `"ask"` sets it, `null` clears it, absent keeps it (a stage: none). A body stating `price` or `net` as a value without `track` clears it; `order_type` other than `limit` clears it, and beside one (or on a stage not inferring a limit) `track` is 400 `bad_ask` `track is a limit's or a spread's`. */
            track: (components["schemas"]["Track"] | null);
            /** A `trailing_stop`'s trail. */
            trail?: (components["schemas"]["DraftTrail"] | null);
        };
        /** An order placed: the staged draft, as its sender was shown it, or one the body states. Exactly one of `rev` and `draft`. */
        DraftPlacing: {
            /** The order's own terms in place of `rev`, as `draft/stage` takes them: the ticket is neither read nor written. It says all of itself, a member `null` being left out: `spot`, `order_type` (a `stop_limit`'s `limit`; a spread's `net` and each leg's `effect`), one size of `qty`, `sizes`, `risk_budget` and `notional`, each exit as a price, and no term its order goes out without; a `tif` left out is the class's default, a `session` regular hours whatever the clock says. `intent_id` is required beside it. */
            draft?: (components["schemas"]["DraftStaging"] | null);
            /** The sender's Unix millisecond past which the act is not sent: reaching the kernel later, 409 `expired`, `expired at <hh:mm:ss>, arrived <n> s late; nothing was sent`. Judged as it arrives, so an act held for approval is sent when approved, however late. */
            expires_ms: (number | null);
            /** The opt-in to the legs Taji holds itself (`trading/exits`): the draft's `exits`, or pairs its row would not seat on the entry; absent `false`, 409 `held_exits` naming them, as `plans/arm`'s. */
            held: (boolean | null);
            /** A UUIDv7 the sender mints (RFC 9562 §5.7): the order goes out under it, unless its draft is a working order's reprice, and a repeat places nothing. Omitted beside `rev`, the kernel mints one; `draft` needs it. */
            intent_id: (string | null);
            /** The live-intent rule, per order: `true` acts on a live account, 409 `not_live` on a paper or sim one; absent or `null` is `false`, 409 `live_intent` on a live one. */
            live: (boolean | null);
            /** `true`: the user was shown no confirmation (One-click trading), refused 409 `one_click_off` while the setting is off; absent or `false` a confirmed send. */
            one_click: (boolean | null);
            /** The staged draft's `rev` as the sender was shown it (the ticket's, or a `stage`/`edit` answer's). */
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
            /** The agent's: a kept comparison's id (`instruments/compare`'s `cmp-<n>`), which the ticket's `actor.instruments` serves. */
            compare: (string | null);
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
            /** `true`: the user was shown no confirmation (One-click trading), refused 409 `one_click_off` while the setting is off; absent or `false` a confirmed send. */
            one_click: (boolean | null);
            /** The entry's shape, overruling the quadrant; `null` infers it. */
            order_type: (components["schemas"]["OrderType"] | null);
            /** The exit pairs, the quantity split evenly over them, the remainder on the first; beside `stop` or `takes` 400 `pairs or stop and takes`. */
            pairs?: (components["schemas"]["PairPoints"][] | null);
            /** The entry price, on the instrument's tick; `null` is 400 `price is a price`. An `edit` of it carries every pair by the entry's delta. */
            price: (string | number | null);
            /** Shares, contracts, or a spread's combos (default 1), contracts and combos whole; above zero. */
            qty: (string | number | null);
            /** The agent's reason for staging this, plain text up to 500 characters, which the ticket serves as its `actor`'s. */
            rationale: (string | null);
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
            /** The side of the live quote a limit's price (a spread's net) follows until the place: `"bid"`, `"mid"` or `"ask"` sets it, `null` clears it, absent keeps it (a stage: none). A body stating `price` or `net` as a value without `track` clears it; `order_type` other than `limit` clears it, and beside one (or on a stage not inferring a limit) `track` is 400 `bad_ask` `track is a limit's or a spread's`. */
            track: (components["schemas"]["Track"] | null);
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
         * One drawing on a chart: its shape, style, label and placement. It carries
         * no created or modified time.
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
                 * `anchor` is a `price_only` anchor.
                 */
                payload: {
                    /** The price level the line sits at, as a price-only anchor (`{"kind":"price_only","price":123.45}`). The price is as the symbol is quoted. The line spans the full visible time range. */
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
                 * endpoint to the viewport edge. `a` / `b` are `time_price` anchors.
                 */
                payload: {
                    /** The first endpoint, as a time/price anchor (`{"kind":"time_price","time":<utc_seconds>,"price":<price>}`). `time` is UTC seconds; `price` is as the symbol is quoted. */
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
                 * `time_price` anchors; the box is the min/max bounds of the two.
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
                 * `anchor` is a `time_only` anchor.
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
                 * are `time_price` anchors.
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
                /** Text note — one point; the content is the annotation's `label`. */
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
                 * Long or short position — `entry` is a `time_price` anchor, `end` a
                 * `time_only` one (the box's right edge).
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
                    /** The stop price, as the symbol is quoted: below the entry for a long, above it for a short. */
                    stop: number;
                    /** The target price, as the symbol is quoted: above the entry for a long, below it for a short. */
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
                 * multiplies it by `opacity` (see that field for the rule).
                 */
                color: number;
                /** Solid / dashed / dotted dash pattern. */
                line_style: ("solid" | "dashed" | "dotted");
                /**
                 * Whole-object alpha **master multiplier** in `[0.0, 1.0]` — the single
                 * precedence rule that disambiguates it from `color`'s `AA`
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
        /** The plugin a framed pane belongs to. */
        DrawnBy: {
            /** The id of the plugin whose pane drew it. */
            plugin: string;
            source: components["schemas"]["DrawnSource"];
        };
        /** One drawn column. */
        DrawnColumn: {
            /** The served column's name. */
            column: string;
            /** How its cells print; by the column's unit when unset. */
            format: (components["schemas"]["Format"] | null);
            /** Its head; the column's name when unset. */
            label: (string | null);
        };
        /** How the plugin came to Taji. */
        DrawnSource: ("written" | "installed");
        /** When a kept view runs again, as `layout/keep` asks. */
        Due: ("close" | "pre_open");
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
        /**
         * How often a rank study ranks: at the first session open of each, on the
         * US equity calendar.
         */
        Each: (("month" | "quarter" | "year") | "week");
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
            /** Each source of the calendar or of its values, in the order an unpinned `get/economic` tries them, the calendar's first. */
            serves: components["schemas"]["EconomicSource"][];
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
        /** One source of `get/economic`; pinned, it answers with what it holds alone. */
        EconomicSource: {
            /** Whether it lists the calendar. */
            calendar: boolean;
            /** Whether the provider is linked on this device. */
            linked: boolean;
            /** The provider's word, as a read's `provider` takes it. */
            provider: string;
            /** Whether it states the headline releases' values. */
            values: boolean;
        };
        /** The trade the hit implies (`up`, or closes above: long; `down`, or closes below: short): before costs, and after them in `net` where quotes were read. */
        Edge: {
            /** The same edge over the periods a quote was read for, each less its own cost; absent where none was. */
            net?: (components["schemas"]["Net"] | null);
            /** The periods' mean `points`, signed so the side's way is positive. */
            points: number;
            /** The periods' mean return, a fraction, signed as `points` is: a percent distribution's EV. */
            ret: number;
            side: components["schemas"]["EdgeSide"];
            /** `points` × the symbol's multiplier: dollars a contract (a share for a stock); `null` without one. */
            usd: (number | null);
            /** Periods whose `points` went the side's way (> 0 long, < 0 short), of `all.n`. */
            wins: number;
        };
        /** The way an edge trades. */
        EdgeSide: ("long" | "short");
        /**
         * What a route does, and so which of the agent's tools calls it: `order` a
         * trading verb a venue hears, `stage` one no venue hears, `asks` a verb that
         * asks the user (the `commit` tool's description says which), `write` any
         * other `POST`, `read` a `GET`.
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
        /** A value `eq` compares a cell with. */
        Equals: (string | number | boolean);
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
         * One thing that happened: an order's outcome, an approval parked, an approved act refused, a venue's relink due, an
         * agent's desk write or its plugin write that changed an expected answer, a phone signed in, a strategy held, or a
         * plugin's row. A member a kind does not carry is `null`.
         */
        Event: {
            /**
             * The account it concerns, off `link.accounts`; on a `plugin` row, the handle the plugin
             * named, `null` where `link.accounts` does not list it.
             */
            account: (components["schemas"]["EventAccount"] | null);
            /** The chat whose bridge sent the act, on an `acted` event with a known `x-taji-chat` tag. */
            agent: (components["schemas"]["ChatRef"] | null);
            /** The approval's id on a `parked` event, and on the `refused` one of an act approved and not sent. */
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
            /** The `rev` of the draft whose place sent the order; `null` for an order sent without a draft, and wherever `sent_by` is `null`. */
            draft_rev: (string | null);
            instrument: (components["schemas"]["Instrument"] | null);
            kind: components["schemas"]["EventKind"];
            /** The node the act answered, on an `acted` event; the plugin's node, on a `plugin` event. */
            node: (string | null);
            /**
             * Whether Taji's window toasts this `plugin` row, which no linked channel tells: only a
             * plugin declaring `notices` asks it, and at most one of its rows in 30 s is.
             */
            notice: boolean;
            /** The order's id. */
            order: (string | null);
            /** The id of the plugin that added a `plugin` row. */
            plugin: (string | null);
            /** The order's resting price, or its fill's average; a decimal string. */
            price: (string | null);
            /** A decimal string. */
            qty: (string | null);
            /**
             * The id of the request the act is part of, on an `acted` event with `agent`: the one its chat was
             * answering as the act arrived, else its last, as that question's `prompt` frame names it; `null`
             * for a chat asked nothing since Taji started.
             */
            request: (string | null);
            /** Who sent the order, in `who`'s words: the user's press sending the agent's draft is `you` under `who` `agent`; a bracket's leg and a reprice's successor say who sent the bracket or the order replaced; `null` for an order no one sent (adopted, a flatten) or one older than the newest 256 sent. */
            sent_by: (string | null);
            /** Counts up from the boot's Unix microsecond. */
            seq: number;
            /** The Remote Control session a `signed_in` event opened, as `GET /read/remote` lists it. */
            session: (string | null);
            side: (components["schemas"]["OrderSide"] | null);
            source: (components["schemas"]["Source"] | null);
            /** A stop limit's stop; a decimal string. */
            stop: (string | null);
            /** The strategy an `strategy_held` row holds, and what it left under its key. */
            strategy: (components["schemas"]["StrategyHold"] | null);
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
            /** A refusal's or rejection's reason, a halt's reason, a `plugin` row's detail, an `acted` row's `expected_changed`, one sentence to a line. */
            words: (string | null);
        };
        /** An account as an event names it. */
        EventAccount: {
            /** What the user reads the account as. */
            alias: string;
            /** The venue's own word. */
            brokerage: (string | null);
            /** The account's handle. */
            id: string;
            /** Whether it is a live account, not a paper one. */
            live: boolean;
            /** `null` on the sim book. */
            tail: (string | null);
        };
        /** An event's kind: an order's outcome, or what a link, an approval, the agent, a phone, a plugin or a hold of a strategy did. */
        EventKind: ("filled" | "exit_fired" | "partial" | "cancelled" | "rejected" | "refused" | "placed" | "modified" | "trading_halted" | "parked" | "relink" | "acted" | "signed_in" | "plugin" | "strategy_held");
        /** The run's last 500 trading, link and agent events and each plugin's last 100 rows, oldest first. */
        EventLog: {
            /** The events with `seq` past `after` when `after` is given. */
            rows: components["schemas"]["Event"][];
            /** This run's newest `seq`, counting from the boot's Unix microsecond. */
            seq: number;
        };
        /** Where a study's events come from. */
        Events: ({
            /** The symbols it is replayed on; the trigger's own when unset. */
            symbols: (string[] | null);
            /**
             * The bars' interval word (`D`, `1h`); the trigger's `interval`,
             * else `D`, when unset.
             */
            timeframe: (string | null);
            trigger: components["schemas"]["WatchTrigger"];
        } | {
            list: components["schemas"]["ListedEvent"][];
            /** The bars' interval word; `D` when unset. */
            timeframe: (string | null);
        } | {
            /**
             * The product whose rows are the events: `earnings`, `economic`,
             * `statistics`, or a plugin's.
             */
            product: string;
            /** The symbols measured; an `economic` row is an event on each. */
            symbols: string[];
            /** The bars' interval word; `D` when unset. */
            timeframe: (string | null);
            /** Each column's test; a row passes when every one holds. */
            where: { [key: string]: components["schemas"]["Compare"] };
        } | components["schemas"]["Ranked"]);
        /** Where a study's events come from. */
        EventsAsk: ({
            /** The symbols it is replayed on; the trigger's own when unset. */
            symbols: (string[] | null);
            /**
             * The bars' interval word (`D`, `1h`); the trigger's `interval`,
             * else `D`, when unset.
             */
            timeframe: (string | null);
            trigger: components["schemas"]["WatchTriggerAsk"];
        } | {
            list: components["schemas"]["ListedEventAsk"][];
            /** The bars' interval word; `D` when unset. */
            timeframe: (string | null);
        } | {
            /**
             * The product whose rows are the events: `earnings`, `economic`,
             * `statistics`, or a plugin's.
             */
            product: string;
            /** The symbols measured; an `economic` row is an event on each. */
            symbols: string[];
            /** The bars' interval word; `D` when unset. */
            timeframe: (string | null);
            /** Each column's test; a row passes when every one holds. */
            where: { [key: string]: components["schemas"]["CompareAsk"] };
        } | components["schemas"]["RankedAsk"]);
        /**
         * How an order executes, one vocabulary for every class; a word the
         * order's class does not take is refused.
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
         * How an order executes, one vocabulary for every class; a word the
         * order's class does not take is refused.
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
         * Exercise a contract or let it lapse. A venue may carry both or only
         * `exercise`; the one it lacks is refused.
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
            /** `true`: the user was shown no confirmation (One-click trading), refused 409 `one_click_off` while the setting is off; absent or `false` a confirmed send. */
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
            /** The order's id, the `intent_id` it will be placed with. */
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
        /** One bar of an indicator's expected answer: `[time, open, high, low, close, volume]`, its time the open in UTC seconds. */
        ExpectedBar: [number, string, string, string, string, string];
        /** One bar of an indicator's expected answer: `[time, open, high, low, close, volume]`, its time the open in UTC seconds. */
        ExpectedBarAsk: [number, (string | number), (string | number), (string | number), (string | number), (string | number)];
        /** One bar's expected value in an indicator's expected answer. */
        ExpectedValue: {
            /** The bar's open, UTC seconds; for a daily or longer bar, any time on its UTC date. */
            at: number;
            /** Expected value: text (`"1.50"`), whose last digit is kept, or a whole number; `null` for na. */
            value: (string | null);
        };
        /** One bar's expected value in an indicator's expected answer. */
        ExpectedValueAsk: {
            /** The bar's open, UTC seconds; for a daily or longer bar, any time on its UTC date. */
            at: number;
            /** Expected value: text (`"1.50"`), whose last digit is kept, or a whole number; `null` for na. */
            value?: (string | number | null);
        };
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
        /** A feature the days most like today are found on. */
        Feature: {
            /** Its name on the card; the kernel's words when unset. */
            as?: (string | null);
            /** What is read. */
            of: components["schemas"]["FeatureOf"];
        };
        /** A feature the days most like today are found on. */
        FeatureAsk: {
            /** Its name on the card; the kernel's words when unset. */
            as?: (string | null);
            /** What is read. */
            of: components["schemas"]["FeatureOfAsk"];
        };
        /**
         * A number at each bar of the study's symbol, as it stood at that bar's
         * close, or at each event off its own row. A feature naming no symbol reads
         * the study's own.
         */
        FeatureOf: ("time" | "gap" | {
            trend: number;
        } | {
            close: {
                /** The item, `kind:key`. */
                symbol: string;
                /**
                 * The bars' interval word (`D`: the last session's close); the
                 * study's when unset.
                 */
                timeframe?: (string | null);
            };
        } | {
            trigger: components["schemas"]["WatchTrigger"];
        } | {
            /** The symbol whose rows are read; the study's when unset. */
            on?: (string | null);
            product: components["schemas"]["ProductColumn"];
        } | {
            distance: components["schemas"]["ProductColumn"];
            /** The symbol whose rows are read; the study's when unset. */
            on?: (string | null);
        } | {
            /** The row's column. */
            column: string;
        });
        /**
         * A number at each bar of the study's symbol, as it stood at that bar's
         * close, or at each event off its own row. A feature naming no symbol reads
         * the study's own.
         */
        FeatureOfAsk: ("time" | "gap" | {
            trend: number;
        } | {
            close: {
                /** The item, `kind:key`. */
                symbol: string;
                /**
                 * The bars' interval word (`D`: the last session's close); the
                 * study's when unset.
                 */
                timeframe?: (string | null);
            };
        } | {
            trigger: components["schemas"]["WatchTriggerAsk"];
        } | {
            /** The symbol whose rows are read; the study's when unset. */
            on?: (string | null);
            product: components["schemas"]["ProductColumnAsk"];
        } | {
            distance: components["schemas"]["ProductColumnAsk"];
            /** The symbol whose rows are read; the study's when unset. */
            on?: (string | null);
        } | {
            /** The row's column. */
            column: string;
        });
        /** One upstream's share of the feed's liveness. */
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
        /** Whether the feed is up: `live`, `dialing`, `lapsed`, or `none` with no upstream. */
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
         * are `time_price` anchors.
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
        /** The figures the kernel computes over a folded `cells` slice. */
        FigureSet: "footprint";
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
        /** One file of a write. */
        File: {
            /** Relative to the plugin's directory, `/` between parts. */
            path: string;
            /** The file's whole text. */
            text: string;
        };
        /** One file of a write. */
        FileAsk: {
            /** Relative to the plugin's directory, `/` between parts. */
            path: string;
            /** The file's whole text. */
            text: string;
        };
        /**
         * One execution as an account's `fills` serves it: one of an order Taji
         * placed, or one the venue reports of an order placed outside Taji.
         */
        Fill: {
            /** UTC seconds. */
            at: number;
            /** The average cost the closed quantity met, on a fill that closed; `null` on an unpriced lot. */
            basis_at_close: (string | null);
            /** The quantity it closed (a flip's opening residual not in it), `null` on a fill that closed none. */
            closed: (string | null);
            /** The venue's execution id; an execution is listed once per id. */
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
         * How the simulator's fill rule reads an order on a bar it was shown: `verdict`
         * `fills` (at `price`), `rests` or `expires`, by `model`, off the bar opening
         * at `bar_utc`.
         */
        FillPreview: {
            /** The open of the bar the order was read on, Unix seconds. */
            bar_utc: number;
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
        /** What the simulator's fill rule read of an order on one bar. */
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
         * When an alert tripped, at what price (`null` for an instant), and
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
        /** What a Windows machine below the sandbox's floor needs. */
        FloorGap: {
            /** What it needs, as a refused plugin's `no sandbox: needs …` says it. */
            needs: string;
            /** The update that carries it, `KB5120998`. */
            update: string;
            /** That update's article. */
            url: string;
        };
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
             * The chat `flow/hand` started for the flow while it is open on the running agent and the flow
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
        /**
         * One figure over a product's last `last` rows knowable by the table's
         * instant: those of `line` alone where it is set, then those `where` passes.
         */
        FoldColumn: {
            /** Its column's name; its own word when unset. */
            as: (string | null);
            /** The numeric column folded; `count` reads none. */
            column: (string | null);
            /** How the rows that pass are folded into one figure. */
            fold: components["schemas"]["TableFold"];
            /** How many of the latest rows are folded. */
            last: number;
            /**
             * `fundamentals`, which needs it: its rows of this line alone, before
             * `last` is taken.
             */
            line: (string | null);
            /**
             * `fundamentals`: its rows of this period alone (`annual`, `quarterly`,
             * `ttm`), before `last` is taken; a line is filed for several.
             */
            period: (string | null);
            /** The product whose rows are folded: `earnings`, `fundamentals`. */
            product: string;
            /** Each column's test on the last rows; a null cell holds none. */
            where?: { [key: string]: components["schemas"]["Compare"] };
        };
        /** How a cell prints. */
        Format: (("price" | "ratio" | "int" | "date" | "text") | "percent" | "fraction" | "time" | "dollars");
        /** `GET /read/link/forms`'s body. */
        Forms: {
            forms: components["schemas"]["LinkForm"][];
        };
        /**
         * A new Desk, named, its instructions `DESK.md` from the start: the
         * Trading layout on the active chart, else built from a `recipe` or a
         * playbook's `## Desk`.
         */
        Founding: {
            /** Plan the `recipe` or `playbook` and build nothing. */
            dry: boolean;
            /** `DESK.md`'s text, at most 64 KiB; none writes no file. */
            instructions: (string | null);
            /** The Desk's name; blank is 400. */
            name: string;
            /** A playbook whose `## Desk` to build. */
            playbook?: (components["schemas"]["FoundingPlaybook"] | null);
            /** The desk to build. */
            recipe: (components["schemas"]["RecipeDeskAsk"] | null);
        };
        /** `desks/new`'s playbook. */
        FoundingPlaybook: {
            /** The Desk whose saved playbooks are looked in first. */
            desk: (string | null);
            /** The playbook's id: the Desk `desk`'s saved one, else a shipped one. */
            id: string;
            /** Each param by name; the rest take their defaults. */
            params: { [key: string]: unknown };
        };
        /** How fresh a data need's rows must be. */
        Fresh: ("realtime" | "delayed" | "close");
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
            /**
             * Per source, each class whose least lag over its products is 60 s or
             * more, in `rows`' class order; a source within the minute on every class is absent.
             */
            delays: { [key: string]: components["schemas"]["ClassDelay"][] };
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
        /** A symbol the study could not measure. */
        Gap: {
            /** What was not served. */
            need: components["schemas"]["DataNeed"];
            /** The item, `kind:key`; `null` for a playbook's read that names none. */
            symbol: (string | null);
            /** Each provider the read tried, and why it answered no bars. */
            tried: components["schemas"]["Tried"][];
            /**
             * Why it was not measured: the read's refusal, too few bars, a trigger
             * that does not replay, or `cancelled before it was read`; or what a
             * benchmark without a bar left uncounted.
             */
            why: string;
            /**
             * The providers that would serve it, unlinked or linked with their data
             * off; empty where a linked one does or none would.
             */
            would: string[];
        };
        /** A client's one-shot read of `GET /get/<product>?<query>`, `get/calc` included, answered once under its `id`. */
        Get: {
            /** The client's own id for the read. */
            id: string;
            /** The plugin whose pane asks, said by the window that frames it, as `x-taji-pane` is (403 `scope` on any other's token, and for no seated plugin with a `[ui]`): a get of a product its panes were not granted, itself or under a sum (`calc`), is 403 `scope`, and so is one with `refresh`. Absent, the socket's own token alone bounds it. */
            pane: (string | null);
            /** Any `GET /get/<product>` product. */
            product: string;
            /** That product's query string, `cursor=<id>` included. */
            query: (string | null);
            /** `get`. */
            type: "get";
        };
        /** One bar's given value. */
        GivenValue: {
            /** The bar's open, UTC seconds; for a daily or longer bar, any time on its date, UTC. */
            at: number;
            /** The finest last digit on its side sets `tol` where that is unset: `31.4` beside `31.42` is held to 0.005. A JSON number drops trailing zeros, so where every value ends in one, send strings (`"31.40"`). */
            value: (string | number);
        };
        /** How an order executes as a chart line's label prints it. */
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
        /**
         * `grid`, a fold's slices of uneven length: `session` one slice a chart session under the
         * read's `session`, `range` one slice over a read's `[from, to)`, 7 days at most, never a
         * stream's.
         */
        GridWord: ("session" | "range");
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
            /** The agent's id. */
            agent: string;
            /** The flow whose hand-off holds the chat, else `null`. */
            flow: (string | null);
            /** The running turn's newest tool call in words, `null` with no turn running. */
            last: (components["schemas"]["LastCall"] | null);
            /** The agent's name. */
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
             * What boot found on disk and could not resume (an entry of `exits.json`, a plan, a staged
             * draft, an account), one line each, kept for the run: nothing this run does resumes what one
             * names.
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
            /** The figures Taji's model supplied (spot the underlying's live last trade, or its parity price as on `get/chains` rows); `[]` when none is Taji's. */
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
            /** The order's id, the `intent_id` it will be placed with. */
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
        /** What a hit is, judged on a period's mean outcome. */
        Hit: ("up" | "down" | "exceeds" | "excursion" | {
            touches: {
                /**
                 * `below`/`above`: a hit is a close from entry through the horizon
                 * past the level that side; unset, price traded through it.
                 */
                closes?: (components["schemas"]["Closes"] | null);
                level: components["schemas"]["TouchLevel"];
            };
        });
        /** What a hit is, judged on a period's mean outcome. */
        HitAsk: ("up" | "down" | "exceeds" | "excursion" | {
            touches: {
                /**
                 * `below`/`above`: a hit is a close from entry through the horizon
                 * past the level that side; unset, price traded through it.
                 */
                closes?: (components["schemas"]["Closes"] | null);
                level: components["schemas"]["TouchLevel"];
            };
        });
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
        /** How long an event is followed. */
        Horizon: ({
            bars: number;
        } | "session");
        /** A spec's horizons: bars after entry, or each entry's session. */
        Horizons: (number[] | components["schemas"]["SessionWord"]);
        /**
         * Horizontal price line — spans the full visible time range at a fixed price.
         * `anchor` is a `price_only` anchor.
         */
        HorizontalV1: {
            /** The price level the line sits at, as a price-only anchor (`{"kind":"price_only","price":123.45}`). The price is as the symbol is quoted. The line spans the full visible time range. */
            anchor: components["schemas"]["Anchor"];
        };
        Hours: ("24/7" | "weekdays" | "working");
        /** A trade idea on a study's symbol and the instruments that could carry it. */
        IdeaAsk: {
            /** 1 to 8, answered in this order. */
            candidates: components["schemas"]["IdeaCandidate"][];
            /** The entry on the study's symbol, as draft/stage's `price`. */
            entry: (string | number);
            side: components["schemas"]["SideWord"];
            /** One split side's own sessions; absent = every full path of the study's path row. */
            split?: (components["schemas"]["IdeaSplit"] | null);
            /** The stop on the study's symbol: under `entry` on a buy, above on a sell. */
            stop: (string | number);
            /** A kept study run's id on this Desk. */
            study: string;
            /** The take on the study's symbol: above `entry` on a buy, under on a sell. */
            take: (string | number);
        };
        /** Sessions ending at neither exit, and their mean payoff. */
        IdeaBetween: {
            /** Their mean payoff in dollars, before costs; `null` with none. */
            avg: (string | null);
            /** Sessions. */
            n: number;
        };
        IdeaCandidate: ({
            kind: "item";
            /** The item's price now, which the idea's percent moves map from. */
            price: (string | number);
            /** Contracts or shares. */
            qty: (string | number);
            /** A future or an equity, `kind:text` (`future:NQZ26`, `equity:QQQ`). */
            symbol: string;
        } | {
            kind: "spread";
            legs: components["schemas"]["LegAsk"][];
            /** The underlying's price now, which the path's end moves by its percent. */
            price: (string | number);
            /** Combos. */
            qty: (string | number);
            /** The legs' underlying, `kind:text`. */
            symbol: string;
        } | {
            kind: "event";
            /** The row's label, verbatim. */
            label: string;
        });
        /** The comparison: one row per candidate, in the ask's order. */
        IdeaCompare: {
            /** How every row is priced, in words. */
            basis: string;
            /** `cmp-<n>`, counted across relaunches; what draft/stage's `compare` names. */
            id: string;
            /** `<Sell|Buy> <symbol key> <entry> · stop <stop> · take <take>`. */
            idea: string;
            /** One per candidate, in the ask's order. */
            rows: components["schemas"]["IdeaRow"][];
            /** The sessions every row is priced over. */
            sessions: number;
            /** The study whose sessions it is priced over. */
            study: string;
        };
        IdeaPays: ("bracket" | "spread" | "binary");
        IdeaRow: {
            /** The routed row's handle. */
            account: (string | null);
            /** Dollars lost at the stop, or a spread's worst settle. */
            at_risk: (string | null);
            /** The candidate's route's chosen row `cost.all_in`. */
            costs: (string | null);
            /** (mean payoff − costs) ÷ at_risk. */
            ev_per_usd: (string | null);
            /** The candidate in words: `NQZ26 · 1 future`, `QQQ · short 100 shares`, `SPY 0DTE put spread ×2`, an event's own. */
            label: string;
            /** How it pays: a bracket's exits, a spread's settle, or an event's binary. */
            pays: components["schemas"]["IdeaPays"];
            /** Dollars won at the take, or a spread's best settle. */
            reward: (string | null);
            /** The candidate's item; `null` on an event row. */
            symbol: (string | null);
            terms: (components["schemas"]["IdeaTerms"] | null);
            /** Why a figure is null: the route's refusal, `fee not measured on <acct>`, `no net quote: <why>`, `no point value for <symbol>`, the event line. */
            why: (string | null);
        };
        /** One of the study card's `splits` and which side of it. */
        IdeaSplit: {
            /** The side whose sessions it reads: the feature above the split's figure, or not. */
            above: boolean;
            /** The split's place in the card's `splits`. */
            index: number;
        };
        /** Sessions ending at one exit, and the dollars each paid there. */
        IdeaTally: {
            /** Sessions. */
            n: number;
            /** Dollars each paid, before costs. */
            usd: string;
        };
        /** How the sessions ended for one row. */
        IdeaTerms: {
            between: components["schemas"]["IdeaBetween"];
            /** Mean payoff − costs; present only where `costs` is. */
            net: (string | null);
            stopped: components["schemas"]["IdeaTally"];
            took: components["schemas"]["IdeaTally"];
        };
        /** An indicator or layer as `add_indicator` binds it. */
        Indicator: {
            /** The group the Indicators list files it under: `Plugins` for a layer, `My scripts` for a Desk's own. */
            category: string;
            /** Its parameters at their defaults, an object of the parameters' own values. */
            defaults: unknown;
            /** The kernel's name, which a plugin keys on. */
            name: string;
            /** Whether it draws over the price or in its own pane. */
            pane: components["schemas"]["IndicatorPane"];
            /** The outputs in column order. */
            plots: components["schemas"]["IndicatorPlot"][];
            /** The legend's name. */
            short: string;
        };
        /** One expected-answer case for a written indicator, an item of `expected` in its `<N>.expected.json`. */
        IndicatorAnswer: {
            /** Synthetic bars to run the indicator on. */
            bars: components["schemas"]["ExpectedBar"][];
            /** Provenance of the expected answer. */
            by: components["schemas"]["By"];
            /** Case name, `[a-z0-9-]{1,64}`. */
            name: string;
            /** Parameters passed to the indicator. */
            params: { [key: string]: unknown };
            /** Plot name; unset selects the indicator's only plot. */
            plot: (string | null);
            /** One line of 1 to 200 characters explaining where the answer came from. */
            said: string;
            /** The item, `kind:key`. */
            symbol: string;
            /** Bar interval word (`15m`, `D`). */
            timeframe: string;
            /** Explicit numeric tolerance; unset uses half a unit of the finest fractional digit. */
            tol: (string | null);
            /** Expected plot values at named bar opens. */
            values: components["schemas"]["ExpectedValue"][];
        };
        /** One expected-answer case for a written indicator, an item of `expected` in its `<N>.expected.json`. */
        IndicatorAnswerAsk: {
            /** Synthetic bars to run the indicator on. */
            bars: components["schemas"]["ExpectedBarAsk"][];
            /** Provenance of the expected answer. */
            by: components["schemas"]["By"];
            /** Case name, `[a-z0-9-]{1,64}`. */
            name: string;
            /** Parameters passed to the indicator. */
            params: { [key: string]: unknown };
            /** Plot name; unset selects the indicator's only plot. */
            plot: (string | null);
            /** One line of 1 to 200 characters explaining where the answer came from. */
            said: string;
            /** The item, `kind:key`. */
            symbol: string;
            /** Bar interval word (`15m`, `D`). */
            timeframe: string;
            /** Explicit numeric tolerance; unset uses half a unit of the finest fractional digit. */
            tol: (string | number | null);
            /** Expected plot values at named bar opens. */
            values: components["schemas"]["ExpectedValueAsk"][];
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
        IndicatorCard: {
            /** `GET /read/desk/<id>/catalog/indicator/<indicator>`: a Desk custom's `name@N`. */
            indicator: string;
            /** The head's words; the indicator when unset. */
            title: (string | null);
        };
        /** A Rust indicator compiled and checked on the fixture without storing. */
        IndicatorCheck: {
            /** The answers it is held to, as `write`'s. */
            expected: (components["schemas"]["IndicatorAnswerAsk"][] | null);
            /** The Desk's indicator whose newest version's `expected` it is held to where `expected` is unset. */
            name: (string | null);
            /** A Rust indicator: one file, `use taji::*;`, compiled on this machine to wasm, 256 KiB at most. */
            source: string;
        };
        /** What `indicators/check` found; nothing is stored. */
        IndicatorChecked: {
            /** Why the source does not compile; empty when it does. */
            errors: components["schemas"]["Diagnostic"][];
            /** The check's report; `null` when `errors` is not empty. */
            report: (components["schemas"]["CheckReport"] | null);
        };
        /** Two sets of values to compare over one symbol's closed bars. */
        IndicatorCompare: {
            a: components["schemas"]["ComparedSide"];
            b: components["schemas"]["ComparedSide"];
            /** The span's start, UTC seconds. An indicator computes from the first bar read, so its warm-up is inside the span. */
            from: number;
            /** The item, `kind:key`. */
            symbol: string;
            /** The bars' interval word (`D`, `1h`). */
            timeframe: string;
            /** The span's end, UTC seconds; a bar still forming now is not read. */
            to: number;
            /** The most two agreeing values differ by. Unset: 1e-9 of the larger, or where more, half a unit of the finest last digit among a given side's values, the coarser side's where both are given. */
            tol: (number | null);
        };
        /** On which bars the two sides agree. */
        IndicatorCompared: {
            /** The bars both sides have a value on: `same` and `differing`. */
            compared: number;
            /** The newest 50 of `differing`, newest first. */
            differ: components["schemas"]["DifferingBar"][];
            /** Those on which they do not agree. */
            differing: number;
            /** The first bar read, UTC seconds: later than the ask's `from` where no earlier bar is held. */
            from: number;
            /** The bars only `a` has a value on, and its given values on no bar read. */
            only_a: number;
            /** The bars only `b` has a value on, and its given values on no bar read. */
            only_b: number;
            /** Those on which they agree within `tol`. */
            same: number;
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
        IndicatorLevel: {
            /** A binding's definition name on the chart, as `vwap`. */
            indicator: string;
            /** The level's name. */
            label: string;
            /** The binding's output. */
            output: string;
            tone: components["schemas"]["LevelTone"];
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
         * One indicator on a chart: its id, which stays the same across restarts,
         * its definition and parameters, and whether it is visible and locked.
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
        /** A version of a Desk's indicator, stored or already held. */
        IndicatorWritten: {
            /** `<name>@<N>`. */
            definition: string;
            /** Kernel-written sentences naming each expected-answer case this write changed or dropped against the version before it; empty when none did, on a first version, or on an identical write. */
            expected_changed: string[];
            /** The check the source passed. */
            report: components["schemas"]["CheckReport"];
        };
        /** A recipe of the trader's own, and its params. */
        InlineRecipe: {
            /** Each param by name; the rest take their defaults. */
            params: { [key: string]: unknown };
            recipe: components["schemas"]["Recipe"];
        };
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
         * order.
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
         * order.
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
         * What a symbol is, for both halves of the coverage map: which provider can
         * serve its bars, and which venue will trade it. Wider than the classes an
         * order routes as: an index trades nothing itself and still has data.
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
            /** The id the order goes out under, whatever comes of it: one refused after the 202 reads at `orders/<intent_id>`. A modify the venue replaces keeps the replaced order's, and a reverse's is its closing order's, or its opening one's where another order had closed the position first. */
            intent_id: string;
            /** The path of the node the verb acted on. */
            node: string;
            /** The `/ws/live` number of the last frame the verb sent, absent where it sent none: a frame at or past it covers the change. */
            seq?: number;
        };
        /**
         * A verb that may wait for approval: its own answer when sent, else the
         * parked act awaiting the user.
         */
        IntentSentOrAwaiting: (components["schemas"]["IntentSent"] | components["schemas"]["Awaiting"]);
        Invariant: {
            /** Why it failed. */
            detail: (string | null);
            /** How to fix it. */
            fix: string;
            /** Which invariant: `determinism`, `prefix`, `ticks_then_close`, `declared` (every input read and every plot written) or `expected` (one of the write's own expected answers). */
            name: string;
            /** Whether the run held it. */
            ok: boolean;
        };
        /** What an item is. */
        ItemKind: ("pane" | "indicator" | "layer" | "tool" | "alert" | "column" | "custom" | "playbook");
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
        /** What `layout/keep` answers: the layout, and each lease layer it dropped. */
        Kept: {
            /** `desk/<id>/layout`. */
            node: string;
            /** The definitions of the lease's layers not bound: every one where the lease's chart is not a chart of the active layout, else each `add_indicator` refused. */
            released: string[];
        };
        /** A side as a chart line's label prints it. */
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
            /** When it ended, Unix seconds. */
            at_utc: (number | null);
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
        /** `"last"`: the close of the last bar closed by the table's instant. */
        LastWord: "last";
        /** One mark of a `taji.marks` layer: one instance a row, each position a column of the layer's product. */
        LayerMark: {
            /** A segment drawn dashed. */
            dash?: boolean;
            /** What it draws. */
            mark: components["schemas"]["MarkKind"];
            /** A circle's radius in px, 2 to 12; 4 when absent. */
            r?: (number | null);
            /** A column whose sign colours it: above 0 up, below 0 down, else muted. */
            side?: (string | null);
            /** The column a label prints. */
            text?: (string | null);
            /** The theme colour it draws in; with neither `tone` nor `side`, accent. */
            tone?: (components["schemas"]["MarkTone"] | null);
            /** A segment's width in px, 1 to 3; 1 when absent. */
            width?: (number | null);
            /** A time column of epoch seconds it starts at; absent, the row's instant. */
            x?: (string | null);
            /** A time column of epoch seconds it ends at; absent or null, the view's right edge. */
            x2?: (string | null);
            /** The price column it draws at. */
            y: string;
            /** A second price column: a box's other edge, a segment's end. */
            y2?: (string | null);
        };
        /** A product read. */
        LayerRead: {
            /** Its word, `<plugin>.<name>`. */
            product: string;
            /** Its words as a query string. */
            query: string;
        };
        /** Where a layer draws. */
        LayerSlot: ("behind" | "above" | "dock" | "main" | "foot");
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
        /** Layers a provisional pane draws on one chart while it is the shown answer; `layout/keep` binds each there as `add_indicator` would, or drops it where that chart is not in the active layout. */
        Lease: {
            /** The chart pane's id. */
            chart: number;
            layers: components["schemas"]["LeaseLayer"][];
            /**
             * The item its layers read, `kind:key`, prefixed to each read as
             * `symbols=`; omitted, the chart's own.
             */
            symbol?: (string | null);
        };
        /**
         * One leased layer: a `GET /read/plugins` row's `layers[]` definition and
         * its params, as `add_indicator` takes them.
         */
        LeaseLayer: {
            /** The layer's id, `<plugin>.<word>`. */
            definition: string;
            /** Its product words and `style`, each held to the layer's. */
            params: unknown;
        };
        /** One leased layer and what its window reads. */
        LeasedLayer: {
            /** A `GET /read/plugins` row's `layers[]` id. */
            definition: string;
            /** Its product words and `style`, as `add_indicator` takes them. */
            params: unknown;
            /** The product read it draws, its query lacking `symbols=`, which the window prefixes with the chart's symbol (a lease naming another symbol draws nothing there); `null` for a layer no enabled plugin declares, and where the tree embeds the layout (`GET /`). */
            read: (components["schemas"]["LayerRead"] | null);
        };
        /** One leg of a spread order. */
        Leg: {
            effect?: (components["schemas"]["PositionIntentEffect"] | null);
            /** The leg's item, `kind:text` (`option:SPY261016P00500000`). */
            instrument: string;
            /** >= 1. */
            ratio: number;
            side: components["schemas"]["Side"];
        };
        /** One leg of a spread order. */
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
            /** Each figure the vendor's unless named in `computed` (Taji's model as on `get/chains` rows, spot the underlying's live last trade or its parity price), `null` where neither gives it. */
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
         * A composite member: its part and its tranche (`null` on a one-tranche
         * composite).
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
        /** A level's swatch colour. */
        LevelTone: ("up" | "down" | "accent" | "blue" | "muted");
        /** A `taji.levels` pane's props: a chart's named levels and their distance from its last close. */
        LevelsProps: {
            /** A chart pane of the same layout, whose symbol and last close the levels are read against. */
            chart: number;
            /** One to twelve levels. */
            levels: components["schemas"]["PaneLevel"][];
            /** The head's words; `Levels` when unset. */
            title: (string | null);
        };
        LikeLatest: {
            /** A fraction of the latest value's size: 0.2 is within 20%. */
            within: number;
        };
        LikeLatestAsk: {
            /** A fraction of the latest value's size: 0.2 is within 20%. */
            within: number;
        };
        /** What a describe read answers: the node in one line. */
        Line: {
            /** The node described in one line. */
            line: string;
        };
        /**
         * The latest `fundamentals` row of one line knowable by the table's
         * instant, of any period; a P/E or P/B with none, the one `details` states.
         */
        LineColumn: {
            /** Its column's name; its own word when unset. */
            as: (string | null);
            /** The line's word: `return_on_equity`, `pe`. */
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
            /** A key of `refusals` to the seconds a link that failed so stays held. */
            holds: { [key: string]: number };
            /**
             * The hosts its sign-in's key is sent to, its `[sign_in] hosts`; none
             * for a form whose plugin declares no sign-in.
             */
            hosts: string[];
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
            /** When it began, Unix seconds. */
            since_utc: (number | null);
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
            /**
             * An `https://` URL or one of `app:messages`,
             * `settings:full-disk-access`, `settings:automation`.
             */
            open: (string | null);
            /** What the step tells the user, at most 400 characters. */
            say: string;
            /** The step's heading, at most 60 characters. */
            title: string;
            /** Seconds the step waits on someone else, at most 2592000 (30 days); never on a form's first step. */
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
            /** The capital its strategies in force set aside (`strategies` whose `state` is `armed`), summed, dollars as a decimal string. */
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
            /** The classes the row's own venue declares it trades, `equity`, `option`, `future`, `crypto`, `future_option`; empty on a row the root did not bring up. */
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
            /** Its strategies as `GET /read/strategies` lists them: each row armed on it, then each proposal awaiting an arm on it. */
            strategies: components["schemas"]["Strategy"][];
            /** The last four of the venue's own account number, which is all of it this device keeps. */
            tail: string;
        };
        /** A setting below a provider, as `link.data` lists it. */
        LinkedOption: {
            /** What it adds. */
            caption: string;
            /** Its key: `data.<provider>.<key>` switches it (`ui/settings/set`). */
            key: string;
            /** Its name to the person. */
            label: string;
            /** Whether `data.<provider>.<key>` is `true`. */
            on: boolean;
            /** Whether its source keeps a sign-in for it, on or off, which `link/data/sign_out` forgets. */
            signed_in: boolean;
            /** How it fares while on: down as `data/liveness` names a provider, or its health sentence; `null` where it says nothing. */
            state: (components["schemas"]["LinkedOptionState"] | null);
        };
        /** How an option that is on fares. */
        LinkedOptionState: (components["schemas"]["DownProvider"] | string);
        /** A data source this device has linked, as `link.data` keys it by the provider's word. */
        LinkedSource: {
            /** Whether Taji reads its data (`data.<provider>`, `ui/settings/set`); off leaves its accounts linked and tradable. */
            enabled: boolean;
            /** Whether its sign-in was refused as spent, which only a new link repairs; `false` for a key. */
            expired: boolean;
            /** Its settings below the provider; absent where it declares none. */
            options?: components["schemas"]["LinkedOption"][];
            /** What the link buys: the provider's own tier word, else each class's access where its plan decides any, else `null`. */
            tier: (components["schemas"]["Tier"] | null);
        };
        /** A venue this device has linked, as the `link` node keys it by the venue's own word. */
        LinkedVenue: {
            /** Whether a refresh was refused as spent. */
            expired?: boolean;
            /** How it was linked: `key` (a pasted key pair) or `oauth` (a sign-in this device holds a refresh token for). */
            method: string;
            /** Whether the venue has a plan the kernel probes, so a `null` `tier` is undetected rather than none. */
            plans: boolean;
            /** The venue's own word. */
            provider: string;
            /** The Unix second the sign-in dies, 7 days after the code exchange, `null` without a marker. */
            refresh_by_utc?: (number | null);
            /** True from a day before that, or once a refresh was refused as dead, when `taji link <venue>` signs in again. */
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
            /** Columns appended to `columns` where sent, else to the list's current columns; the answer is that of posting them all as `columns` (dedup, order, 400 `too_many`). */
            add: (components["schemas"]["WatchColumnAsk"][] | null);
            /** The figures each row shows after its symbol, kept in the standard order. */
            columns: (components["schemas"]["WatchColumnAsk"][] | null);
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
        /**
         * One watchlist row, its own key: an item, or a `###<name>`
         * section row. Held as `{"symbol": "<item>"}` or `{"symbol": "###<name>"}`.
         */
        ListedAsk: {
            /** The item, `kind:key`, or `###<name>` for a section row. */
            symbol: string;
        };
        /** One event the agent named. */
        ListedEvent: {
            /** When it was knowable, UTC seconds. */
            at_utc: number;
            /**
             * Events sharing a group are one period, entering on the group's
             * earliest entry bar: one cycle, however many symbols it spans.
             */
            group: (string | null);
            /** The item, `kind:key`. */
            symbol: string;
        };
        /** One event the agent named. */
        ListedEventAsk: {
            /** When it was knowable, UTC seconds. */
            at_utc: number;
            /**
             * Events sharing a group are one period, entering on the group's
             * earliest entry bar: one cycle, however many symbols it spans.
             */
            group: (string | null);
            /** The item, `kind:key`. */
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
            /** Each linked provider whose source is down, whatever class it reads. */
            down: components["schemas"]["DownProvider"][];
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
         * The venue's own margin and liquidation state, decimals as text.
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
        /**
         * What a layer mark draws: a box between two prices, a box to the next row,
         * a line, a disc or a served cell's text.
         */
        MarkKind: ("rect" | "band" | "segment" | "circle" | "label");
        /** How live a mark is. */
        MarkState: (("live" | "delayed" | "stale" | "disconnected") | "historical" | "not_connected");
        /** A theme colour a layer mark draws in. */
        MarkTone: ("up" | "down" | "ink" | "accent" | "muted");
        /**
         * A market order from the account: `qty` of `symbol` now, opening, adding to
         * or reducing a position.
         */
        MarketOrder: {
            /** A UUIDv7 the sender mints (RFC 9562 §5.7): the order goes out under it, and a repeat places nothing. Omitted, the kernel mints one. */
            intent_id: (string | null);
            /** The live-intent rule, per order: `true` acts on a live account, 409 `not_live` on a paper or sim one; absent or `null` is `false`, 409 `live_intent` on a live one. */
            live: (boolean | null);
            /** `true`: the user was shown no confirmation (One-click trading), refused 409 `one_click_off` while the setting is off; absent or `false` a confirmed send. */
            one_click: (boolean | null);
            /** Shares or contracts. */
            qty: (string | number);
            side: components["schemas"]["SideWord"];
            /** An item as `draft/stage` takes it (`equity:AAPL`). */
            symbol: string;
        };
        /** A product's latest row as marks on a profile's price axis. */
        Marks: {
            /** A second figure of that row, right-aligned in the foot after `foot`'s. */
            aside: (components["schemas"]["DrawnColumn"] | null);
            /** Price columns of its latest row, a mark each, labelled by `label`, else by the price. */
            columns: components["schemas"]["DrawnColumn"][];
            /** One column of that row, printed in the foot. */
            foot: (components["schemas"]["DrawnColumn"] | null);
            /** Its word, `<plugin>.<name>`. */
            product: string;
            /** Its query words, `symbols` among them. */
            words: { [key: string]: string };
        };
        /** What is measured from each entry. */
        Measure: ("forward" | "window" | "excursion" | {
            path: {
                /** `[before, after]`, in bars. */
                span: number[];
            };
        });
        /** What is measured from each entry. */
        MeasureAsk: ("forward" | "window" | "excursion" | {
            path: {
                /** `[before, after]`, in bars. */
                span: number[];
            };
        });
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
        /** JSON Patch 'move' operation representation */
        MoveOperation: {
            /**
             * JSON-Pointer value [RFC6901](https://tools.ietf.org/html/rfc6901) that references a location
             * to move value from.
             */
            from: string;
            /**
             * JSON-Pointer value [RFC6901](https://tools.ietf.org/html/rfc6901) that references a location
             * within the target document where the operation is performed.
             */
            path: string;
        };
        /**
         * Does the venue hold a bracket/OCO construct of its own? Independent of
         * whether it will hold a standalone resting stop — collapsing the two
         * silently supervises a stop the broker would have held.
         */
        NativeBracket: (("BracketNative" | "None" | "NotApplicable" | "Unverified") | "PairOnPosition");
        /** The counted days most like today. */
        Near: {
            /** At most K, one per session, most like today first. */
            days: components["schemas"]["NearDay"][];
            /** The features' names in the spec's order: the order of every `features`. */
            on: string[];
            /** Today, as of the last bar read. */
            today: components["schemas"]["NearToday"];
        };
        /** One counted period most like today. */
        NearDay: {
            /** The period's entry bar start; with a `path` measure, `paths.lines` has it. */
            at: number;
            /** Its features at the entry bar; null unread. */
            features: (number | null)[];
            /** Whether the period hit. */
            hit: boolean;
            /** Its whole session, as NearToday's line. */
            line: number[][];
            /** Features within MATCH standard deviations of today's. */
            matched: number;
            /** Its session's first bar start: minute 0 of `line`. */
            open_utc: number;
            /** Its move over the first horizon, price units from the entry close. */
            points: number;
        };
        /** Today's session so far. */
        NearToday: {
            /** Its features at that bar; null unread. */
            features: (number | null)[];
            /** [minutes from open_utc, close less the anchor] per bar, first bar to the last read. */
            line: number[][];
            /** Its session's first bar start: minute 0 of `line`. */
            open_utc: number;
            /** The last bar read's start. */
            through_utc: number;
        };
        /** Whether the step an agent is doing on a flow waits on the user's own hand. */
        Need: {
            /** The flow's id, as `GET /read/flows` serves it. */
            flow: string;
            /** `true` while the step waits on the user; `false` clears it. */
            need: boolean;
        };
        /** One need on one class, as a read would go: who it asks, and who would serve it. */
        NeedPlan: {
            /** The linked, on providers that serve it, by id; empty, a read finds none. */
            asks: string[];
            /** The class it is judged on: the need's own, else the one asked; `None`, any. */
            class: (string | null);
            need: components["schemas"]["DataNeed"];
            /** The providers unlinked or linked with their data off that would serve it, by id. */
            would: string[];
        };
        /** The edge over the periods a quote was read for, each less its own cost. */
        Net: {
            /** Periods with a cost, of `all.n`. */
            n: number;
            /**
             * Their mean signed points less cost; absent where any period's cost
             * has no points.
             */
            points?: (number | null);
            /** Their mean signed return less `cost.ret`. */
            ret: number;
            /** Their mean quoted spread, `cost.ret`: a round trip's cost as a fraction. */
            spread: number;
            /** `points` × the multiplier; null without one or without `points`. */
            usd: (number | null);
            /**
             * Those whose signed points less `cost.points` are above zero; their
             * signed return less `cost.ret`, where `points` is absent.
             */
            wins: number;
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
            /** The oldest of the legs' quote times; `null` where a leg's quote carries none (Yahoo's). */
            ts: (string | null);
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
            /** A provisional pane's layers on one chart. */
            lease: (components["schemas"]["Lease"] | null);
            /** Placement against the anchor; omitted = `right`. */
            position: (components["schemas"]["AgentPanePosition"] | null);
            /** The pane's props, held to its kind's `props` schema as `GET /read/plugins` lists it (400 `bad_props`); a kind with none takes none (400 `no_props`). Omit for a pane not yet configured. */
            props: unknown;
            /** Open the pane as an answer: placed in no layout, it floats over the desk, the one focused last shown, recallable from the strip until `layout/keep` docks it; ended a day after it was last focused, the least recently focused first past eight. Never a `chart`; `anchor_pane_id` and `position` are unused. Answers its id in `pane_ids`. */
            provisional: boolean;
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
        /** How far one node of a view can be drawn. */
        NodeStatus: ("ready" | "missing_data" | "not_built");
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
            /** Whether a fire starts a turn of the user's agent. */
            agent?: boolean;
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
            /** Start a turn of your agent on a fire; default `false`. On the agent's token it waits for your approval. */
            agent?: (boolean | null);
            /** `24/7` (the default), `weekdays`, `working` (Mo-Fr 09:00-18:00) or `{days, from, to}`: `days` some of `mo`..`su`, `from` and `to` `HH:MM` in the display timezone. A fire outside it still fires, notes and logs, `muted`. */
            schedule?: (components["schemas"]["Schedule"] | null);
            /** Play the sound; default `true`. */
            sound?: (boolean | null);
            /** How long the sound plays: `0` once (the default), else `3`, `5`, `10`, `30` or `60`. */
            sound_secs?: (number | null);
            /** Show the window's toast; default `true`. */
            toast?: (boolean | null);
        };
        /**
         * The members of an alert's notification a body names; an `add` takes the
         * default for the rest, an `edit` the watch's own.
         */
        NotifyKeysAsk: {
            /** Start a turn of your agent on a fire; default `false`. On the agent's token it waits for your approval. */
            agent?: (boolean | null);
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
            /** A depth stream's live rows: what the book covers, `get/depth`'s `scope` metadata, where every symbol in the frame states one and they agree. Else absent. */
            scope?: components["schemas"]["BookScope"];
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
            /** A bars stream's: the finer interval its history is built from (`1s`, `1m`, `5m`, `30m`, `1h`, `4h`, `D`); absent where the bars asked are the provider's own, and on a tick stream's. */
            built_from?: string;
            /** The refusal's `ReadError` tag (`not_served`, `not_listed`, `fetch_first`, …); `null` while none. */
            code: (string | null);
            /** How many seconds late a `delayed` feed's rows arrive; `null` unless `delayed`. */
            delay_s: (number | null);
            /** Each linked provider whose feed is down that would serve the item, in the hub's order: a bars stream's, those reading the class's bars, an option's only where it alone serves the class's bars; a tick stream's, those streaming the product, an option's likewise, absent while none. */
            down?: components["schemas"]["DownProvider"][];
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
            /**
             * Its manifest's `about`, the one line a card shows under its name, control
             * characters dropped and 200 characters at most; `null` without one.
             */
            description: (string | null);
            /**
             * Its manifest's `[details]` text, plain text, paragraphs split on blank
             * lines; `null` without one. Its screenshots are served once installed.
             */
            details_text: (string | null);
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
             * publisher first where another artifact is installed.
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
        /** A peg's offset from its reference price. */
        Offset: ({
            /** A price amount. */
            Amount: string;
        } | {
            /** A percent of the price, `2` for 2 %. */
            Percent: string;
        });
        /** A peg's offset from its reference price. */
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
        /** One of a spec's `only`: the events kept by a feature above a figure. */
        Only: {
            /** The figure it is compared with. */
            above: number;
            /**
             * `true` keeps the events where the feature is above `above`; `false`,
             * those at or below it.
             */
            holds?: boolean;
            /** The feature compared. */
            of: components["schemas"]["FeatureOf"];
        };
        /** One of a spec's `only`: the events kept by a feature above a figure. */
        OnlyAsk: {
            /** The figure it is compared with. */
            above: number;
            /**
             * `true` keeps the events where the feature is above `above`; `false`,
             * those at or below it.
             */
            holds?: boolean;
            /** The feature compared. */
            of: components["schemas"]["FeatureOfAsk"];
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
         * One side of an indicator condition: a number, the spot, an indicator's
         * plot, its name pinned when the alert was added, a product's column or a stored
         * table's value, each read on the trigger's symbol.
         */
        Operand: (number | components["schemas"]["Spot"] | {
            indicator: components["schemas"]["Plot"];
        } | {
            product: components["schemas"]["ProductColumn"];
        } | {
            tool: components["schemas"]["ToolColumn"];
        });
        /**
         * One side of an indicator condition: a number, the spot, an indicator's
         * plot, its name pinned when the alert was added, a product's column or a stored
         * table's value, each read on the trigger's symbol.
         */
        OperandAsk: (number | components["schemas"]["Spot"] | {
            indicator: components["schemas"]["PlotAsk"];
        } | {
            product: components["schemas"]["ProductColumnAsk"];
        } | {
            tool: components["schemas"]["ToolColumnAsk"];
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
         * The orders Taji sends a venue for one class today, nothing wider. Empty
         * sends none, the default of a declaration that names none.
         */
        OrderCoverage: {
            /** The order constraint fields Taji sends this venue; empty sends none. */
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
         * An order as any source submits it: who sent it, its reference price and
         * what it trades. `intent_id` is the idempotency key: the same id sent twice
         * is one order at the venue.
         */
        OrderIntent: {
            /** Broker account number (opaque). */
            account: string;
            /**
             * The underlying's price a hedged option order (a single contract whose
             * fills the venue hedges on the underlying) is gated at, the hedge bounded
             * at delta 1. Required on a hedged order,
             * absent on every other.
             */
            hedge_ref?: (components["schemas"]["HedgeRef"] | null);
            /**
             * UUIDv7 — construct with `taji_types::ids::mint("intent")` at every
             * construction site (sortable by creation time; NOT `Uuid::new_v4()`).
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
             * When `ref_price` was read, the quote's or snapshot's own instant. An
             * order whose reference price is older than the risk gate's maximum age
             * is refused.
             */
            ref_price_asof: string;
            source: components["schemas"]["OrderSource"];
        };
        /**
         * What the order does, in one of two shapes: one instrument with an
         * optional entry and its exits, or a net-priced spread. The order's word is
         * derived from the shape, never sent. An unknown field is refused.
         */
        OrderKind: ({
            Order: {
                /** A reprice walk on a working limit entry. */
                chase?: (components["schemas"]["Chase"] | null);
                constraints?: (components["schemas"]["Constraints"] | null);
                /**
                 * Left out on an option, `Close` where the account holds the contract
                 * on the other side, else `Open`, refused while what it holds is
                 * unknown; on any other instrument, the venue's plain buy or sell.
                 * `Open` on a `Sell` is a short, `Close` on a `Buy` a cover.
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
         * What the order does, in one of two shapes: one instrument with an
         * optional entry and its exits, or a net-priced spread. The order's word is
         * derived from the shape, never sent. An unknown field is refused.
         */
        OrderKindAsk: ({
            Order: {
                /** A reprice walk on a working limit entry. */
                chase?: (components["schemas"]["ChaseAsk"] | null);
                constraints?: (components["schemas"]["ConstraintsAsk"] | null);
                /**
                 * Left out on an option, `Close` where the account holds the contract
                 * on the other side, else `Open`, refused while what it holds is
                 * unknown; on any other instrument, the venue's plain buy or sell.
                 * `Open` on a `Sell` is a short, `Close` on a `Buy` a cover.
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
            /** `true`: the user was shown no confirmation (One-click trading), refused 409 `one_click_off` while the setting is off; absent or `false` a confirmed send. */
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
            /** The id the order goes out under, whatever comes of it: one refused after the 202 reads at `orders/<intent_id>`. A modify the venue replaces keeps the replaced order's, and a reverse's is its closing order's, or its opening one's where another order had closed the position first. */
            intent_id: string;
            /** The path of the node the verb acted on. */
            node: string;
            rule: components["schemas"]["RouteRule"];
            /** The `/ws/live` number of the last frame the verb sent, absent where it sent none: a frame at or past it covers the change. */
            seq?: number;
        };
        /**
         * A verb that may wait for approval: its own answer when sent, else the
         * parked act awaiting the user.
         */
        OrderRoutedOrAwaiting: (components["schemas"]["OrderRouted"] | components["schemas"]["Awaiting"]);
        /** An order's side, lowercase. */
        OrderSide: ("buy" | "sell");
        /**
         * Who sent the order: a strategy seat, the person, their agent, one of
         * Taji's own flattens or reconciles, or an exit Taji worked for one of those.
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
         * Where one order stands.
         *
         * - `PendingIntent`: Taji holds the order; the venue has not acknowledged it.
         * - `Acked`: the venue acknowledged an order id; no fills yet.
         * - `PartiallyFilled`: at least one execution, not all legs at target.
         * - `Filled` / `Canceled` / `Rejected` / `Expired` / `TerminalPartial`:
         *   terminal.
         * - `Unknown`: the venue's answer was lost; the next reconcile with the venue
         *   settles it. Not terminal.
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
            /** The bracket row, and what the click actually sends, or where the venue does not take every leg with the entry the words `draft/place` is refused `held_exits` with; a spread's `+1 <contract> · −1 <contract>`. */
            legs: string;
            /** A stop limit's limit the same way; `null` off a stop limit. */
            limit_against: (string | null);
            /** While the clock is outside the regular session, `<open>` the next regular open as `Mon 09:30 ET` (the date beside the weekday when it is more than six days away, `Mon Dec 28 09:30 ET`): for an extended-hours entry carrying pairs, which goes in the regular session, `<venue> can't attach take-profit/stop-loss to extended-hours orders. This bracket goes live at the open, <open>.`; for a stop or a stop limit on an equity or an option sent in the regular session, `<venue> holds this stop until the open, <open>; it can't trigger before then.`; for a limit, a market or a spread sent there, `<venue> takes this order in the regular session only. It queues for the open, <open>.`, or `It queues for the open, <open>.` alone where the draft chose the regular session. Then, while Taji's record of the account and its venue disagree on the drafted instrument (an open break, a crypto fee's excepted), after a space, `Taji shows <expected> <symbol>, <venue> shows <actual>. Your order still goes to <venue>; the position and P&L shown here may be off until they agree.` (an order break's: `Taji's book and <venue> disagree on <symbol>. Your order still goes to <venue>; ...`). Else `null`. A spread's is the session one, then, with exits, after a space, `Taji holds this spread's exits itself, at every venue, and only while Taji runs; <venue> rests the entry only.` */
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
            /** Every figure with the basis it was derived from: `Quantity`; `Risk to stop` Σ qtyᵢ·|anchor − stopᵢ| (a spread's Σ qtyᵢ·|stopᵢ − net|·multiplier in dollars, none without a multiplier); `Reward to take`; `R multiple`; `Cost` qty × price × point value (none without a point value; a future's is `Notional`, no margin guessed; a pair's names its dollars); `Breakeven` a single leg's strike ± premium; `Tick` dollars per tick at the anchor's rung, per contract or share; `Notional` an equity's at its limit, else its stop, else the price seen. A pair's units print as the draft carries them. */
            stats: components["schemas"]["Stat"][];
            /** The ladder the price, a spread's net, moves on: what the row's venue states for the contract once its read answers, Taji's table until then; `null` where neither knows one. */
            ticks: (components["schemas"]["Ticks"] | null);
            /** The side of its quote the price, a spread's net, follows, and whether it holds; `null` while it does not track. */
            track: (components["schemas"]["TrackFace"] | null);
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
        /** Where a part comes from: a catalog row, a playbook, a figure a custom computed. */
        Origin: ("taji" | "plugin" | "yours");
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
            /** `true`: the user was shown no confirmation (One-click trading), refused 409 `one_click_off` while the setting is off; absent or `false` a confirmed send. */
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
        /** A fault Taji's window caught in a written plugin's pane. */
        PaneFault: {
            /** What the pane threw; its first 200 characters are kept. */
            message: string;
            /** The plugin's id, as `GET /read/plugins` rows it. */
            plugin: string;
            /** The throw's stack as the frame's page wrote it: its first frame in the pane's own modules places the fault. */
            stack: string;
        };
        /** A pane focused. */
        PaneFocus: {
            /** The numeric id of the pane to focus, as learned from the chart read model. */
            pane_id: number;
        };
        /** The answer `layout/keep` docks, and where. */
        PaneKeeping: {
            /** The pane it lands against, as `add_pane`'s; absent, the focused pane. */
            anchor_pane_id: (number | null);
            /** When a card's study or a table it docks runs again: `close`, absent, at each close of its bars; `pre_open`, at 09:00 New York on each US equities session day. */
            due: components["schemas"]["Due"];
            /** The answer's id, as the layout read's `answers[].pane_id` gives it. */
            pane: number;
            /** As `add_pane`'s; absent, `right`. */
            position: (components["schemas"]["AgentPanePosition"] | null);
        };
        /**
         * What a grid cell shows. Only `Chart` carries engine state; the window
         * draws the others' bodies off the chart they follow (their link group's,
         * else the desk's focused chart) and the stage.
         */
        PaneKindRecord: (("chart" | "ladder" | "book" | "watchlist" | "alerts" | "notes" | "calendar" | "screener") | "details" | "chain" | "ticket" | "table" | "news" | "financials" | "filings" | "agent" | string);
        /** A plugin's pane kind, less `props`. */
        PaneKindSummary: {
            /** `<id>.<word>`, which `layout/add_pane` takes as `kind`. */
            kind: string;
            /** The text the window shows for it. */
            label: string;
        };
        /** One level: a product's column, or a chart binding's output. */
        PaneLevel: (components["schemas"]["ColumnLevel"] | components["schemas"]["IndicatorLevel"]);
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
        /** The plugin whose pane staged a draft, by id (never a name it wrote). */
        PaneRef: {
            /** The plugin's id. */
            plugin: string;
            /** The plugin's version. */
            version: string;
            /** Whether your agent wrote the plugin. */
            written: boolean;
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
        /** What a layout verb answers: the node, the panes the apply returned, and what a view on one lacks. */
        Panes: {
            /** The path of the node the verb acted on. */
            node: string;
            /** The layout's panes in slot order for `set_layout`, the new pane for `add_pane`, the pane answered for `popup`, empty otherwise. */
            pane_ids: number[];
            /** For `add_pane`, `set_kind` and `popup`, each part with no data of the `taji.view` their pane holds; empty where every part has its data, for another kind and for any other verb. */
            short: components["schemas"]["ShortPart"][];
        };
        /** One param of a recipe. */
        Param: {
            /** What it is. */
            about: (string | null);
            /** Taken where the run gives none, and listed in `assumed` then. */
            default: unknown;
            /** What the screen's item fills, where it fills any; absent, nothing. */
            fills?: (components["schemas"]["ParamFill"] | null);
        };
        /** One param of a recipe. */
        ParamAsk: {
            /** What it is. */
            about: (string | null);
            /** Taken where the run gives none, and listed in `assumed` then. */
            default: unknown;
            /** What the screen's item fills, where it fills any; absent, nothing. */
            fills?: (components["schemas"]["ParamFill"] | null);
        };
        /** What a window fills a param with from the item on screen. */
        ParamFill: ("symbol" | "symbols" | "signal");
        /** A param's value. */
        ParamValue: (boolean | number | string);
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
        /** JSON Patch single patch operation */
        PatchOperation: (({
            op: "add";
        } & components["schemas"]["AddOperation"]) | ({
            op: "remove";
        } & components["schemas"]["RemoveOperation"]) | ({
            op: "replace";
        } & components["schemas"]["ReplaceOperation"]) | ({
            op: "move";
        } & components["schemas"]["MoveOperation"]) | ({
            op: "copy";
        } & components["schemas"]["CopyOperation"]) | ({
            op: "test";
        } & components["schemas"]["TestOperation"]));
        /** One event's path, every figure from the entry bar's close. */
        Path: {
            /** The run against. */
            against: number;
            /** The entry bar's start. */
            at: number;
            /** The largest fall of a close from the highest close before it, entry on. */
            drawdown: number;
            /**
             * The largest run in favour and against over the bars after entry; a
             * `down` hit is in favour as price falls.
             */
            favour: number;
            /** The offsets of the span's highest high and lowest low. */
            high: number;
            /** The lowest low's offset. */
            low: number;
            /** `close[e+k] / close[e] - 1` for each offset `k` from `-before` to `after`. */
            returns: number[];
            /** The item, `kind:key`. */
            symbol: string;
            /**
             * Bars from entry to the first close back at or above entry after the
             * lowest close; 0 when no close fell below entry; `null`: not within the span.
             */
            to_regain: (number | null);
            /** Bars from entry to that fall's lowest close; 0 with no fall. */
            to_trough: number;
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
        /** One period's mean path. */
        PathLine: {
            /** The period's entry bar start. */
            at: number;
            /** Its return from the entry close at each offset. */
            returns: number[];
        };
        /**
         * A `path` row's summary over its separate periods, each the mean path of
         * the events entering on its bar.
         */
        Paths: {
            /** Under the floor, each event's path, singly; empty otherwise. */
            cases: components["schemas"]["Path"][];
            /** The events in those periods: the n of `highs` and `lows`. */
            events: number;
            /** How many events' highest high, and lowest low, came in each tenth of the span. */
            highs: number[];
            /** Periods whose end lies within the 25th–75th and the 10th–90th percentile at the end; null under the floor. */
            inside?: (number[] | null);
            /** Each period with a full path, its mean path at `quantiles`' offsets: at every n. */
            lines?: components["schemas"]["PathLine"][];
            /** The lows' count per tenth. */
            lows: number[];
            /** Separate periods: the n of `quantiles` and `today`. */
            n: number;
            /**
             * For each offset from `-before` to `after`, the periods' returns at the
             * 10th, 25th, 50th, 75th and 90th percentiles; `null` under the floor of
             * 30 periods.
             */
            quantiles: (number[][] | null);
            /** `[before, after]`. */
            span: number[];
            today: (components["schemas"]["Today"] | null);
        };
        /**
         * A spread's dollars at expiry for its qty: `None` on a side where it is
         * unbounded. `max_loss` is the loss as a positive figure. `vertices` is the
         * curve as `[underlying, dollars]`, ascending: each strike, plus one point a
         * width (the strikes' span, a tenth of the strike for one) past each end,
         * the low one at no less than zero; straight lines between them are exact.
         * The rest is the option model's, empty and `null` where it has not run.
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
             * `[underlying, the position's greek]` at `current`'s points, for the
             * greek asked; empty where none was asked.
             */
            greek?: [string, string][];
            /** The position's greeks at spot; absent where the model has not run. */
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
        /** One separate period: the events entering on one bar, as their mean. */
        Period: {
            /** The entry bar's start. */
            at: number;
            /** The mean of its events' quoted spreads; absent unless every event entering on it carries one. */
            cost?: (components["schemas"]["QuotedSpread"] | null);
            /** The events entering on it. */
            events: number;
            /** The hit rule held on the mean outcome. */
            hit: boolean;
            /**
             * Its one event's earnings move implied by the options at the base session's close, a
             * fraction, where Taji recorded that chain; absent otherwise or where several events entered.
             */
            implied?: (number | null);
            /** The mean of its events' moves, first close to last, in price units. */
            points: number;
            /** The mean of its events' returns. */
            ret: number;
        };
        /** An image a question carries. */
        Picture: {
            /** Its bytes in base64. */
            data: string;
            /** Its media type. */
            mimeType: components["schemas"]["PictureType"];
        };
        /** The image types both agents read. */
        PictureType: ("image/png" | "image/jpeg" | "image/gif" | "image/webp");
        /** A pane or an answer whose reads take a pin, pinned to one provider, which `desk/<id>/layout` serves as its `provider`; a chart's bars load again on it (`view`'s `pin`). */
        Pinning: {
            /** The pane's id, the path's where it names one: a pane of the active layout, the popup included, or an answer; absent, the path's, else the Desk's chart pane. */
            pane_id: (number | null);
            /** A provider or an account handle, linked and on; `null` returns to the hub's ranking. Kept until then or the pane's end, the provider since unlinked or switched off included. */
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
            /** When Taji received the order, UTC seconds. */
            at_utc: number;
            /**
             * Quantity-weighted over its entry's fills, a bracket's exits out; `null`
             * with none or across a spread's legs.
             */
            avg_fill_price: (string | null);
            /** Its chase while one walks it, `null` on an order no chase walks. */
            chase: (components["schemas"]["ChaseState"] | null);
            /** The `rev` of the staged draft whose place sent it, `null` on one no draft sent. */
            draft_rev: (string | null);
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
            /** The order's id, the `intent_id` it was placed with. */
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
            /**
             * Whether a reprice or a cancel of it is out: while `true` the row may read
             * ended though an order is about to work in its stead.
             */
            moving: boolean;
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
            /** `true`: the user was shown no confirmation (One-click trading), refused 409 `one_click_off` while the setting is off; absent or `false` a confirmed send. */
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
            /** `true`: the user was shown no confirmation (One-click trading), refused 409 `one_click_off` while the setting is off; absent or `false` a confirmed send. */
            one_click: (boolean | null);
            /** An item as `draft/stage` takes it (`equity:AAPL`). */
            symbol: string;
        };
        /** A plan written by hand, on `plans/open`: `pairs`, or the sugar `stop`, `takes` and `runner`. */
        PlanOpening: {
            /** The live-intent rule, per order: `true` acts on a live account, 409 `not_live` on a paper or sim one; absent or `null` is `false`, 409 `live_intent` on a live one. */
            live: (boolean | null);
            /** `true`: the user was shown no confirmation (One-click trading), refused 409 `one_click_off` while the setting is off; absent or `false` a confirmed send. */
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
        /** An agent platform `taji register list` finds on this machine. */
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
        /** One playbook whole: its entry, its steps and card, and its prose. */
        Playbook: {
            /** The view's layout. */
            card: unknown;
            /** The desk it builds in one pass; `null` for none. */
            desk: (components["schemas"]["RecipeDesk"] | null);
            /** The id its route takes. */
            id: string;
            /** What the kept tool does; alerts worth offering. */
            keep: string;
            /**
             * What its steps read at their defaults, derived from them; a step
             * that takes a param with no default adds its needs at the run.
             */
            needs: components["schemas"]["DataNeed"][];
            /** What the answer must never state. */
            never: string;
            origin: components["schemas"]["Origin"];
            /** Each param by name, with its default. */
            params: { [key: string]: components["schemas"]["Param"] };
            /** The question it answers. */
            question: string;
            /** On each class `needs` are read at, those no linked, on provider serves. */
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
                /**
                 * What it says to a person: `Ready: bars from Yahoo`, or
                 * `Needs order book on equities: link Schwab or turn on Alpaca`. A
                 * written plugin's product leads with its seated `<id>@N`
                 * (`mine@2: Ready: bars from Yahoo`), and reads `mine@2: checking` while
                 * a write of its id checks, and `mine@2: waiting for you to type its key`
                 * (or `to sign in`) while its `[sign_in]` is unlinked.
                 */
                sentence: string;
                /**
                 * The same in a list's few words: `Ready · Yahoo Finance`,
                 * `Needs a source · Alpaca, Databento +2` or `Not available`; a written
                 * plugin's product checking or waiting for you, its `sentence`.
                 */
                short: string;
            }[];
            /** What the answer must state, gaps included. */
            say: string;
            /** Run in order. */
            steps: components["schemas"]["RecipeStep"][];
            /** Which questions it answers, and which it does not. */
            when: string;
        };
        /** One playbook as the index lists it. */
        PlaybookEntry: {
            /** The id its route takes. */
            id: string;
            /**
             * What its steps read at their defaults, derived from them; a step
             * that takes a param with no default adds its needs at the run.
             */
            needs: components["schemas"]["DataNeed"][];
            origin: components["schemas"]["Origin"];
            /** Each param by name, with its default. */
            params: { [key: string]: components["schemas"]["Param"] };
            /** The question it answers. */
            question: string;
            /** On each class `needs` are read at, those no linked, on provider serves. */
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
                /**
                 * What it says to a person: `Ready: bars from Yahoo`, or
                 * `Needs order book on equities: link Schwab or turn on Alpaca`. A
                 * written plugin's product leads with its seated `<id>@N`
                 * (`mine@2: Ready: bars from Yahoo`), and reads `mine@2: checking` while
                 * a write of its id checks, and `mine@2: waiting for you to type its key`
                 * (or `to sign in`) while its `[sign_in]` is unlinked.
                 */
                sentence: string;
                /**
                 * The same in a list's few words: `Ready · Yahoo Finance`,
                 * `Needs a source · Alpaca, Databento +2` or `Not available`; a written
                 * plugin's product checking or waiting for you, its `sentence`.
                 */
                short: string;
            }[];
        };
        /** A playbook's run: the params it is given. */
        PlaybookParams: {
            /** Each param by name; the rest take their defaults. */
            params: { [key: string]: unknown };
        };
        /** What a playbook run answers. */
        PlaybookRun: {
            /** Every param and spec member Taji defaulted. */
            assumed: components["schemas"]["Assumed"][];
            /**
             * The last study's card once every step has ended; `null` before, or
             * with no study run.
             */
            card: (components["schemas"]["Card"] | null);
            /**
             * What was not served: each failed read's, then each study card's and
             * table's, then a view the desk refused.
             */
            gaps: components["schemas"]["Gap"][];
            /** Its id: `GET /read/desk/<id>/playbooks/runs/<run>` reads it on. */
            id: string;
            /**
             * Each `read` step's value by its `as`: a figure of the run's instant,
             * never one as it stood at a past event.
             */
            read: { [key: string]: unknown };
            /** Why a step stopped the run; `null` while it runs or once it ends whole. */
            reason: (string | null);
            /**
             * Each study step's run, in step order; one still `running` reads on at
             * `GET /read/desk/<id>/studies/<study>`.
             */
            studies: components["schemas"]["StudyRun"][];
            /**
             * The last table, ranked where a rank step scored it, once every step
             * has ended; `null` before, or with no table step.
             */
            table: (components["schemas"]["Table"] | null);
            /**
             * Each table step's run, in step order; `cancel` at
             * `POST /verb/desk/<id>/tables/<table>/cancel`.
             */
            tables: components["schemas"]["TableRun"][];
            /**
             * `card` and `table` as the kernel words them, then each of `read`, for
             * the agent to quote.
             */
            text: (string | null);
            /**
             * The answer it opened: its first table's from that table's start, then
             * its last study's card, else its last table's, once every step has
             * ended; `null` before, with nothing to show, or closed before its card
             * took its place.
             */
            view: (components["schemas"]["View"] | null);
        };
        /**
         * `GET /read/playbooks`: every playbook, by id; a Desk's index, its saved
         * ones after.
         */
        Playbooks: components["schemas"]["PlaybookEntry"][];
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
        /**
         * An indicator's output at the last bar closed by the table's instant, as
         * a chart binding computes it over the same bars.
         */
        PlotColumn: {
            /** Its column's name; its own word when unset. */
            as: (string | null);
            /** The output read; its first when unset. */
            output: (string | null);
            /** Its parameters; its defaults where unset. */
            params: { [key: string]: unknown };
            /** The indicator: `sma`, `relative_volume@1`, a custom's `name@N`. */
            plot: string;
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
            /** Its manifest's `[card]`; `null` without one. */
            card: (components["schemas"]["PluginCard"] | null);
            /** The paths it claims. */
            claims: string[];
            /** What you consent to, on a plugin shipped with this build that runs from boot and waits for your consent (`reason` `consent`); once seated on your consent, the consent you gave; `null` on any other. */
            consent: (components["schemas"]["PluginConsent"] | null);
            /** Its own data budget in USD, a decimal string, which you set by hand in Taji's window (`plugins/budget`); `"0"` until set. */
            data_budget: string;
            /** Whether its manifest keeps records for each Desk (`desk_records`); `false` where no manifest is read. */
            desk_records: boolean;
            /** Its manifest's `[details]`; `null` without one. */
            details: (components["schemas"]["PluginDetails"] | null);
            /** Read per request. */
            enabled: boolean;
            /** Each key it adds to a core node, so a key read there names its plugin; none on a refused plugin. */
            fields: components["schemas"]["PluginField"][];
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
            /** Whether it is opted in to trade live (`plugins/live`): `false` on any plugin not installed from Taji's registry, `null` while Taji's vault is locked. */
            live: (boolean | null);
            /** Its logo; `null` without one. */
            mark: (components["schemas"]["PluginMark"] | null);
            /** Its manifest's name. */
            name: string;
            /** The paths of its nodes. */
            nodes: string[];
            /** Whether its manifest may raise notices (`notices`); `false` where no manifest is read. */
            notices: boolean;
            /** Whether it declares `[orders]`, so it may propose strategies and opt in to trade live. */
            orders: boolean;
            /**
             * Its `[[ui.panes]]` where its window half is compiled in, so it lists no
             * `ui`; empty otherwise, a framed plugin's kinds being `ui.panes`.
             */
            panes: components["schemas"]["PluginPaneKind"][];
            /** Its own data products. */
            products: components["schemas"]["PluginProduct"][];
            /** Who published it, on an installed one. */
            publisher?: string;
            /** Why it is not enabled; `null` while it is. */
            reason: (string | null);
            /** What the next launch makes of a plugin compiled into this build whose switch moved since this launch (`plugins/disable`, `plugins/enable`): `false` leaves it out, `true` seats it; `null` on any other. */
            relaunch: (boolean | null);
            /** The sandbox its process runs in, on a process plugin. */
            sandbox?: string;
            /** Its `[[sidecars]]` rows, the helpers it runs beside its own process; none on a refused plugin, which runs nothing. */
            sidecars: components["schemas"]["PluginSidecar"][];
            /** Its skill fragments. */
            skill: string[];
            source: components["schemas"]["PluginSource"];
            /** What every pull naming it cost, in USD, a decimal string. */
            spent_usd: string;
            /** Its vendor's terms, where its manifest states them. */
            terms?: string;
            /** Present where its manifest declares `[ui]`. */
            ui?: components["schemas"]["PluginUi"];
            verbs: components["schemas"]["PluginVerb"][];
            /** Its manifest's version. */
            version: string;
            /** Its versions, on a written one; `null` on any other. */
            written: (components["schemas"]["PluginWrittenRow"] | null);
        };
        /** A plugin's own data budget, set by hand. */
        PluginBudget: {
            /** USD, a decimal string ≥ 0. */
            data_budget: string;
            /** The plugin's id, as `GET /read/plugins` rows it. */
            id: string;
        };
        /** What `plugins/budget` answers: the plugin's budget as written and its spend. */
        PluginBudgetSet: {
            /** Its data budget in USD, a decimal string. */
            data_budget: string;
            /** The plugin's id. */
            id: string;
            /** What every pull naming it cost, in USD, a decimal string. */
            spent_usd: string;
        };
        /**
         * What a plugin gives and needs, in a few words each, as its manifest's
         * `[card]` says.
         */
        PluginCard: {
            /** What it costs; `null` unsaid. */
            cost: (string | null);
            /** Its market data's timeliness in the vendor's own words; `null` unsaid. */
            feed: (string | null);
            /** What linking it needs; `null` unsaid. */
            needs: (string | null);
            /** What it gives. */
            value: string;
        };
        /** Files to check as a write of them would, storing nothing. */
        PluginCheck: {
            /** The plugin's files, `taji-plugin.toml` among them: 96 at most, 1 MiB of text in all. */
            files: components["schemas"]["FileAsk"][];
        };
        /** `POST /verb/plugins/<id>/check`'s answer: nothing is stored. */
        PluginChecked: {
            /** Whether a write of these files would pass its check. */
            ok: boolean;
            /** The check's lines and diagnostics. */
            report: components["schemas"]["PluginReport"];
        };
        /**
         * What you consent to before a plugin shipped with this build runs from
         * boot: `plugins/enable` sends `digest` back, by hand in Taji's own window.
         */
        PluginConsent: {
            /** Binds `lines` with its manifest's sha256: what `plugins/enable` sends back. */
            digest: string;
            /** One sentence per grant, as an install's consent shows them. */
            lines: string[];
        };
        /**
         * What a plugin's detail view says and shows of it, as its manifest's
         * `[details]` says.
         */
        PluginDetails: {
            /** Its screenshots; none on a plugin that is not seated or has no package directory. */
            shots: components["schemas"]["PluginShot"][];
            /** Its description in plain text, never markup, paragraphs split on blank lines. */
            text: string;
        };
        /** One finding of a checker. */
        PluginDiagnostic: {
            /** From 1; 0 for a `files` finding. */
            column: number;
            /** Its path among the author's files. */
            file: string;
            /** From 1; 0 for a `files` finding, which names the file alone. */
            line: number;
            /** The checker's sentence. */
            message: string;
            /** The checker's own name for it: ruff's code (`F401`), ty's rule (`import-not-found`), tsc's (`TS2322`), Biome's (`lint/correctness/noSelfAssign`); a pane's transform's `transform` (a syntax error), or `files` (a source not flat in `ui/`, or two that are one module). */
            rule: string;
        };
        /** Replacements in a written plugin's head, written as its next version. */
        PluginEdit: {
            /** The head the caller read. */
            base: number;
            /** Applied in order, each to its file as the ones before it left it; all or none. */
            edits: components["schemas"]["PluginReplacement"][];
            /** What this version changes, kept with it: 1 KiB at most. */
            note: string;
        };
        /**
         * A plugin to enable, and for one shipped with this build that waits for
         * your consent, the `digest` its row's `consent` carries.
         */
        PluginEnable: {
            /** Its row's `consent.digest`, your consent to its lines; absent for any other plugin. */
            digest: (string | null);
            /** The plugin's id, as `GET /read/plugins` rows it. */
            id: string;
        };
        /** One fault. */
        PluginFault: {
            /** When Taji saw it, Unix seconds. */
            at_utc: number;
            /** The throw's column, from 1; `null` for any other fault. */
            column: (number | null);
            kind: components["schemas"]["PluginFaultKind"];
            /** The throw's line, from 1; `null` for any other fault. */
            line: (number | null);
            /** What happened, in words; where the plugin's own, 200 characters at most. */
            message: string;
            /** The read a throw was of; `null` for any other fault, or a throw of no read. */
            read: (components["schemas"]["PluginRead"] | null);
            /** The written version whose process it was; `null` for a plugin no written record holds. */
            version: (number | null);
            /** The file a throw names, or the product a refused row is of, 200 characters at most; `null` for a fault of the process. */
            where: (string | null);
        };
        /** What a fault is. */
        PluginFaultKind: ("throw" | "exit" | "ceiling" | "start" | "network" | "rows" | "stale" | "off");
        /** A key a plugin adds to a core node. */
        PluginField: {
            /** What it holds, as its manifest says. */
            description: string;
            /** The key inside it. */
            key: string;
            /** The core node: `""` the root, `desk/{desk}` a Desk's summary. */
            node: string;
        };
        /** `GET /read/plugins/<id>/<n>/files`: one version's files. */
        PluginFiles: {
            /** The author's files, by path. */
            files: components["schemas"]["File"][];
            /** The lock the kernel resolved for them, `requirements.lock` where they run on Python, else `bun.lock`; `null` for none. */
            lock: (components["schemas"]["File"] | null);
        };
        /** `GET /read/plugins/<id>/health`. */
        PluginHealth: {
            /** One row per program the plugin runs: `main`, its own process, which a compiled-in plugin has none of; `window`, its pane in Taji's window, for a plugin your agent wrote whose seated version declares one; `sidecar:<name>`, each of its `[[sidecars]]` rows; `child:<k>`, 16 of the children its process asked for since Taji started: each still running, then the newest that ended; `strategy:<desk>/<name>`, each strategy of its that Taji started as an armed child, from its first start: an `exit` fault as it restarts, a `start` fault where it could not start (its program changed, or its sandbox), and an `off` fault, its sentence saying what starts it again, at its fifth exit in 10 minutes. */
            processes: components["schemas"]["PluginProcess"][];
            /** Each of its products, by its `<id>.<name>`: the products of the version seated, and any other a version served rows of since Taji started; a plugin with no process of its own counts none. */
            rows: { [key: string]: components["schemas"]["PluginRows"] };
            state: components["schemas"]["PluginHealthState"];
        };
        /** What the plugin is doing now. */
        PluginHealthState: ("off" | "starting" | "live" | "waiting" | "fault");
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
            /** It reads its product folded onto the chart's bars in any slot, as a `main` layer does; `taji.stats` always. */
            bars?: boolean;
            /** Its rows lie past now, so the chart reads it to the view's right edge. */
            future?: boolean;
            /** A `foot` layer's strip, in CSS px, 12 to 240. */
            height?: (number | null);
            /** The layer's full word, `<plugin id>.<word>`. */
            id: string;
            /** Its name in the chart's layer list, 1 to 40 characters. */
            label: string;
            /** A `taji.marks` layer's marks, 1 to 8, every position a column of its product. */
            marks?: components["schemas"]["LayerMark"][];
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
                /**
                 * What it says to a person: `Ready: bars from Yahoo`, or
                 * `Needs order book on equities: link Schwab or turn on Alpaca`. A
                 * written plugin's product leads with its seated `<id>@N`
                 * (`mine@2: Ready: bars from Yahoo`), and reads `mine@2: checking` while
                 * a write of its id checks, and `mine@2: waiting for you to type its key`
                 * (or `to sign in`) while its `[sign_in]` is unlinked.
                 */
                sentence: string;
                /**
                 * The same in a list's few words: `Ready · Yahoo Finance`,
                 * `Needs a source · Alpaca, Databento +2` or `Not available`; a written
                 * plugin's product checking or waiting for you, its `sentence`.
                 */
                short: string;
            }[];
            /** A stock renderer of the product's shape (`taji.marks` drawing its `marks`), or `ui/<name>.js`. */
            renderer: string;
            /** `ui/<name>.wgsl`. */
            shader?: (string | null);
            /** Where it draws. */
            slot: components["schemas"]["LayerSlot"];
            /** Whether some source reads its product `live`: false, a history-only product, whose stream the hub refuses. */
            streams: boolean;
            /** Its settings, held to a product word's rules. */
            style?: components["schemas"]["Word"][];
        };
        /** What opting a plugin in to trade live would bind, as the kernel measured it. */
        PluginLive: {
            /** sha256 over `lines`, one per line: what a set posts. */
            digest: string;
            /** The kernel's words for the opt-in, in order. */
            lines: string[];
            /** Whether it is opted in now; `null` while Taji's vault is locked. */
            live: (boolean | null);
            /** Its id. */
            plugin: string;
            /** Its installed record's publisher. */
            publisher: string;
            /** What a set would meet now, in its order. */
            refusals: components["schemas"]["StrategyFormRefusal"][];
            /** Its installed record's sha256: an update, or another publisher's package, ends the opt-in. */
            sha256: string;
            /** Its installed record's version. */
            version: string;
        };
        /** A plugin's live opt-in after a set or a clear. */
        PluginLiveChanged: {
            /** The plugin's id. */
            id: string;
            /** Whether it is opted in now; `null` while Taji's vault is locked, its clear then held until the unlock. */
            live: (boolean | null);
        };
        /** The body of `plugins/live`. */
        PluginLiveSet: {
            /** The `digest` of the live form you read; needed where `on` is `true`. */
            digest: (string | null);
            /** The plugin's id. */
            id: string;
            /** `true` opts it in, by hand in Taji's own window alone; `false` turns its opt-in off. */
            on: boolean;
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
            /** Whether the left bar opens it as a page, as it opens Taji's own views; absent where it is not. */
            page?: boolean;
            /** The JSON Schema of the props its panes hold; `null` for a kind that holds none. */
            props: (components["schemas"]["Schema"] | null);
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
                /**
                 * What it says to a person: `Ready: bars from Yahoo`, or
                 * `Needs order book on equities: link Schwab or turn on Alpaca`. A
                 * written plugin's product leads with its seated `<id>@N`
                 * (`mine@2: Ready: bars from Yahoo`), and reads `mine@2: checking` while
                 * a write of its id checks, and `mine@2: waiting for you to type its key`
                 * (or `to sign in`) while its `[sign_in]` is unlinked.
                 */
                sentence: string;
                /**
                 * The same in a list's few words: `Ready · Yahoo Finance`,
                 * `Needs a source · Alpaca, Databento +2` or `Not available`; a written
                 * plugin's product checking or waiting for you, its `sentence`.
                 */
                short: string;
            }[];
        };
        /** A pane kind whose window half is compiled in. */
        PluginPaneKind: {
            /** `<id>.<word>`, which `layout/add_pane` takes as `kind`. */
            kind: string;
            /** The text the window shows for it. */
            label: string;
            /** The JSON Schema of the props its panes hold; `null` for a kind that holds none. */
            props: (components["schemas"]["Schema"] | null);
        };
        /** A plugin's pane, less `props`. */
        PluginPaneSummary: {
            /** Its icon's `GET /plugin/<id>/ui/<file>` path; `null` for none, and on an offer. */
            icon: (string | null);
            /** `<id>.<word>`. */
            kind: string;
            /** The text the window shows for it. */
            label: string;
            /** Whether the left bar opens it as a page, as it opens Taji's own views; absent where it is not. */
            page?: boolean;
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
                /**
                 * What it says to a person: `Ready: bars from Yahoo`, or
                 * `Needs order book on equities: link Schwab or turn on Alpaca`. A
                 * written plugin's product leads with its seated `<id>@N`
                 * (`mine@2: Ready: bars from Yahoo`), and reads `mine@2: checking` while
                 * a write of its id checks, and `mine@2: waiting for you to type its key`
                 * (or `to sign in`) while its `[sign_in]` is unlinked.
                 */
                sentence: string;
                /**
                 * The same in a list's few words: `Ready · Yahoo Finance`,
                 * `Needs a source · Alpaca, Databento +2` or `Not available`; a written
                 * plugin's product checking or waiting for you, its `sentence`.
                 */
                short: string;
            }[];
        };
        /** One program of the plugin. */
        PluginProcess: {
            /** The newest 32, oldest first. */
            faults: components["schemas"]["PluginFault"][];
            /** The newest 50 lines of its log, its stderr's and Taji's about it, oldest first, each cut at 1,024 bytes; `null` but to the `local` and `sheet` tokens, save a written plugin's `main`, served to every token; `window`'s is always empty (a process plugin's sidecar's, or a child's, holds its stdout's too; a compiled-in plugin's sidecar's stdout goes to its plugin). */
            log_tail: (string[] | null);
            /** `main`, the plugin's own process; `window`, its written pane in Taji's window; `sidecar:<name>`, a `[[sidecars]]` row's; `child:<k>`, a child its process asked for; `strategy:<desk>/<name>`, an armed child of its strategy. */
            name: string;
        };
        /** A data product a process plugin adds, read as `GET /get/<id>.<name>`. */
        PluginProduct: {
            /** The columns of its rows. */
            columns: components["schemas"]["ColumnDecl"][];
            /** What its rows hold, as its manifest says. */
            description: string;
            /** The figures a folded read fills (`footprint`); `null` without. */
            figures: (components["schemas"]["FigureSet"] | null);
            /** How its `estimated` columns are computed. */
            model?: string;
            /**
             * The longest span, in seconds, one call of its `history` is asked: a
             * window reads it in pieces of this size, newest first. Absent, whole.
             */
            piece_s?: (number | null);
            /** `<id>.<name>`. */
            product: string;
            /** Present on a feature product: what one row is. */
            shape?: components["schemas"]["ProductShape"];
            /** The spans its sources read it at. */
            spans: string[];
            /** The query words it takes beyond `symbols`, `from`, `to`, `limit`, `provider`. */
            words: components["schemas"]["Word"][];
        };
        /** A read, as `get/<product>` asks it. */
        PluginRead: {
            /** `<id>.<name>`. */
            product: string;
            /** Its words, `symbols` the item asked as `<class>:<key>`, absent for none. */
            words: { [key: string]: string };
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
        /** One replacement of `POST /verb/plugins/<id>/edit`. */
        PluginReplacement: {
            /** The file's path, as `GET /read/plugins/<id>/<n>/files` lists it. */
            file: string;
            /** What replaces it. */
            new: string;
            /** Text that occurs exactly once in the file, as the edits before this one left it. */
            old: string;
        };
        /** What a write's check found, a line a step, and each checker's finding. */
        PluginReport: {
            /** Every finding of a pane's transform, the linter and the type checker, at its place in the author's files. */
            diagnostics: components["schemas"]["PluginDiagnostic"][];
            /** `packages`; once it passed, a pane's `pane`, `lint` and `types`, said together; then, once each passes, the fixture steps a backend runs (`manifest`, `hello`, `rows`, `determinism`, `prefix`, `read`), a source's `manifest` and `hello`, or a pane's with no `[process]`, `manifest`. */
            lines: components["schemas"]["PluginReportLine"][];
        };
        /** One step of a write's check. */
        PluginReportLine: {
            /** What the step made of the files. */
            state: components["schemas"]["PluginReportState"];
            /** Its name: `packages`, `pane`, `lint`, `types`, or a fixture step's. */
            step: string;
            /** What it found; for a failing fixture step, `<why> — <fix>`. */
            text: string;
        };
        /** A step's outcome. */
        PluginReportState: ("ok" | "fail" | "skip");
        /** One product's rows. */
        PluginRows: {
            /** The rows it answered or pushed that its columns held. */
            count: number;
            /** When it last answered or pushed rows its columns held, Unix seconds; `null` for never. */
            last_utc: (number | null);
            /** The rows of each answer or push refused off its columns. */
            rejected: number;
        };
        /** The version of a written plugin to seat. */
        PluginSeat: {
            /** Whether each new head is seated; `true` when absent. */
            follow: boolean;
            /** The version, as `GET /read/plugins/<id>/versions` lists it. */
            version: number;
        };
        /** One screenshot of a plugin. */
        PluginShot: {
            /** What it shows. */
            caption: string;
            /** Its `GET /plugin/<id>/shot/<n>` path, a PNG: no token. */
            src: string;
        };
        /** A helper a plugin declares as a `[[sidecars]]` row. */
        PluginSidecar: {
            /** Whether it runs in the sandbox: a process plugin's always does; a plugin compiled into this build runs its own outside it, as you. */
            confined: boolean;
            /** Its row's `name`. */
            name: string;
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
        PluginSource: ("build" | "dev" | "installed" | "written");
        /**
         * A row of `GET /`'s `plugins`: its plugin row less its `details` and each
         * pane kind's `props`, the JSON Schemas `GET /read/plugins` serves, so the
         * root stays an index the agent can read whole.
         */
        PluginSummary: {
            /** Its manifest's `[card]`; `null` without one. */
            card: (components["schemas"]["PluginCard"] | null);
            /** The paths it claims. */
            claims: string[];
            /** What you consent to, on a plugin shipped with this build that waits for your consent; once seated on it, the consent you gave; `null` on any other. */
            consent: (components["schemas"]["PluginConsent"] | null);
            /** Its own data budget in USD, a decimal string; `"0"` until set. */
            data_budget: string;
            /** Whether it keeps records for each Desk. */
            desk_records: boolean;
            /** Read per request. */
            enabled: boolean;
            /** Each key it adds to a core node. */
            fields: components["schemas"]["PluginField"][];
            /** Whether its data costs nothing. */
            free: boolean;
            /** Its manifest's id. */
            id: string;
            /** The names of its indicators. */
            indicators: string[];
            kind: components["schemas"]["PluginKind"];
            /** Its `[[ui.layers]]`. */
            layers: components["schemas"]["PluginLayer"][];
            /** Its plugin row's `live`, read off that row alone. */
            live: (boolean | null);
            mark: (components["schemas"]["PluginMark"] | null);
            /** Its manifest's name. */
            name: string;
            /** The paths of its nodes. */
            nodes: string[];
            /** Whether it may raise notices. */
            notices: boolean;
            /** Its plugin row's `orders`. */
            orders: boolean;
            /** Its compiled-in `[[ui.panes]]`. */
            panes: components["schemas"]["PaneKindSummary"][];
            /** Its own data products. */
            products: components["schemas"]["PluginProduct"][];
            /** Who published it, on an installed one. */
            publisher?: string;
            /** Why it is not enabled; `null` while it is. */
            reason: (string | null);
            /** Its plugin row's `relaunch`. */
            relaunch: (boolean | null);
            /** The sandbox its process runs in, on a process plugin. */
            sandbox?: string;
            /** Its `[[sidecars]]` rows. */
            sidecars: components["schemas"]["PluginSidecar"][];
            /** Its skill fragments. */
            skill: string[];
            source: components["schemas"]["PluginSource"];
            /** What every pull naming it cost, in USD, a decimal string. */
            spent_usd: string;
            /** Its vendor's terms, where its manifest states them. */
            terms?: string;
            /** Present where its manifest declares `[ui]`. */
            ui?: components["schemas"]["PluginUiSummary"];
            verbs: components["schemas"]["PluginVerb"][];
            /** Its manifest's version. */
            version: string;
            /** Its versions, on a written one; `null` on any other. */
            written: (components["schemas"]["PluginWrittenRow"] | null);
        };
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
            /** Its `[ui] trades`: its frames read every account's trading state, stage orders in the ticket and ask to place them, each place parked for approval. */
            trades: boolean;
        };
        /** A plugin's window half, less each pane's `props`. */
        PluginUiSummary: {
            /** Its document's path. */
            frame: string;
            /** Rows in a host menu. */
            items: components["schemas"]["UiItem"][];
            /** Its manifest's name. */
            name: string;
            /** Its `[[ui.panes]]`. */
            panes: components["schemas"]["PluginPaneSummary"][];
            /** The products its frames may get and stream: its own, then its `[grants] reads`. */
            reads: string[];
            /** Its `[ui] trades`: its frames read every account's trading state, stage orders in the ticket and ask to place them, each place parked for approval. */
            trades: boolean;
        };
        /** `GET /read/plugins/<id>/upstream`: the Taji pane a written plugin was forked from, and what changed in it since. */
        PluginUpstream: {
            /** Each file, by path, whose text in the version the fork was taken from differs from the pane's now, its id filled; empty while not `diverged`. */
            changed: components["schemas"]["UpstreamChange"][];
            /** Whether `from` is not `now`: Taji's pane changed since. */
            diverged: boolean;
            /** The pane's version the fork was taken from, `<id>@<12 hex>`. */
            from: string;
            /** The pane's core kind, `chain`. */
            id: string;
            /** The pane's version in this Taji, `<id>@<12 hex>`. */
            now: string;
            /** Its title, `Option chain`. */
            title: string;
        };
        /** The Taji pane a written plugin was forked from, as its newest version taken from it recorded it. */
        PluginUpstreamRow: {
            /** Whether `from` is not `now`: Taji's pane changed since. */
            diverged: boolean;
            /** The pane's version the fork was taken from, `<id>@<12 hex>`. */
            from: string;
            /** The pane's core kind, `chain`. */
            id: string;
            /** The pane's version in this Taji, `<id>@<12 hex>`. */
            now: string;
            /** Its title, `Option chain`. */
            title: string;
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
        /** One version of a written plugin. */
        PluginVersion: {
            /** When it was stored. */
            at_utc: number;
            /** Kernel-written sentences naming each expected-answer case this version changed or dropped against the previous stored version; empty for the first version or when none did. */
            expected_changed: string[];
            /** The written plugin version, `<other>@<n>`, its `write {from}` took its files from; `null` for any other write. */
            from: (string | null);
            /** Its manifest's `[grants.net] hosts` and `[sign_in] hosts`, sorted, each once. */
            hosts: string[];
            /** The note its write carried. */
            note: string;
            /** Hex SHA-256 over each of the author's files' path, length and bytes in path order; the kernel's lock is not in it. */
            sha256: string;
            /** Its number, from 1. */
            version: number;
        };
        /** `GET /read/plugins/<id>/versions`: a written plugin's versions. */
        PluginVersions: {
            /** Whether each new head is seated. */
            follow: boolean;
            /** The newest version; `null` for none. */
            head: (number | null);
            /** The version seated; `null` for none. */
            seated: (number | null);
            /** Each version, oldest first. */
            versions: components["schemas"]["PluginVersion"][];
        };
        /** A written plugin's next version. */
        PluginWrite: {
            /** The head the caller read, `null` for a new id. */
            base?: (number | null);
            /** The plugin's files, `taji-plugin.toml` among them: 96 at most, 1 MiB of text in all. */
            files: components["schemas"]["FileAsk"][];
            /** `<other id>` or `<other id>@<n>`, a written plugin whose files (its head's, or version `n`'s) this write starts from, each of `files` in place of the one its path names, with `base: null`; or a forkable Taji pane's kind (`chain`), whose files it starts from as that, or, with `base` the head of a fork of it, re-bases it, `files` the whole version. `taji-plugin.toml`'s `id` must read this plugin's. `null` when absent. */
            from?: (string | null);
            /** What this version changes, kept with it: 1 KiB at most. */
            note: string;
        };
        /** `POST /verb/plugins/<id>/write`'s answer. */
        PluginWritten: {
            /** Those of `hosts` the version that last started did not reach; empty where none did, or where this write starts nothing (the plugin pins another or is disabled). */
            added: string[];
            /** Kernel-written sentences naming each expected-answer case this write changed or dropped against the head it built on; empty when none did, on a new plugin, or on identical files. */
            expected_changed: string[];
            /** Its manifest's `[grants.net] hosts` and `[sign_in] hosts`, sorted, each once. */
            hosts: string[];
            /** `<id>@<version>`. */
            name: string;
            /** The check the files passed; `null` where they were the head's, which store nothing and are not checked again. */
            report: (components["schemas"]["PluginReport"] | null);
            /** `version` where it serves; `null` where the plugin pins another or is disabled. */
            seated: (number | null);
            /** The version stored; the head's where the files were the head's. */
            version: number;
        };
        /** A written plugin's versions as its row lists them. */
        PluginWrittenRow: {
            /** Those of `hosts` the version that last started before it did not reach, until the next seat; empty where none had started, or where its seat started nothing. */
            added: string[];
            /** Whether each new head is seated. */
            follow: boolean;
            /** The newest version; `null` for none. */
            head: (number | null);
            /** The seated version's `[grants.net] hosts` and `[sign_in] hosts`, sorted, each once; empty with none seated. */
            hosts: string[];
            /** The version seated; `null` for none. */
            seated: (number | null);
            /** The Taji pane it was forked from, on a plugin a `write {from}` started from one; `null` on any other. */
            upstream: (components["schemas"]["PluginUpstreamRow"] | null);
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
            /** When `mark` is as of, an ISO 8601 UTC time: a closed bar's end, a forming bar's start, the store's newest bar with no live feed, or the print, venue read or quote that priced it. `null` with no mark. */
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
            /** A held non-option symbol's newest 1m close off the hub whether or not a pane shows it (on the simulator its last print where that is newer), or a held option's mid off the newest uncrossed tick of its contract's `quotes` stream (the one side quoted, else), while it is not `stale`; else the venue's current price off its last position read; else a held option's mid off the refresh pass's quote; else that stale close. Never a fill's price; `null` where nothing priced it. */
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
            /** Every stop over it: each working stop or stop-limit on the closing side, ours or one the venue works that Taji did not place, each stop leg of a bracket of ours whose entry filled and whose exits the venue holds or of an OCO of ours the venue works, and each stop level Taji holds itself. */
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
            /** The sender's Unix millisecond past which the act is not sent: reaching the kernel later, 409 `expired`, `expired at <hh:mm:ss>, arrived <n> s late; nothing was sent`; passing while the act waits on an order already going out, before it has cancelled or sent one, 409 `expired`, `expired at <hh:mm:ss>, waiting on what was out on <symbol>; nothing was sent`. An act held for approval is judged as it arrives alone, so it is sent when approved, however late. */
            expires_ms: (number | null);
            /** The live-intent rule, per order: `true` acts on a live account, 409 `not_live` on a paper or sim one; absent or `null` is `false`, 409 `live_intent` on a live one. */
            live: (boolean | null);
            /** `true`: the user was shown no confirmation (One-click trading), refused 409 `one_click_off` while the setting is off; absent or `false` a confirmed send. */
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
         * Long or short position — `entry` is a `time_price` anchor, `end` a
         * `time_only` one (the box's right edge).
         */
        PositionV1: {
            /** The box's right edge, as a time-only anchor (`{"kind":"time_only","time":<utc_seconds>}`), later than `entry`'s time. */
            end: components["schemas"]["Anchor"];
            /** The box's left edge and the entry price, as a time/price anchor (`{"kind":"time_price","time":<utc_seconds>,"price":<price>}`). */
            entry: components["schemas"]["Anchor"];
            /** `long` or `short`; fixed once drawn. */
            side: components["schemas"]["PositionSide"];
            /** The stop price, as the symbol is quoted: below the entry for a long, above it for a short. */
            stop: number;
            /** The target price, as the symbol is quoted: above the entry for a long, below it for a short. */
            target: number;
        };
        /**
         * How a rule compares the watched value with its threshold: `Lt` below,
         * `Lte` at or below, `Gt` above, `Gte` at or above.
         */
        Predicate: ("Lt" | "Lte" | "Gt" | "Gte");
        /** The standing answer to "which account, which provider", as `link/prefer` writes it. */
        Prefer: {
            /** Every instrument class and the user's order of sources for its data, each a provider's word or a handle; `[]` leaves it to the hub's rule. */
            data: { [key: string]: string[] };
            /** Each orderable class and its account: `intelligent` (the router's rule) or a handle off `link.accounts`. */
            orders: { [key: string]: string };
            /** Each data product (`news`, `bars`) the user ordered sources for, in every class, ahead of `data`'s list for the class; one with no list is absent, and the field with none. */
            products?: { [key: string]: string[] };
            routing: components["schemas"]["Routing"];
        };
        /**
         * The standing per-class answer to "which account, which provider", or
         * whether the router may choose at all.
         */
        Preference: {
            /** A class word, that half's (`orders` has no `index`); read for every `kind` but `routing`. `data` takes this or `product`, exactly one. */
            class: (string | null);
            /** `orders`, `data` or `routing`; any other is 409 `kind`. */
            kind: string;
            /** For `data` alone: a data product's word (`news`, `bars`), the list then its order in every class, ahead of the class's. */
            product: (string | null);
            /** What the class, the product or the router is set to. */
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
         * One preview: the venue's estimate, and Taji's — the fill the simulator's
         * rule reads, the spread's net and natural (what crosses it), its payoff at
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
            /** How the rule the simulator fills by reads the order on the newest closed 1m bar as if placed at its open (the store's, else the bars `get/bars` would answer); `null` for an OCO, where no provider answers bars or where a spread's `net` has no `ts`, a fact beside the venue's and never a refusal. */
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
            /** The venue's lines verbatim, then Taji's sentences (`multiplier unstated by <provider>: no payoff`, and where `fill` is `null` but for an OCO, `Taji cannot say where this would fill: <why>`). */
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
            /** How the rule the simulator fills by reads the order on the newest closed 1m bar as if placed at its open (the store's, else the bars `get/bars` would answer); `null` for an OCO, where no provider answers bars or where a spread's `net` has no `ts`, a fact beside the venue's and never a refusal. */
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
            /** The venue's lines verbatim, then Taji's sentences (`multiplier unstated by <provider>: no payoff`, and where `fill` is `null` but for an OCO, `Taji cannot say where this would fill: <why>`). */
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
        /** A bars dry run's price of one uncovered item. Members in name order. */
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
            /**
             * How many seconds late, as a quote row's `delay_s`; `null` live or where the provider
             * states none.
             */
            delay_s: (number | null);
            /** Whether that feed runs late, so every figure here does, as a quote row's `delayed`. */
            delayed: boolean;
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
             * The price the legs were modelled at: the underlying's last trade, or the
             * one parity implies for an index's option quoted since the index shut, as
             * on `get/chains`; `null` with none.
             */
            spot: (string | null);
            /** The item the legs are on, `<kind>:<text>` (`index:$SPX` for an `SPXW` leg). */
            underlying: string;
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
            /** Chance a short position profits at expiry, off implied volatility: `1 - be_iv`. */
            be_short_iv: (string | null);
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
        ProductCard: {
            /** The served columns drawn, by name, in order. */
            columns: string[];
            /** Its word, `bars` or `<plugin>.<name>`. */
            product: string;
            /** Its query words, `symbols` among them, each as the query string carries it. */
            words: { [key: string]: string };
        };
        /**
         * A product's column, read on the symbol of the alert or the watchlist row
         * that names it. Equal to another that differs in `label` alone.
         */
        ProductColumn: {
            /** A served numeric or bool column. */
            column: string;
            /** The kernel's words for the column, set at add (a sent one is replaced). */
            label?: (string | null);
            /** The product's word: `<plugin>.<product>` or a hub word. */
            name: string;
            /** The product's words, `symbols` aside. */
            words?: { [key: string]: unknown };
        };
        /**
         * A product's column, read on the symbol of the alert or the watchlist row
         * that names it. Equal to another that differs in `label` alone.
         */
        ProductColumnAsk: {
            /** A served numeric or bool column. */
            column: string;
            /** The kernel's words for the column, set at add (a sent one is replaced). */
            label?: (string | null);
            /** The product's word: `<plugin>.<product>` or a hub word. */
            name: string;
            /** The product's words, `symbols` aside. */
            words?: { [key: string]: unknown };
        };
        /** A product read: `GET /get/<product>` with these words. */
        ProductRead: {
            /** Its word, `bars` or `<plugin>.<name>`. */
            product: string;
            /** Its query words, `symbols` among them, each as the query string carries it. */
            words: { [key: string]: string };
        };
        /** A feature product's shape: what one row is and which columns it needs. */
        ProductShape: ("values" | "profile" | "cells" | "marks");
        /** A plugin's own product, <id>.<name> */
        ProductSlot: string;
        /** A profile product's list column drawn as a line against its `price` list. */
        ProfileLine: {
            /** The list column drawn. */
            column: string;
            /** Its word, `<plugin>.<name>`; the latest row holds a `price` list, ascending, beside `column`. */
            product: string;
            /** Its query words, `symbols` among them. */
            words: { [key: string]: string };
        };
        /** A `taji.profile` pane's props: a product's latest row drawn as bars by price. */
        ProfileProps: {
            /** One or two list columns: the first drawn left of the price axis, the second right. */
            columns: string[];
            /** A line over the bars on the price scale, from a profile product's latest row. */
            line: (components["schemas"]["ProfileLine"] | null);
            /** Prices marked on the axis, and a foot, from a second product's latest row. */
            marks: (components["schemas"]["Marks"] | null);
            /** A product whose latest row holds a `price` list, ascending, beside list columns. */
            source: components["schemas"]["ProductRead"];
            /** The head's words; the source product's when unset. */
            title: (string | null);
        };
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
        /** An agent's or a plugin pane's draft's provenance line. */
        Proposal: {
            /** `PROPOSAL · agent`, or `STAGED · <who>'s pane`, `<who>` being `<plugin>@<version>` for a written plugin and `<plugin> <version>` for an installed one. */
            chip: string;
            /** The comparison the agent's stage named (`draft/stage`'s `compare`), kept through edits until one names `side`; `null` with none, and once the kernel no longer keeps it. */
            instruments: (components["schemas"]["StagedCompare"] | null);
            /** Each Desk custom the agent that staged this draft, and each agent that edited it since, had read by then, oldest first, as `GET /read/approvals`' `origin` lists them, each badge as of that stage or edit; `[]` for none. */
            origin: components["schemas"]["Sourced"][];
            /** The plugin whose pane staged this draft; `null` for the agent's. */
            pane: (components["schemas"]["PaneRef"] | null);
            /** The reason the agent gave; empty for a pane. */
            rationale: string;
            /** The fixed line shown under the draft, not paraphrased: the agent's, or `<who>'s pane staged this; sending is yours.` */
            verbatim: string;
        };
        /** What `layout/set_props` answers: the layout, and what the view it wrote lacks. */
        PropsSet: {
            /** The path of the node the verb acted on. */
            node: string;
            /** The `/ws/live` number of the last frame the verb sent, absent where it sent none: a frame at or past it covers the change. */
            seq?: number;
            /** Each part with no data of the `taji.view` it wrote; empty where every part has its data, and for another kind. */
            short: components["schemas"]["ShortPart"][];
        };
        /** A pane's props for `layout/set_props`: exactly one of `props` and `edits`. */
        PropsSetting: {
            /** A JSON Patch (RFC 6902) of the props it holds, a `path` from their root (`/params/days/default`), every edit or none; what it makes is held to the same schema. */
            edits: (components["schemas"]["PatchOperation"][] | null);
            /** A pane of the active layout, or an answer. */
            pane: number;
            /** The props whole, replacing the ones it holds; held to the pane kind's `props` schema, as `GET /read/plugins` lists it. */
            props: unknown;
        };
        /** How an unfilled bracket's second leg rests, in the words a surface may say: `unverified` is nobody asked, `supervised` a measured refusal. */
        Protection: ("native_pair" | "resting_only" | "supervised" | "unverified");
        /**
         * What a venue holds of a protective order, per asset class: native
         * brackets, how many pairs per position, and whether one leg's fill cancels
         * the other at the venue. Declared, never probed.
         */
        ProtectionCapability: {
            /**
             * Native protective pairs per position; a FLOOR where the ceiling is
             * unverified — under-declaring supervises more, the safe direction.
             * Read for POSITION-anchored plans only: an Order-anchored plan's pairs are
             * per entry order, one each, so there is no per-position ceiling to
             * exhaust.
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
        /** `POST /verb/plugins/<id>/provisional`'s answer. */
        ProvisionalPane: {
            /** Its pane's kind, `<id>.pane`, which `add_pane {provisional: true}` opens. */
            kind: string;
            /** The answer it opened as on `desk`; `[]` with no `desk`. */
            pane_ids: number[];
            /** `packages` where it declares any, then `pane`. */
            report: components["schemas"]["PluginReport"];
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
        /** The spread quoted at an event's entry: a round trip's cost at half each way. */
        QuotedSpread: {
            /**
             * Ask less bid, in price units on the study's split-adjusted bars'
             * basis; absent where the symbol's splits were not read.
             */
            points?: (number | null);
            /** `points` ÷ the quote's mid: a fraction. */
            ret: number;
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
        /** A `rank` step's body. */
        RankSpec: {
            /** The score column's name; `score` when unset. */
            as: (string | null);
            /** The table step ranked, by its `as`. */
            of: string;
            /**
             * Each column's weight; a negative one ranks low values as good. Each
             * percentile is among the rows the table kept, those its `where` passed.
             */
            weights: { [key: string]: number };
        };
        /**
         * Events a ranked table picks: its `top` rows `each` period, one period a
         * group however many symbols it spans.
         */
        Ranked: {
            each: components["schemas"]["Each"];
            /** A ranked table on this desk, by id: its spec and rank are replayed. */
            rank: string;
            /** The bars' interval word; `D` when unset. */
            timeframe: (string | null);
            /** How many of the highest scores are events each period; a null score is none. */
            top: number;
        };
        /**
         * Events a ranked table picks: its `top` rows `each` period, one period a
         * group however many symbols it spans.
         */
        RankedAsk: {
            each: components["schemas"]["Each"];
            /** A ranked table on this desk, by id: its spec and rank are replayed. */
            rank: string;
            /** The bars' interval word; `D` when unset. */
            timeframe: (string | null);
            /** How many of the highest scores are events each period; a null score is none. */
            top: number;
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
        /** How far a running table has read. */
        Reading: {
            /** Symbols read so far. */
            done: number;
            /** Symbols in its universe. */
            of: number;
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
        /** A method as data: its params, its steps run in order, and its card's layout. */
        Recipe: {
            /**
             * The view's layout; its `layers`, each `{definition, params}`, are
             * leased on the desk's focused chart, and a `lead` of `each_event` runs
             * each study, and plants each on a Desk built from it, with `each_event`.
             */
            card: unknown;
            /** Each param by name; one with no default the run must give. */
            params: { [key: string]: components["schemas"]["ParamAsk"] };
            /** Run in order: each `{read: …}`, `{study: …}`, `{table: …}` or `{rank: …}`. */
            steps: components["schemas"]["RecipeStepAsk"][];
        };
        /** A custom indicator, carried as its source. */
        RecipeCustom: {
            /** The bare name a binding or an operand takes it by. */
            name: string;
            /** Its Rust source. */
            source: string;
        };
        /** A custom indicator, carried as its source. */
        RecipeCustomAsk: {
            /** The bare name a binding or an operand takes it by. */
            name: string;
            /** Its Rust source. */
            source: string;
        };
        /** A desk as one document. */
        RecipeDesk: {
            /** The layout shown, an index of `layouts`. */
            active: number;
            /** Each as `watches/add` takes it; an indicator operand names a custom bare. */
            alerts: components["schemas"]["AlertSpec"][];
            customs: components["schemas"]["RecipeCustom"][];
            /** At least one, in strip order. */
            layouts: components["schemas"]["RecipeLayout"][];
            /** The trader's own playbooks, saved on the desk. */
            playbooks: components["schemas"]["Written"][];
            /**
             * Each `{table: …}`, `{rank: …}` or `{study: …}` step, as `playbooks/run`
             * takes it; each table and study with a unique `as`. A playbook's
             * `## Desk` with none takes the playbook's own steps.
             */
            tools: components["schemas"]["RecipeStep"][];
            /** The active watchlist's rows. */
            watchlist: components["schemas"]["Listed"][];
            watchlists: components["schemas"]["Watchlists"];
        };
        /** A desk as one document. */
        RecipeDeskAsk: {
            /** The layout shown, an index of `layouts`. */
            active: number;
            /** Each as `watches/add` takes it; an indicator operand names a custom bare. */
            alerts: components["schemas"]["AlertSpecAsk"][];
            customs: components["schemas"]["RecipeCustomAsk"][];
            /** At least one, in strip order. */
            layouts: components["schemas"]["RecipeLayoutAsk"][];
            /** The trader's own playbooks, saved on the desk. */
            playbooks: components["schemas"]["WrittenAsk"][];
            /**
             * Each `{table: …}`, `{rank: …}` or `{study: …}` step, as `playbooks/run`
             * takes it; each table and study with a unique `as`. A playbook's
             * `## Desk` with none takes the playbook's own steps.
             */
            tools: components["schemas"]["RecipeStepAsk"][];
            /** The active watchlist's rows. */
            watchlist: components["schemas"]["ListedAsk"][];
            watchlists: components["schemas"]["WatchlistsAsk"];
        };
        /** An indicator or layer bound on a chart. */
        RecipeIndicator: {
            /** A built-in's or a plugin's id, or a custom's bare name. */
            definition: string;
            /** Its settings; absent ones take the definition's defaults. */
            params: { [key: string]: unknown };
            /** Drawn; `true` unless stated. */
            visible: boolean;
        };
        /** An indicator or layer bound on a chart. */
        RecipeIndicatorAsk: {
            /** A built-in's or a plugin's id, or a custom's bare name. */
            definition: string;
            /** Its settings; absent ones take the definition's defaults. */
            params: { [key: string]: unknown };
            /** Drawn; `true` unless stated. */
            visible: boolean;
        };
        /**
         * One line of the requirements sheet: an item of a checked recipe and
         * whether what it reads is linked.
         */
        RecipeItem: {
            /**
             * A pane's kind, a binding's definition, a tool's `as`, an alert's
             * symbol, a column's product or table, a custom's name, a playbook's id.
             */
            id: string;
            kind: components["schemas"]["ItemKind"];
            /** Each need it comes to, on the class it is judged on. */
            needs: components["schemas"]["NeedPlan"][];
            /**
             * Where it sits in the recipe: `layouts[0].pane[2]`, `….indicators[1]`,
             * `….root.children[0]` (a `taji.view`'s node, of kind `pane`),
             * `tools.t`, `alerts[0]`, `watchlist.columns[1]`, `customs.<name>`,
             * `playbooks.<id>`.
             */
            path: string;
            /**
             * What it says to a person: `Ready: bars from Yahoo`,
             * `Needs order book on equities: link Schwab`, `Not built: no pane acme.flow`.
             */
            sentence: string;
            state: components["schemas"]["State"];
            /** The word the sheet shows. */
            title: string;
        };
        /** One named layout. */
        RecipeLayout: {
            /** Its name on the strip. */
            name: string;
            sync: components["schemas"]["Sync"];
            /** `null` for an empty canvas. */
            tree: (components["schemas"]["RecipeNode"] | null);
        };
        /** One named layout. */
        RecipeLayoutAsk: {
            /** Its name on the strip. */
            name: string;
            sync: components["schemas"]["SyncAsk"];
            /** `null` for an empty canvas. */
            tree?: (components["schemas"]["RecipeNodeAsk"] | null);
        };
        /** A layout's tree: a split of two, or a stack of tabs. */
        RecipeNode: ({
            split: {
                a: components["schemas"]["RecipeNode"];
                /** The boundary's canvas line along `dir`, of the 24. */
                at: number;
                b: components["schemas"]["RecipeNode"];
                /** `row`: `a` left of `b`; `col`: `a` above `b`. */
                dir: components["schemas"]["Dir"];
            };
        } | {
            stack: {
                /** The tab drawn, an index of `panes`. */
                active: number;
                /** The tabs, in tab order. */
                panes: components["schemas"]["RecipePane"][];
            };
        });
        /** A layout's tree: a split of two, or a stack of tabs. */
        RecipeNodeAsk: ({
            split: {
                a: components["schemas"]["RecipeNodeAsk"];
                /** The boundary's canvas line along `dir`, of the 24. */
                at: number;
                b: components["schemas"]["RecipeNodeAsk"];
                /** `row`: `a` left of `b`; `col`: `a` above `b`. */
                dir: components["schemas"]["Dir"];
            };
        } | {
            stack: {
                /** The tab drawn, an index of `panes`. */
                active: number;
                /** The tabs, in tab order. */
                panes: components["schemas"]["RecipePaneAsk"][];
            };
        });
        /** One pane, inline in its stack. */
        RecipePane: {
            /** The tool the user had this pane in, as they know it: `Thinkorswim`. 1 to 40 characters, not blank; the pane's head names it. */
            from: (string | null);
            /** A chart's indicators and layers, in z order. */
            indicators: components["schemas"]["RecipeIndicator"][];
            /** A core kind, or `<plugin>.<word>`. */
            kind: components["schemas"]["PaneKindRecord"];
            /** The link group. */
            link: (components["schemas"]["SyncGroup"] | null);
            /** The kind's props; a `taji.table`'s and a `taji.card`'s name tools by `as`. */
            props: unknown;
            /** A chart's item, `kind:key`; absent, the active chart's. */
            symbol: (string | null);
            /** A chart's interval; absent, the active chart's. */
            timeframe: (string | null);
        };
        /** One pane, inline in its stack. */
        RecipePaneAsk: {
            /** The tool the user had this pane in, as they know it: `Thinkorswim`. 1 to 40 characters, not blank; the pane's head names it. */
            from: (string | null);
            /** A chart's indicators and layers, in z order. */
            indicators: components["schemas"]["RecipeIndicatorAsk"][];
            /** A core kind, or `<plugin>.<word>`. */
            kind: components["schemas"]["PaneKindRecord"];
            /** The link group. */
            link: (components["schemas"]["SyncGroup"] | null);
            /** The kind's props; a `taji.table`'s and a `taji.card`'s name tools by `as`. */
            props: unknown;
            /** A chart's item, `kind:key`; absent, the active chart's. */
            symbol: (string | null);
            /** A chart's interval; absent, the active chart's. */
            timeframe: (string | null);
        };
        /** One step: its kind, and its body, any member of which may be `$<name>`. */
        RecipeStep: ({
            read: unknown;
        } | {
            study: unknown;
        } | {
            table: unknown;
        } | {
            rank: unknown;
        });
        /** One step: its kind, and its body, any member of which may be `$<name>`. */
        RecipeStepAsk: ({
            read: unknown;
        } | {
            study: unknown;
        } | {
            table: unknown;
        } | {
            rank: unknown;
        });
        /** The recording `ui/snapshot` wrote. */
        Recorded: {
            /** The directory it went in. */
            dir: string;
            /** What it wrote there, relative to `dir`. */
            files: string[];
        };
        /** One thing the recorder keeps. */
        RecordedItem: {
            /** The product's title as the catalog words it. */
            label: string;
            /** `chains`, or the product's word. */
            product: string;
            /** The provider it is held off, `null` where none holds it. */
            provider: (string | null);
            /**
             * Why no provider streams a product, `null` while one does and on a
             * chain, which is read at each close.
             */
            refused: (string | null);
            /** The rows held. */
            rows: number;
            /** The New York date of the first row held, `null` before any. */
            since: (string | null);
            /** The item, `equity:AAPL`. */
            symbol: string;
            /** The product's words as its layer binds them; empty on a chain. */
            words: { [key: string]: string };
        };
        /** Where the app's state is recorded. */
        Recording: {
            /** An absolute path, created if it is not there: the recording goes in it. The client is not in the app's working directory, so a relative path would land somewhere neither named. */
            dir: string;
        };
        /** What the recorder holds, as `GET /read/recorder` answers it. */
        Recordings: {
            /**
             * The bytes the store takes on disk, all it holds and not the recorder's
             * alone; `0` for a store in memory.
             */
            bytes: number;
            /** The bytes of the books and prints the flow store recorded, compressed. */
            flow_bytes: number;
            /**
             * Whether `recorder_off` in the settings stops it; `rows` is what is
             * held all the same.
             */
            off: boolean;
            /**
             * Each chain it reads at a close, one row per provider holding it, then
             * each product it holds a subscription to, then each tape stream (one
             * row per provider holding it, and one for the stream where it is
             * refused or its provider holds no row yet), then each `recorder_tape`
             * entry that is no item.
             */
            rows: components["schemas"]["RecordedItem"][];
            /** The bytes of row text the tape holds, uncompressed. */
            tape_bytes: number;
            /** The days of tape kept. */
            tape_days: number;
            /** The gigabytes of recorded books and prints kept, all symbols. */
            tape_gb: number;
        };
        /**
         * Rectangle — an axis-aligned box spanning two opposite corners. `a` / `b` are
         * `time_price` anchors; the box is the min/max bounds of the two.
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
            /**
             * Why the arm last failed, its sentence or else its refusal word, or why
             * `remote.json` does not read, which keeps it `off`; `null` once it links.
             */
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
        /** JSON Patch 'remove' operation representation */
        RemoveOperation: {
            /**
             * JSON-Pointer value [RFC6901](https://tools.ietf.org/html/rfc6901) that references a location
             * within the target document where the operation is performed.
             */
            path: string;
        };
        /** What a pane drew, as `as=text` answers it. */
        Rendered: {
            /** Whose pane it is, from the frame's grant; `null` for Taji's own. */
            drawn_by: (components["schemas"]["DrawnBy"] | null);
            /** The visible `aria-label`s in document order. */
            labels: string[];
            /** The pane's `innerText`, at most 64 KiB. */
            text: string;
            /** Whether anything was cut. */
            truncated: boolean;
        };
        /** The data provider whose source starts again. */
        Reopening: {
            /** The provider's wire word, as a bars status's `down` names it. */
            provider: string;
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
        /** JSON Patch 'replace' operation representation */
        ReplaceOperation: {
            /**
             * JSON-Pointer value [RFC6901](https://tools.ietf.org/html/rfc6901) that references a location
             * within the target document where the operation is performed.
             */
            path: string;
            /** Value to replace with. */
            value: unknown;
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
            /** When it was written, Unix seconds. */
            at_utc: number;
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
            /** `true`: the user was shown no confirmation (One-click trading), refused 409 `one_click_off` while the setting is off; absent or `false` a confirmed send. */
            one_click: (boolean | null);
            /** The new price. */
            price: (string | number);
            /** Whose leg, absent 0; without `leg` 400 `tranche names a leg's; add leg`. A plan leg's order ignores it. */
            tranche: (number | null);
        };
        /** One change of a request that Undo can take back. */
        RequestPart: {
            /** The desk it is on. */
            desk: string;
            /**
             * A level's price, or a chart's symbol and interval, now; `null` unless
             * it stays and that is what changed.
             */
            now: (string | null);
            /** The pane it is on, or shows on; `null` while none shows it. */
            pane: (number | null);
            state: components["schemas"]["RequestPartState"];
            /**
             * The change in words, `Drew a level at 142.30`; the thing alone while it
             * stays, `Level at 142.30`.
             */
            text: string;
            /** Why it stays; `null` unless `state` is `stays`. */
            why: (components["schemas"]["RequestPartWhy"] | null);
        };
        /** Where a change stands now. */
        RequestPartState: ("ours" | "back" | "stays");
        /** Why a change stays. */
        RequestPartWhy: ("changed" | "drawn" | "alert" | "layout");
        /** One change of a request that Undo leaves alone. */
        RequestStay: {
            /** The change in words: `Alert at 142.30`. */
            text: string;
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
        /** Halted trading resumed. */
        Resuming: {
            /** The account node's `halt_reason` the user was shown; another in force is 409 `moved`. */
            reason: string;
        };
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
         * What `GET /` answers: the Desks and the active one's tree, the window,
         * what is linked, the accounts, the agent and the kernel's version.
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
            /** The active Desk's whole tree, `null` with no Desk. */
            desk: (components["schemas"]["Node"] | null);
            desks: components["schemas"]["Desks"];
            /** What is linked. */
            link: components["schemas"]["Link"];
            /** As `GET /read/plugins` reads it, less its `details` and each pane kind's `props`. */
            plugins: components["schemas"]["PluginSummary"][];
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
             * carries as `x-taji-version`, beside the wire's as `x-taji-api`.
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
            /** Quantity-weighted over the exit side so far; `null` before its first fill or when any part of the side is unpriced. */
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
            /**
             * `null` on a trade opened by a lot older than Taji's record of the
             * account.
             */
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
            /** The input schema: a core `POST`'s JSON body with `$ref`s to `#/components/schemas/<Name>` in `GET /read/openapi`; a plugin verb's; a core data read's typed query words; a plugin product's `{symbols, from, to, limit, provider}` as a core read types them, and its words, each as its manifest declares it (type, bounds, `values`). */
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
        /**
         * One row's all-in estimate for an order: fees both ways plus exit slippage
         * measured off the row's own fills.
         */
        RouteCost: {
            /** `fees` + `slippage.usd`, `fees` alone without slippage; `null` with `fees` null. */
            all_in: (string | null);
            /** The estimate in words. */
            basis: string;
            /** `fee` both ways: again for the exit where the order carries a stop or take; `null` where the fee is not measured. */
            fees: (string | null);
            /** Of the newest `limits` ended limit entries of this class, the share that filled, 0–1; `null` under 20. */
            fill_rate: (string | null);
            /** Stop-triggered fills of this class on this row sampled, the newest 40 at most. */
            fills: number;
            /** Ended limit entries of this class on this row sampled, the newest 40 at most. */
            limits: number;
            /** The row is paper: its fills are a simulator's. */
            paper: boolean;
            /** Mean exit slippage over `fills`; `null` under 20 stop fills, on an order with no stop, or with no point value. */
            slippage: (components["schemas"]["RouteSlippage"] | null);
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
        /** A row's measured exit slippage on one order. */
        RouteSlippage: {
            /** Mean adverse gap between a stop and its fill, in price units. */
            points: string;
            /** For this order's contracts or shares. */
            usd: string;
        };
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
            /** The order's all-in estimate on this row, `null` on a skipped row. */
            cost: (components["schemas"]["RouteCost"] | null);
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
        /** One horizon, scored. */
        Row: {
            /** Every separate period; `n` is this count. */
            all: components["schemas"]["Tally"];
            /** The distinct sessions (UTC days without them) those events entered on. */
            days: number;
            /**
             * With `bins`, the periods' moves in price-unit bins beside the base's;
             * a `path` without them, its returns at the row's horizon in percent bins; `null` otherwise,
             * under the floor, or where `too_narrow` is set.
             */
            distribution?: (components["schemas"]["Distribution"] | null);
            /** The trade the hit implies over `all`'s periods; `null` with no side or none. */
            edge: (components["schemas"]["Edge"] | null);
            /** Events with an outcome at this horizon, before pooling and thinning. */
            events: number;
            /** A rate, or under the floor the cases alone. */
            finding: components["schemas"]["StudyFinding"];
            horizon: components["schemas"]["Horizon"];
            /** Hits in counts, beside the base rate on the same denominator. */
            lead: string;
            /** A `path` study's summary; `null` otherwise. */
            paths: (components["schemas"]["Paths"] | null);
            /** The last `ceil(n / 5)` periods. */
            recent: components["schemas"]["Tally"];
            /** The periods before them. */
            rest: components["schemas"]["Tally"];
            /**
             * The spec's `bins` where the moves would need over 1000 bins of it,
             * so none is drawn; `null` otherwise.
             */
            too_narrow?: (number | null);
            /** The verdict's sentence. */
            verdict: string;
        };
        /** A column of the enclosing `repeat`'s row. */
        RowColumn: {
            /** The served column's name. */
            column: string;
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
        RunState: (("running" | "done" | "failed") | "cancelled");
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
            /** Each plugin's busy item, its plugin's id and `: ` first. */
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
        /** The word `"session"`. */
        SessionWord: "session";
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
            /** The setting's name: one the kernel reads, or the window's own, under `taji.`, `voice.` or `plugin.`. */
            key: string;
            /** What the kernel reads under `key`, any JSON under the window's own; `null` removes the key. */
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
        /** A list not shown: its name and rows. */
        ShelvedListAsk: {
            /** The list's name. */
            name: string;
            rows: components["schemas"]["ListedAsk"][];
        };
        /** A part of a view with no data, as the verb that wrote the view answers it. */
        ShortPart: {
            /** `Needs order book on equities: link Schwab`, `Not built: no product acme.flow`. */
            detail: string;
            /** Its place in the view: `root`, `root.children[1]`, `root.children[1].template`. */
            node_id: string;
            /** `missing_data` or `not_built`, never `ready`. */
            status: components["schemas"]["NodeStatus"];
        };
        /** When a group of the chart's buttons shows. */
        Shown: ("hover" | "always" | "never");
        /** Which way an order or one of a spread's legs trades. */
        Side: ("Buy" | "Sell");
        /** `buy` or `sell`, in any case. */
        SideWord: string;
        /** An agent's sign-in in the browser: its CLI run with no window, which opens its page itself. */
        SignIn: {
            /** Where it stands. */
            state: components["schemas"]["SignInState"];
            /** The sign-in page the CLI printed, once read. */
            url: (string | null);
            /** The CLI's last line when `failed`, else `null`. */
            why: (string | null);
        };
        /** An agent whose sign-in opens in the browser. */
        SignInAsk: {
            /** The agent's id, one `GET /read/agent/adapters` lists with a `sign_in`. */
            agent: string;
        };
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
            /** A venue that signs in as a public client. */
            venue: string;
        };
        /**
         * Where an agent's sign-in in the browser stands: `asked` a start was refused for want of one and none runs; `opening`
         * `agent/sign_in` started the CLI, which opens its page, its URL not yet read; `open` its URL read, which `agent/sign_in`
         * opens again; `landed` the CLI ended signed in, so a start finds the agent connected; `failed` it ended otherwise.
         */
        SignInState: ("asked" | "opening" | "open" | "landed" | "failed");
        /** The option whose kept sign-in is forgotten. */
        SigningOut: {
            /** The option's key, as `link.data.<provider>.options[].key` names it. */
            option: string;
            /** The provider's wire word. */
            provider: string;
        };
        /** A kept card's count since Keep (Evidence7). */
        SinceKept: {
            /** Those that hit. */
            hits: number;
            /** The count in words: a count at any n, never a rate. */
            lead: string;
            /** Separate periods at the first horizon entering after Keep. */
            n: number;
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
        /** A sort on one column. */
        Sort: {
            /** The served column's name. */
            column: string;
            dir: components["schemas"]["SortDir"];
        };
        /** A sort's direction. */
        SortDir: ("asc" | "desc");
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
            /** Whether its live `depth` for the class arrives order by order, the book built by the kernel. */
            by_order: boolean;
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
            /** The live products of the class it serves as a conflated sample of the tape, never scaled to it, by product word: routed after every whole tape; empty where it samples none. */
            sampled: string[];
            /** Whether Taji reads any product of the class off the source (its `reads`), bars or not. */
            serves: boolean;
            /** Why a source whose data is on did not seat (`<provider> is not running: <why>`, the words a read of it is refused 501 in); `null` where it seated or was never asked. */
            unseated: (string | null);
            /** Per product only an option serves for the class, by product word, `with <option label> on`; empty where none. */
            with_option: { [key: string]: string };
        };
        /**
         * A figure a Desk custom, a written plugin or a process plugin computed:
         * which, its badge and the hosts it reaches.
         */
        Sourced: {
            /**
             * Its badge, as `badge?indicator=<name>` serves it; `null` where stored,
             * filled at read, on a written plugin (its pane's badge is the study of
             * any column of the product, which no `badge?` form serves), on an
             * approval's written plugin and on a table's count of its rows, which
             * name no column.
             */
            badge: (components["schemas"]["Badge"] | null);
            /**
             * `Read <name>, written on this desk: `, what a client draws before the
             * badge; `null` where `badge` is, but a written plugin's, `Read <id>@N,
             * written on this machine: `, and a process plugin's, `Read <id>: `.
             */
            lead: (string | null);
            /** The custom's `name@N`, the written plugin's `<id>@N`, or the process plugin's id. */
            name: string;
            origin: components["schemas"]["Origin"];
            /**
             * The written plugin's hosts: `Reaches <h1>, <h2>.`, then `New in
             * <id>@N: <added>.` until its next seat; `null` for a Desk custom and a
             * plugin that reaches no host.
             */
            reach: (string | null);
            /**
             * `lead` and the badge's text, a written plugin's without a badge `lead`
             * and `reach`, a process plugin's `lead` and `computed by <id>, not a
             * Taji study`; `null` where `lead` is.
             */
            said: (string | null);
        };
        /** Each provider that links a record of its own, `null` with none held; any other linked provider is here while its data is switched off or while it declares options. */
        Sources: { [key: string]: (components["schemas"]["LinkedSource"] | null) };
        /** A study's body: the events, what is measured after each, and over what. */
        Spec: {
            /** A recipe's name for the study. */
            as?: (string | null);
            /** Each return less this symbol's over the same bars. */
            benchmark: (string | null);
            /**
             * A bin's width in the symbol's price units: each row's
             * distribution of moves; one symbol only.
             */
            bins?: (number | null);
            /**
             * The variants of this study's lineage counted elsewhere: they divide
             * the bar as if run here. Not beside `revises`: a revision takes its
             * root's.
             */
            carried?: (number | null);
            /**
             * Each row lists every case at any n, with no mean, quantiles or edge:
             * what a playbook whose card leads with `each_event` runs.
             */
            each_event?: boolean;
            events: components["schemas"]["Events"];
            /** The span's start, UTC seconds; every bar held when unset. */
            from_utc: (number | null);
            /**
             * `up`, `down`, `exceeds` or `touches`; `up` when unset. For
             * `excursion` and `path`, the side held: `down` runs in favour as price
             * falls.
             */
            hit: (components["schemas"]["Hit"] | null);
            /**
             * Bars after entry, or `"session"`; `[1, 5, 20]` when unset. A `path`'s
             * is its span's `after`, or `"session"`: scored to its session's close,
             * the path drawn only where its span ends inside that session.
             */
            horizons: (components["schemas"]["Horizons"] | null);
            /** `forward` when unset. */
            measure: (components["schemas"]["Measure"] | null);
            /**
             * The features the counted days most like today are found on; one
             * symbol only.
             */
            near?: components["schemas"]["Feature"][];
            /**
             * Each keeps only the events whose feature at the entry bar is on its
             * side, one unread dropped; the base rate stays every eligible bar.
             */
            only?: components["schemas"]["Only"][];
            /**
             * The study this one varies: every study sharing its lineage counts as
             * a variant, and the verdict's bar is divided by their count. Unset,
             * the newest study on this desk asking the same question over the same
             * symbols: the same playbook, else the same events kind naming the same
             * product, table or trigger, the trigger's numbers aside.
             */
            revises: (string | null);
            /**
             * Each scores the events apart by a feature above a figure at the entry
             * bar, beside the whole.
             */
            splits?: components["schemas"]["SplitBy"][];
            /** `exceeds`: the size a return must pass. */
            threshold: (components["schemas"]["Threshold"] | null);
            /** The span's end, UTC seconds; now when unset. */
            to_utc: (number | null);
        };
        /** A study's body: the events, what is measured after each, and over what. */
        SpecAsk: {
            /** A recipe's name for the study. */
            as?: (string | null);
            /** Each return less this symbol's over the same bars. */
            benchmark: (string | null);
            /**
             * A bin's width in the symbol's price units: each row's
             * distribution of moves; one symbol only.
             */
            bins?: (number | null);
            /**
             * The variants of this study's lineage counted elsewhere: they divide
             * the bar as if run here. Not beside `revises`: a revision takes its
             * root's.
             */
            carried?: (number | null);
            /**
             * Each row lists every case at any n, with no mean, quantiles or edge:
             * what a playbook whose card leads with `each_event` runs.
             */
            each_event?: boolean;
            events: components["schemas"]["EventsAsk"];
            /** The span's start, UTC seconds; every bar held when unset. */
            from_utc: (number | null);
            /**
             * `up`, `down`, `exceeds` or `touches`; `up` when unset. For
             * `excursion` and `path`, the side held: `down` runs in favour as price
             * falls.
             */
            hit: (components["schemas"]["HitAsk"] | null);
            /**
             * Bars after entry, or `"session"`; `[1, 5, 20]` when unset. A `path`'s
             * is its span's `after`, or `"session"`: scored to its session's close,
             * the path drawn only where its span ends inside that session.
             */
            horizons: (components["schemas"]["Horizons"] | null);
            /** `forward` when unset. */
            measure: (components["schemas"]["MeasureAsk"] | null);
            /**
             * The features the counted days most like today are found on; one
             * symbol only.
             */
            near?: components["schemas"]["FeatureAsk"][];
            /**
             * Each keeps only the events whose feature at the entry bar is on its
             * side, one unread dropped; the base rate stays every eligible bar.
             */
            only?: components["schemas"]["OnlyAsk"][];
            /**
             * The study this one varies: every study sharing its lineage counts as
             * a variant, and the verdict's bar is divided by their count. Unset,
             * the newest study on this desk asking the same question over the same
             * symbols: the same playbook, else the same events kind naming the same
             * product, table or trigger, the trigger's numbers aside.
             */
            revises: (string | null);
            /**
             * Each scores the events apart by a feature above a figure at the entry
             * bar, beside the whole.
             */
            splits?: components["schemas"]["SplitByAsk"][];
            /** `exceeds`: the size a return must pass. */
            threshold: (components["schemas"]["Threshold"] | null);
            /** The span's end, UTC seconds; now when unset. */
            to_utc: (number | null);
        };
        /**
         * One of a spec's `splits`: the events scored apart by a feature above a
         * figure.
         */
        SplitBy: {
            /** Holds where the feature is above this. */
            above: number;
            /** The side above, then at or below; the kernel's words when unset. */
            as?: (string[] | null);
            /** The feature compared. */
            of: components["schemas"]["FeatureOf"];
        };
        /**
         * One of a spec's `splits`: the events scored apart by a feature above a
         * figure.
         */
        SplitByAsk: {
            /** Holds where the feature is above this. */
            above: number;
            /** The side above, then at or below; the kernel's words when unset. */
            as?: (string[] | null);
            /** The feature compared. */
            of: components["schemas"]["FeatureOfAsk"];
        };
        /** One of the spec's `splits`, scored apart. */
        SplitCard: {
            /** Per horizon in the spec's order where it is above; then each where it is not. */
            rows: components["schemas"]["SplitRow"][];
            /** The side above, then at or below: the spec's `as`, else the kernel's words. */
            sides: string[];
        };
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
        /** One horizon of one side, scored. */
        SplitRow: {
            /** The side: the feature above the split's figure, or not. */
            above: boolean;
            /** Every separate period; `n` is this count. */
            all: components["schemas"]["Tally"];
            /** The distinct sessions (UTC days without them) those events entered on. */
            days: number;
            /** The trade the hit implies over `all`'s periods; `null` with no side or none. */
            edge: (components["schemas"]["Edge"] | null);
            /** Events with an outcome at this horizon, before pooling and thinning. */
            events: number;
            /** A rate, or under the floor the cases alone. */
            finding: components["schemas"]["StudyFinding"];
            horizon: components["schemas"]["Horizon"];
            /** Hits in counts, beside the base rate on the same denominator. */
            lead: string;
            /** The last `ceil(n / 5)` periods. */
            recent: components["schemas"]["Tally"];
            /** The periods before them. */
            rest: components["schemas"]["Tally"];
            /** The verdict's sentence. */
            verdict: string;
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
            /** The oldest of the legs' quote times; `null` where a leg's quote carries none (Yahoo's). */
            ts: (string | null);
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
            /** The bracket row, and what the click actually sends, or where the venue does not take every leg with the entry the words `draft/place` is refused `held_exits` with; a spread's `+1 <contract> · −1 <contract>`. */
            legs: string;
            /** While the clock is outside the regular session, `<open>` the next regular open as `Mon 09:30 ET` (the date beside the weekday when it is more than six days away, `Mon Dec 28 09:30 ET`): for an extended-hours entry carrying pairs, which goes in the regular session, `<venue> can't attach take-profit/stop-loss to extended-hours orders. This bracket goes live at the open, <open>.`; for a stop or a stop limit on an equity or an option sent in the regular session, `<venue> holds this stop until the open, <open>; it can't trigger before then.`; for a limit, a market or a spread sent there, `<venue> takes this order in the regular session only. It queues for the open, <open>.`, or `It queues for the open, <open>.` alone where the draft chose the regular session. Then, while Taji's record of the account and its venue disagree on the drafted instrument (an open break, a crypto fee's excepted), after a space, `Taji shows <expected> <symbol>, <venue> shows <actual>. Your order still goes to <venue>; the position and P&L shown here may be off until they agree.` (an order break's: `Taji's book and <venue> disagree on <symbol>. Your order still goes to <venue>; ...`). Else `null`. A spread's is the session one, then, with exits, after a space, `Taji holds this spread's exits itself, at every venue, and only while Taji runs; <venue> rests the entry only.` */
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
            /** Every figure with the basis it was derived from: `Quantity`; `Risk to stop` Σ qtyᵢ·|anchor − stopᵢ| (a spread's Σ qtyᵢ·|stopᵢ − net|·multiplier in dollars, none without a multiplier); `Reward to take`; `R multiple`; `Cost` qty × price × point value (none without a point value; a future's is `Notional`, no margin guessed; a pair's names its dollars); `Breakeven` a single leg's strike ± premium; `Tick` dollars per tick at the anchor's rung, per contract or share; `Notional` an equity's at its limit, else its stop, else the price seen. A pair's units print as the draft carries them. */
            stats: components["schemas"]["Stat"][];
            /** The ladder the price, a spread's net, moves on: what the row's venue states for the contract once its read answers, Taji's table until then; `null` where neither knows one. */
            ticks: (components["schemas"]["Ticks"] | null);
            /** The side of its quote the price, a spread's net, follows, and whether it holds; `null` while it does not track. */
            track: (components["schemas"]["TrackFace"] | null);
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
        /** Which way a `stack` runs. */
        StackDir: ("column" | "row");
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
        /** A kept instrument comparison, and the row of it this draft trades. */
        StagedCompare: {
            /** How every row is priced, in words. */
            basis: string;
            /** `cmp-<n>`, counted across relaunches; what draft/stage's `compare` names. */
            id: string;
            /** `<Sell|Buy> <symbol key> <entry> · stop <stop> · take <take>`. */
            idea: string;
            /** One per candidate, in the ask's order. */
            rows: components["schemas"]["IdeaRow"][];
            /** The sessions every row is priced over. */
            sessions: number;
            /** The row this draft trades: an order's by `symbol`, a spread's by its legs' underlying; `null` where none matches. */
            staged: (number | null);
            /** The study whose sessions it is priced over. */
            study: string;
        };
        /** One labelled row of a `Stakes`'s `details`. */
        StakeRow: {
            /** What the row names, in sentence case (`Cost`, `Stop`). */
            label: string;
            /** Its value as the card prints it (`$1,850.00`, `None`). */
            value: string;
            /** A row a person should not miss: no stop on an opening order, an unbounded loss. */
            warn: boolean;
        };
        /** What an act puts at stake. */
        Stakes: {
            /** `notional` as a percent of the account's buying power for the order's class, two decimals; `null` with no `notional`, no buying power, for an order that reduces the position and for a strategy. */
            buying_power_pct: (string | null);
            /** Rows the kernel labelled, drawn verbatim. */
            details: components["schemas"]["StakeRow"][];
            /** The preview's estimated fee; `null` where it states none or the act is not a place. */
            fee: (string | null);
            /** The order's size in dollars, a strategy's cap; `null` for any other act and where Taji knows no price or point value. */
            notional: (string | null);
            /** The reason the agent gave on the draft it staged; `null` for none. */
            rationale: (string | null);
            /** Dollars lost if every stop fills at its price; with no stop a spread's bounded max loss; else `null`. */
            risk: (string | null);
            /** The stakes in one sentence (`Buy 10 AAPL at 185.00 limit on Alpaca (live) · $1,850.00 · 1.8% of buying power · no stop`); never a handle, route or id. */
            sentence: string;
            /** The side of the account it acts on; `null` for an act on no account (a link, a setting, an agent). */
            side: (components["schemas"]["StrategySide"] | null);
            /** Whether approving it lets something keep acting without asking again: a strategy's arm or resume, a row's auto-routing. */
            standing: boolean;
            /** Each stop price that protects the order, tranche order; `[]` for none and any act but a place. */
            stops: string[];
            /** The act's own verb in the imperative, sentence case: the card's title and its approve button (`Place order`, `Arm strategy`). */
            verb: string;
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
        /**
         * Whether an item's data is linked. Readiness is linkage: a `ready` item
         * can still gap at the read.
         */
        State: ("ready" | "no_data" | "not_built" | "checking" | "waiting" | "live" | "fault" | "stale" | "unread");
        /**
         * The latest `statistics` row of one stat knowable by the table's instant:
         * its `price`, else its `quantity`.
         */
        StatisticColumn: {
            /** `implied_move`: the report each row's move is priced across. */
            after: (components["schemas"]["TableAfter"] | null);
            /** Its column's name; its own word when unset. */
            as: (string | null);
            /** The stat's word: `iv_rank`, `hv`. */
            statistic: string;
        };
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
         * The underlying's range a volatility order works inside, `0 < lower <
         * upper`.
         */
        StockRange: {
            /** The range's floor, > 0. */
            lower: string;
            /** The range's ceiling. */
            upper: string;
        };
        /**
         * The underlying's range a volatility order works inside, `0 < lower <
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
        /** A stored table, `GET /read/desk/<id>/tables/<table>`. */
        StoredTable: {
            /** Its id. */
            table: string;
        };
        /** Every strategy: each row armed, then each proposal awaiting an arm. */
        Strategies: {
            rows: components["schemas"]["Strategy"][];
        };
        /**
         * A strategy as `GET /read/strategies` and `link.accounts[].strategies`
         * list it: an armed row, or a proposal awaiting an arm. One key may have
         * both: its row, and the proposal that would arm it again.
         */
        Strategy: {
            /** The account's handle, as `link.accounts` lists it. */
            account: string;
            /** When it was armed; `null` for a proposal. */
            armed_at: (string | null);
            /** Whether arming or resuming it takes the by-hand sheet token: its account is live or its approvals are on. */
            by_hand: boolean;
            /** What it sets aside of the account, dollars. */
            capital_usd: string;
            caps: components["schemas"]["StrategyCaps"];
            /** Taji's conditions on it, which `holds.kernel` words the first of. */
            conditions: components["schemas"]["StrategyCondition"][];
            /** The Desk it trades for: `<desk>` of its routes. */
            desk: string;
            /** When the gate stops its orders; `null` for no expiry. */
            expires: (string | null);
            /** What holds it, by holder; none on a row `armed` or `proposed`. */
            holds: components["schemas"]["StrategyHolds"];
            /** `seat:<desk>/<id>/<name>`, the source its orders carry. */
            key: string;
            /** `<name>` of its routes. */
            name: string;
            orders: components["schemas"]["StrategyOrders"];
            /** The plugin that proposed it: `<id>` of its routes. */
            plugin: string;
            /** Whether its plugin is opted in to trade live now; `null` while Taji's vault is locked. */
            plugin_live: (boolean | null);
            /** The sha256 of the program armed, a `child` row's; `null` for a `process` row and a proposal, whose arm form names it. */
            program_digest: (string | null);
            runner: components["schemas"]["StrategyRunner"];
            side: components["schemas"]["StrategySide"];
            state: components["schemas"]["StrategyState"];
        };
        /** The body of an arm: the digest of the form you consented to. */
        StrategyArm: {
            /** The `digest` of the arm form you read. */
            digest: string;
        };
        /** A row armed. */
        StrategyArmed: {
            /** The digest it was armed on. */
            digest: string;
            /** `seat:<desk>/<id>/<name>`. */
            key: string;
            state: components["schemas"]["StrategyArmedState"];
        };
        /**
         * A verb that may wait for approval: its own answer when sent, else the
         * parked act awaiting the user.
         */
        StrategyArmedOrAwaiting: (components["schemas"]["StrategyArmed"] | components["schemas"]["Awaiting"]);
        /** An armed row's state. */
        StrategyArmedState: "armed";
        /** One cancel a hold sent. */
        StrategyCancel: {
            /** The order's `intent_id`. */
            intent: string;
            outcome: components["schemas"]["StrategyCancelOutcome"];
            /** The venue's words, for `unresolved` and `refused`. */
            reason: (string | null);
        };
        /** A cancel's outcome. */
        StrategyCancelOutcome: ("canceled" | "filled_instead" | "exits_withdrawn" | "already_terminal" | "unresolved" | "refused");
        /** A strategy's caps: 2b's per-source gate rules. */
        StrategyCaps: {
            /** The most shares or contracts an order. */
            max_contracts: string;
            /** The most futures contracts an order. */
            max_future_contracts: string;
            /** The most orders a minute. */
            max_intents_per_minute: number;
            /** The oldest reference price an order may price against, in milliseconds. */
            max_ref_price_age_ms: number;
            /** The most dollars an order: its quantity at its reference price. */
            notional_cap: string;
            /** By underlying: the most of it the row may hold. */
            position_limits: { [key: string]: string };
        };
        /**
         * A condition Taji holds a strategy on, its one `Kernel` hold standing
         * while any remains. `crashed` and `plugin_off` are made by an event and
         * lifted by `resume`; `approvals_on` is made by an event too, and
         * `live_grant` by clearing its plugin's live grant and measured at every
         * load besides, each lifted only by an arm on the by-hand sheet token; the
         * rest are measured again at every load (`expired` against the wall clock),
         * and only arming it again lifts them.
         */
        StrategyCondition: ("crashed" | "plugin_off" | "vault_locked" | "sandbox" | "side" | "approvals_on" | "program_changed" | "plugin_changed" | "expired" | "failed" | "live_grant");
        /** A proposal's arm form, as the kernel measured it. */
        StrategyForm: {
            /** Whether it arms on the by-hand sheet token alone: its account is live or its approvals are on. */
            by_hand: boolean;
            /** sha256 over the lines and `says`: what an arm posts. */
            digest: string;
            /** The kernel's own lines, in order. */
            lines: components["schemas"]["StrategyFormLine"][];
            /** What an arm would meet now, in its order: an account's existence and side, never what it holds. */
            refusals: components["schemas"]["StrategyFormRefusal"][];
            /** The plugin's own words, drawn after the Arm button. */
            says: string;
        };
        /** One numbered line of an arm form. */
        StrategyFormLine: {
            /** Its number, 1 to 10; one number may hold several lines. */
            n: number;
            /** The kernel's words. */
            text: string;
        };
        /** A reason an arm would be refused now. */
        StrategyFormRefusal: {
            /** The refusal's code. */
            error: string;
            /** What to change, in words. */
            reason: string;
        };
        /** The body of a halt. */
        StrategyHalt: {
            /** Why, at most 40 bytes; "halted by you" or "halted by your agent" when absent. */
            reason: (string | null);
        };
        /**
         * A strategy held, by Taji, by you or by your agent, and what the hold
         * read under its key from the account's order record as it stood.
         */
        StrategyHold: {
            /** Every condition Taji holds it on, where `holder` is `kernel`; else empty. */
            conditions: components["schemas"]["StrategyCondition"][];
            holder: components["schemas"]["StrategyHolder"];
            /** `<desk>/<plugin>/<name>`. */
            key: string;
            /** Its own positions on its account. */
            positions: components["schemas"]["StrategyPosition"][];
            /**
             * Its own orders still working once the hold cancelled its entries: an
             * exit pair over its position, an entry whose fill its exits protect, one
             * sent with no answer yet, or one whose cancel the venue did not confirm.
             * The exits Taji holds for it are not among them, and still fire.
             */
            working: string[];
        };
        /** Who holds a strategy. */
        StrategyHolder: ("person" | "agent" | "kernel");
        /** Each holder's reason, `null` where it holds nothing. */
        StrategyHolds: {
            /** Your agent's: a halt by it; `resume` lifts it. */
            agent: (string | null);
            /** Taji's: `conditions`' first, a disarm on its way out, or what keeps it out of the gate. */
            kernel: (string | null);
            /** Yours: a halt by you; `resume` lifts it. */
            person: (string | null);
            /** Its plugin's own, on its own row; only the plugin lifts it. */
            source: (string | null);
        };
        /** An order a hold left working. */
        StrategyLeft: {
            /** The order's `intent_id`. */
            intent: string;
            /** Why the hold did not cancel it. */
            why: string;
        };
        /** What a strategy may place, in `[orders]`' words. */
        StrategyOrders: {
            /** The instrument classes it may place. */
            classes: string[];
            /** The order kinds it may place. */
            kinds: components["schemas"]["OrderWord"][];
            /** Whether it may reprice its working orders. */
            reprice: boolean;
        };
        /** A position a strategy holds. */
        StrategyPosition: {
            /** Signed, long positive; a decimal string. */
            qty: string;
            /** The instrument's one label: a symbol or pair, a dated future, an option as OCC. */
            symbol: string;
        };
        /** What a resume lifted, and what still holds the row. */
        StrategyResumed: {
            /** The conditions that still hold it, which only arming it again lifts. */
            conditions: components["schemas"]["StrategyCondition"][];
            /** `seat:<desk>/<id>/<name>`. */
            key: string;
            /** The conditions it lifted: `crashed`, and `plugin_off` once its plugin is on. */
            lifted: components["schemas"]["StrategyCondition"][];
            /** The holds it lifted: `person`, `agent`. */
            released: components["schemas"]["StrategyHolder"][];
            /** Its plugin's own hold, which only the plugin lifts. */
            source: (string | null);
            state: components["schemas"]["StrategyResumedState"];
        };
        /**
         * A verb that may wait for approval: its own answer when sent, else the
         * parked act awaiting the user.
         */
        StrategyResumedOrAwaiting: (components["schemas"]["StrategyResumed"] | components["schemas"]["Awaiting"]);
        /** A resumed row's state. */
        StrategyResumedState: ("armed" | "held");
        /** What trades a row: a program the kernel starts, or the plugin's own process. */
        StrategyRunner: ("child" | "process");
        /** Which side of the paper/live line a row was armed on. */
        StrategySide: ("paper" | "sim" | "live");
        /** Where a strategy stands, as its lane and the gate would act on it now. */
        StrategyState: ("proposed" | "armed" | "held" | "expired");
        /**
         * A row held by a halt, or ended by a disarm, and what its hold found and
         * did on its account.
         */
        StrategyStopped: {
            /** Each cancel the hold sent, with the venue's answer. */
            cancelled: components["schemas"]["StrategyCancel"][];
            /** Who holds it: `person` or `agent`. */
            holder: components["schemas"]["StrategyHolder"];
            /** `seat:<desk>/<id>/<name>`. */
            key: string;
            /** Each of its orders the hold left working, and why. */
            left: components["schemas"]["StrategyLeft"][];
            /** Its own positions, which stay under its key. */
            positions: components["schemas"]["StrategyPosition"][];
            /** The reason its hold stands on: the first its holder gave. */
            reason: string;
            state: components["schemas"]["StrategyStoppedState"];
            /**
             * Its own orders still working once its entries were cancelled: an
             * exit pair over its position, an entry whose fill its exits protect,
             * one sent with no answer yet, or one whose cancel the venue did not
             * confirm. The exits Taji holds for it are not among them, and still fire.
             */
            working: string[];
        };
        /** What a halt or a disarm left the row. */
        StrategyStoppedState: ("held" | "disarmed");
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
            /** A feature product's fold step in seconds, 0.1 to 3600, as `get/<product>`'s `every`: a `cells` product's columns, a `values` or `profile` product's last row a slice (the newest `forming`), a `marks` product's sizes summed by price and side a slice (each sent once, closed). A `figures` product's figure words ride as its own words, the fold's alone. */
            every?: (components["schemas"]["StyleWord"] | null);
            /** A `chains` stream's expiry, `YYYY-MM-DD`, as the live `get/chains` takes it. */
            expiry: (string | null);
            /** A bars stream's reach: the first load goes back to this UTC second. */
            from: (number | null);
            /** A feature product's fold on slices of uneven length, as `get/<product>`'s `grid`, in place of `every` and `timeframe`: `session`, one slice a chart session under `session`; `range` is a read's alone (400). */
            grid?: (components["schemas"]["GridWord"] | null);
            /** The client's own id for the subscription. */
            id: string;
            /** A `depth` stream's best rows a side, 1 to 1000, as `get/depth` takes it. */
            levels: (number | null);
            /** Line break's line count, as `get/bars` takes it. */
            lines?: (components["schemas"]["StyleWord"] | null);
            /** Point & figure's one-step-back, as `get/bars` takes it. */
            one_step_back?: (components["schemas"]["StyleWord"] | null);
            /** `bars`, `indicators`, `positions`, `quotes`, `depth`, `trades`, `option_flow`, `status`, `imbalance`, `statistics`, `chains` or a plugin's product, `<id>.<name>`. */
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
        /**
         * A Desk's studies: those run since Taji started, then those stored before,
         * oldest first.
         */
        Studies: components["schemas"]["StudyRun"][];
        StudyCard: {
            /** One part of the card alone; the whole card when unset. */
            part?: (components["schemas"]["CardPart"] | null);
            /** `GET /read/desk/<id>/studies/<study>`. */
            study: string;
            /**
             * The table it was run over, `GET /read/desk/<id>/tables/<table>`, drawn
             * above the whole card.
             */
            table: (string | null);
        };
        /**
         * A summary field of a study of each symbol alone, as of the table's
         * instant: the study's first horizon.
         */
        StudyColumn: {
            /** Its column's name; its own word when unset. */
            as: (string | null);
            field: components["schemas"]["StudyField"];
            /**
             * A study's spec whose events name no symbols and which sets no
             * `to_utc`: the row's symbol and the table's instant are taken.
             */
            study: unknown;
        };
        /**
         * What a `{study, field}` column may read off its study's card. Every field
         * but the counts is null under the floor of 30 cases.
         */
        StudyField: ("events" | "n" | "hits" | "rate" | "base" | "mean" | "median" | "median_abs");
        StudyFinding: ({
            cases: components["schemas"]["Period"][];
            state: "insufficient";
        } | {
            cases: components["schemas"]["Period"][];
            state: "each_event";
        } | {
            /**
             * The share of eligible bars that hit; over several symbols, the
             * periods' mean share, each of the bars all its own symbols have on
             * which their mean hit.
             */
            base: number;
            /** Of the periods' returns. */
            mean: number;
            /**
             * The median of the returns' sizes: how far it typically moved,
             * either way.
             */
            median_abs: number;
            /** At the 10th, 25th, 50th, 75th and 90th percentiles. */
            quantiles: number[];
            state: "rate";
        });
        /** A study as read: its spec, its progress, and its card once it ends. */
        StudyRun: {
            /**
             * `done` and `cancelled`: what it measured, a symbol a cancel left unread
             * a gap; `null` otherwise, and for one stored that no longer reads,
             * `refused`.
             */
            card: (components["schemas"]["Card"] | null);
            /** Symbols read so far; a rank study's, periods ranked. */
            done: number;
            /** When it runs again while kept, as its last `layout/keep` said. */
            due: components["schemas"]["Due"];
            /**
             * How long the run took, milliseconds, once it ended; `null` while it
             * runs and for a study stored before.
             */
            elapsed_ms: (number | null);
            /** The study's id, which its reads and `cancel` take. */
            id: string;
            /**
             * When a card on it was kept, UTC seconds; `null` unkept. A kept study
             * runs again under its id at each session close, counting since then.
             */
            kept_utc: (number | null);
            /** Symbols the study reads; a rank study's, periods it ranks. */
            of: number;
            /**
             * `failed`: why; a kept study whose last run again measured no symbol:
             * when and why, `card` the one before; `null` otherwise.
             */
            reason: (string | null);
            /**
             * 409 `stored_older` where an older Taji stored this study: every read
             * of its card answers it, and its card's `near` is `null`, its spec or
             * card `null` where it no longer reads (a spec's says "post it again");
             * `null` otherwise.
             */
            refused: (components["schemas"]["Refusal"] | null);
            /**
             * The study as it was posted or a playbook wrote it, every default
             * left out: those are the card's `assumed`; `null` for one stored
             * that no longer reads, `refused`.
             */
            spec: (components["schemas"]["Spec"] | null);
            /** `running`, `done`, `cancelled` or `failed`. */
            state: components["schemas"]["RunState"];
        };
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
        /** One measured symbol's rows of a many-symbol card. */
        SymbolRows: {
            /** As the card's `rows`, of this symbol's events and bars alone. */
            rows: components["schemas"]["Row"][];
            /** As the card's `since_kept`, of this symbol's periods alone. */
            since_kept: (components["schemas"]["SinceKept"] | null);
            /** As the card's `splits`, of this symbol's events alone. */
            splits?: components["schemas"]["SplitCard"][];
            /** The item, `kind:key`. */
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
        /**
         * Per-layout pane sync, the layout toggles: a symbol or interval
         * change on one chart pane moves the others; the crosshair is drawn on every
         * pane at the hovered time; `time` and `date_range` are the window's to
         * apply across its charts.
         */
        SyncAsk: {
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
        /** A computed table, as stored and read. */
        Table: {
            /** Every parameter Taji defaulted. */
            assumed: components["schemas"]["Assumed"][];
            /** One per cell of each row, in order. */
            columns: components["schemas"]["TableColumn"][];
            /** The instant every read is as of, UTC seconds. */
            computed_utc: number;
            /** When it runs again while kept, as its last `layout/keep` said. */
            due: components["schemas"]["Due"];
            /**
             * How many symbols had every figure `where` tests and did not pass it:
             * read and left out, not missing.
             */
            filtered: number;
            /** Each symbol a cell or the universe could not be sourced for, and why. */
            gaps: components["schemas"]["Gap"][];
            /** Its id, which its read takes. */
            id: string;
            /** The rank its last column scores; `null` unranked. */
            rank: (components["schemas"]["RankSpec"] | null);
            /**
             * How far its run has read, `rows` and `gaps` those of the symbols read
             * so far; `null` once stored.
             */
            reading: (components["schemas"]["Reading"] | null);
            /** Those `where` kept, in the universe's order; ranked, by score, nulls last. */
            rows: components["schemas"]["TableRow"][];
            /** As posted; every default is in `assumed`. */
            spec: components["schemas"]["TableSpec"];
            /** The kernel's words for it. */
            title: string;
        };
        /**
         * The day a row's `implied_move` is priced after: the straddle on the first
         * expiry past it.
         */
        TableAfter: "next_earnings";
        TableCell: {
            /** When it was knowable, UTC seconds. */
            at_utc: number;
            /** Who served the figure; `null` for one the kernel computed from several. */
            provider: (string | null);
            /** The figure. */
            value: number;
        };
        TableColumn: {
            /** How each cell is computed, and what is not point-in-time. */
            how: string;
            /** Its heading. */
            label: string;
            /** Its `as`, else its own word. */
            name: string;
            /**
             * A plot column over a Desk custom: the custom's `name@N`; a fold over a
             * written plugin's product: the version seated when it computed,
             * `<id>@N`, and the hosts it reached. Its badge filled at read, a fold's
             * that of the product column it folds; `null` for any other column.
             */
            origin: (components["schemas"]["Sourced"] | null);
            /**
             * `price`, `fraction`, `count`, or a `fundamentals` line's unit; `null`
             * where none is known.
             */
            unit: (string | null);
        };
        /** One column. */
        TableColumnSpec: (components["schemas"]["LastWord"] | components["schemas"]["StatisticColumn"] | components["schemas"]["LineColumn"] | components["schemas"]["PlotColumn"] | components["schemas"]["FoldColumn"] | components["schemas"]["StudyColumn"]);
        TableFold: (("mean" | "min" | "max" | "sum") | "count" | "last");
        /** A `taji.table` pane's props. */
        TableProps: {
            /** Drawn in order; empty, every served column in its order. */
            columns: components["schemas"]["DrawnColumn"][];
            /** A running line above the rows: a summed column of a product folded per minute from the session's open. */
            line: (components["schemas"]["ColumnRead"] | null);
            /** The order rows are drawn in; `null`, as served. */
            sort: (components["schemas"]["Sort"] | null);
            source: components["schemas"]["TableSource"];
            /** The head's words; the source's title when unset. */
            title: (string | null);
        };
        TableRow: {
            /** One per column, in order; `null` where it could not be sourced. */
            cells: (components["schemas"]["TableCell"] | null)[];
            /** The item, `kind:key`. */
            symbol: string;
        };
        /**
         * A table as its run reads it; the table itself, as far as it is read, at
         * `GET /read/desk/<id>/tables/<table>`.
         */
        TableRun: {
            /** Symbols read so far. */
            done: number;
            /** The table's id, which its read and `cancel` take. */
            id: string;
            /** Symbols in its universe. */
            of: number;
            /** `failed`: why; `null` otherwise. */
            reason: (string | null);
            /** `running`, `done`, `cancelled` or `failed`. */
            state: components["schemas"]["RunState"];
        };
        /** Where a table's rows come from. */
        TableSource: (components["schemas"]["ProductRead"] | components["schemas"]["StoredTable"]);
        /** A `table` step's body. */
        TableSpec: {
            /** The name a later `rank` takes it by. */
            as: (string | null);
            /** In order, each named by its `as`, else by its own word. */
            columns: components["schemas"]["TableColumnSpec"][];
            /** The bars' interval word; `D` when unset. */
            timeframe: (string | null);
            universe: components["schemas"]["TableUniverse"];
            /** The rows kept; every row when unset. */
            where: (components["schemas"]["TableWhere"] | null);
        };
        /** The symbols a table has a row for. */
        TableUniverse: ({
            list: string[];
        } | {
            hotlist: string;
        } | {
            constituents: string;
        } | {
            watchlist: (string | null);
        } | { [key: string]: unknown }[]);
        /** The rows a table keeps. */
        TableWhere: ({
            trigger: components["schemas"]["WatchTrigger"];
        } | { [key: string]: components["schemas"]["Compare"] });
        /** A Desk's tables as stored, oldest first. */
        Tables: components["schemas"]["Table"][];
        /** The agent's takeaway over a Desk: a headline and facts, each fact pointing at the panes or chart levels it is about. Every member null or [] until one is posted, once cleared, or once its Desk is deleted. Never recorded. */
        Takeaway: {
            /** What it weighed and set aside. */
            aside: (components["schemas"]["TakeawayAside"] | null);
            /** Follow-ups the user can press, each sent as their message to `chat`; `[]` for none. */
            asks: string[];
            /** When it was posted, UTC seconds. */
            at_utc: (number | null);
            /** The chat that posted it (its bridge's `x-taji-chat`), or the chat its Desk moved to from that one (`taji new`, a flow's hand-off); `null` for any other poster. A status, never a grant. */
            chat: (components["schemas"]["ChatRef"] | null);
            /** The Desk's id. */
            desk: (string | null);
            /** What it found, in order. */
            facts: components["schemas"]["TakeawayFact"][];
            /** `**…**` marks the words to accent; no other markdown. */
            headline: (string | null);
            /** The line the card closes on. */
            next: (string | null);
            /** The panes the answer is about: with any, every other pane dims but those a fact points into. */
            spotlight: number[];
            /** A few words on what it weighed: "14 inputs · 3 matter". */
            tally: (string | null);
        };
        /** A pane of the takeaway's Desk, or with `price` a level a pane marks (`pane.anchor`): a chart's, or a profile's; or with `row` one of its rows. */
        TakeawayAnchor: {
            /** A pane id of the Desk's layout grid. */
            pane: number;
            /** A price level that pane marks, ringed where it meets its price axis. */
            price: (number | null);
            /** The pane's row whose `data-row` is this, ringed; at most 40 characters, not with `price`. */
            row?: (string | null);
        };
        /** A pane of the takeaway's Desk, or with `price` a level a pane marks (`pane.anchor`): a chart's, or a profile's; or with `row` one of its rows. */
        TakeawayAnchorAsk: {
            /** A pane id of the Desk's layout grid. */
            pane: number;
            /** A price level that pane marks, ringed where it meets its price axis. */
            price: (number | null);
            /** The pane's row whose `data-row` is this, ringed; at most 40 characters, not with `price`. */
            row?: (string | null);
        };
        /** What the takeaway weighed and set aside. */
        TakeawayAside: {
            /** At most 4, each at most 24 characters. */
            items: string[];
            /** Why they were set aside, at most 120 characters. */
            why: string;
        };
        /** What the takeaway weighed and set aside. */
        TakeawayAsideAsk: {
            /** At most 4, each at most 24 characters. */
            items: string[];
            /** Why they were set aside, at most 120 characters. */
            why: string;
        };
        /** The agent's takeaway; it replaces its Desk's. `{}` clears every Desk's; `desk` alone clears that Desk's, and with `at_utc` only while that is its takeaway's; otherwise `desk` and `headline` are required. */
        TakeawayAsk: {
            /** What it weighed and set aside. */
            aside: (components["schemas"]["TakeawayAsideAsk"] | null);
            /**
             * At most 3 follow-ups the user can press, each at most 48 characters, not blank, distinct and not starting with
             * `/`: a press sends its words to the posting chat as the user's message.
             */
            asks: string[];
            /** With `desk` alone: the `at_utc` of the takeaway to clear, which stays if the Desk's is another. */
            at_utc: (number | null);
            /** The Desk's id. */
            desk: (string | null);
            /** At most 6, in order. */
            facts: components["schemas"]["TakeawayFactAsk"][];
            /** At most 200 characters, not blank; `**…**` marks the words to accent. */
            headline: (string | null);
            /** The line the card closes on, at most 120 characters. */
            next: (string | null);
            /** At most 12 pane ids the answer is about. */
            spotlight: number[];
            /** At most 40 characters: "14 inputs · 3 matter". */
            tally: (string | null);
        };
        /** One bar of a fact's comparison: `hits` of `of` cases, drawn as a share. */
        TakeawayBar: {
            /** The cases that did, at most `of`. */
            hits: number;
            /** At most 24 characters. */
            label: string;
            /** The cases counted. */
            of: number;
            /** The bar's colour. */
            tone: components["schemas"]["TakeawayTone"];
        };
        /** One bar of a fact's comparison: `hits` of `of` cases, drawn as a share. */
        TakeawayBarAsk: {
            /** The cases that did, at most `of`. */
            hits: number;
            /** At most 24 characters. */
            label: string;
            /** The cases counted. */
            of: number;
            /** The bar's colour. */
            tone: components["schemas"]["TakeawayTone"];
        };
        /** One fact of a takeaway: a label, a value and what it points at, drawn as a row of the card or as a note beside its anchor. */
        TakeawayFact: {
            /** At most 4 bars compared under the fact. */
            bars: components["schemas"]["TakeawayBar"][];
            /** At most 24 characters. */
            label: string;
            /** Drawn as a note pinned beside its first anchor instead of a row in the card; needs a `to`. */
            note: boolean;
            /** An illustrative shape drawn on its note; only on a note. */
            sketch: (components["schemas"]["TakeawaySketch"] | null);
            /** At most 3 panes or levels it points at. */
            to: components["schemas"]["TakeawayAnchor"][];
            /** The chip's colour. */
            tone: components["schemas"]["TakeawayTone"];
            /** At most 80 characters; the first word is bold, `**…**` accents. */
            value: string;
        };
        /** One fact of a takeaway: a label, a value and what it points at, drawn as a row of the card or as a note beside its anchor. */
        TakeawayFactAsk: {
            /** At most 4 bars compared under the fact. */
            bars: components["schemas"]["TakeawayBarAsk"][];
            /** At most 24 characters. */
            label: string;
            /** Drawn as a note pinned beside its first anchor instead of a row in the card; needs a `to`. */
            note: boolean;
            /** An illustrative shape drawn on its note; only on a note. */
            sketch: (components["schemas"]["TakeawaySketchAsk"] | null);
            /** At most 3 panes or levels it points at. */
            to: components["schemas"]["TakeawayAnchorAsk"][];
            /** The chip's colour. */
            tone: components["schemas"]["TakeawayTone"];
            /** At most 80 characters; the first word is bold, `**…**` accents. */
            value: string;
        };
        /** An illustrative shape drawn on a note, not market data: drawn to no scale, its numbers never read as figures. The window marks an interior high with a sell arrow and an interior low with a buy arrow. */
        TakeawaySketch: {
            /** A level on the same scale, drawn dashed in the fact's tone. */
            level: (number | null);
            /** Its values, left to right. */
            path: number[];
        };
        /** An illustrative shape drawn on a note, not market data: drawn to no scale, its numbers never read as figures. The window marks an interior high with a sell arrow and an interior low with a buy arrow. */
        TakeawaySketchAsk: {
            /** A level on the same scale, drawn dashed in the fact's tone. */
            level: (number | null);
            /** Its values, left to right. */
            path: number[];
        };
        /** A fact chip's colour; `ink` by default. */
        TakeawayTone: ("accent" | "up" | "down" | "ink");
        /** A flow taken back from its chat. */
        Taking: {
            /** The flow's id, as `GET /read/flows` serves it. */
            flow: string;
        };
        /** One request's changes to take back, or to put again. */
        TakingBack: {
            /** `true` puts back what an undo of it took; absent `false`. */
            redo: boolean;
            /** The request's id, as `GET /read/agent/requests` and its `prompt` frame carry it. */
            request: string;
        };
        /** Counts over a run of periods, tested where they reach the floor. */
        Tally: {
            /** Those whose mean outcome hit. */
            hits: number;
            /** The Wilson 95% interval on `hits / n`, `[lo, hi]`; absent where `n` is 0. */
            interval?: (number[] | null);
            /** Separate periods. */
            n: number;
            /** `null` under the floor of 30 cases. */
            test: (components["schemas"]["Test"] | null);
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
        Test: {
            /** 0.05 divided by the variant count: `p` under it is a difference. */
            bar: number;
            /** The base rate on this tally's `n`, rounded. */
            base_hits: number;
            /** The exact two-sided binomial test of `hits` of `n` at the base rate. */
            p: number;
            /** `usual`, `more_often` or `less_often`. */
            verdict: components["schemas"]["Verdict"];
        };
        /** JSON Patch 'test' operation representation */
        TestOperation: {
            /**
             * JSON-Pointer value [RFC6901](https://tools.ietf.org/html/rfc6901) that references a location
             * within the target document where the operation is performed.
             */
            path: string;
            /** Value to test against. */
            value: unknown;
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
        /** Text note — one point; the content is the annotation's `label`. */
        TextV1: {
            /** Where the note sits, as a time/price anchor (`{"kind":"time_price","time":<utc_seconds>,"price":<price>}`). */
            anchor: components["schemas"]["Anchor"];
        };
        /** The size an `exceeds` return must pass. */
        Threshold: (number | {
            /** The row's column. */
            column: string;
            /**
             * The column is a volatility annualised over this many of the
             * study's bars (252 for daily equities): each horizon's threshold is
             * it × √(horizon ÷ per_year).
             */
            per_year?: (number | null);
        });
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
         * A tick ladder: each rung's tick applies from its `from` price up, `from`
         * ascending and the first at 0. Never empty.
         */
        Ticks: components["schemas"]["Rung"][];
        /** What a venue's link buys: its plan, or per class what its sign-in lets it read. */
        Tier: (string | { [key: string]: (components["schemas"]["Access"] | null) });
        /**
         * How long an order works in a continuous market. Auction participation is
         * not a time in force: it is the `Moc`, `Moo`, `Loo` or `Loc` exec, and an
         * auction exec with any time in force but `Day` is refused.
         */
        Tif: (("Day" | "Gtc" | "Ioc" | "Fok") | {
            Gtd: components["schemas"]["GoodTill"];
        } | "Dtc" | "Gtx" | "Minutes" | "EndOfWeek" | "EndOfMonth" | "NextEndOfMonth");
        /**
         * How long an order works in a continuous market. Auction participation is
         * not a time in force: it is the `Moc`, `Moo`, `Loo` or `Loc` exec, and an
         * auction exec with any time in force but `Day` is refused.
         */
        TifAsk: (("Day" | "Gtc" | "Ioc" | "Fok") | {
            Gtd: components["schemas"]["GoodTill"];
        } | "Dtc" | "Gtx" | "Minutes" | "EndOfWeek" | "EndOfMonth" | "NextEndOfMonth");
        /** A TIF a draft arms, as the ticket's chips spell it. */
        TifChip: ("DAY" | "GTC" | "IOC" | "FOK");
        /** A time in force without a `Gtd` order's end time. */
        TifWord: ("day" | "gtc" | "gtd" | "ioc" | "fok" | "dtc" | "gtx" | "minutes" | "end_of_week" | "end_of_month" | "next_end_of_month");
        /** A chart pane's timeframe. */
        TimeframePick: {
            /** The numeric id of the chart pane to switch, as learned from the chart read model. */
            pane_id?: number;
            /** The chart timeframe, one bar's duration, in the words the chart node writes back: Ns seconds (1-59), Nm minutes (1-1439, no whole hour), Nh (1-24), D or ND (2-365), W or NW (2-52), M or NM (2-12), Y. `5s`, `7m`, `3h`, `2D`, `D`. */
            timeframe: string;
        };
        /** What the legend's title reads. */
        TitleSource: ("description" | "ticker");
        /** The latest event whose span is still forming, excluded from n. */
        Today: {
            /** Its entry bar's start. */
            at: number;
            /** The latest bar's offset from entry. */
            offset: number;
            /** The share of periods at that offset at or below `ret`; `null` under the floor. */
            percentile: (number | null);
            /** The entry bar's close, which `ret` and every path are measured from. */
            price: number;
            /** Its return from entry. */
            ret: number;
            /** The item, `kind:key`. */
            symbol: string;
            /** The start of the bar `offset` names: what it was read through. */
            through_utc: number;
        };
        /** A control that is on or off with a reason. */
        Toggle: {
            /** Whether the take and stop cannot be switched on. */
            disabled: boolean;
            /** Why it is disabled. */
            reason?: (string | null);
        };
        /** How the gate's chip reads. */
        Tone: ("mute" | "bad" | "ok");
        /**
         * A stored table's value, its cell on the symbol of the alert or the
         * watchlist row that names it. Equal to another that differs in `label`
         * alone.
         */
        ToolColumn: {
            /** A column's name, or `rank`, the row's 1-based place in the table's ranking. */
            column: string;
            /** `<table title> · <column label>`, the kernel's, set at add. */
            label?: (string | null);
            /** The stored table's id. */
            table: string;
        };
        /**
         * A stored table's value, its cell on the symbol of the alert or the
         * watchlist row that names it. Equal to another that differs in `label`
         * alone.
         */
        ToolColumnAsk: {
            /** A column's name, or `rank`, the row's 1-based place in the table's ranking. */
            column: string;
            /** `<table title> · <column label>`, the kernel's, set at add. */
            label?: (string | null);
            /** The stored table's id. */
            table: string;
        };
        /**
         * A tool column condition's last judgement: the table's compute it read
         * and whether the condition held on it.
         */
        ToolJudged: {
            /** The stored table's `computed_utc` judged, UTC seconds. */
            computed_utc: number;
            /** Whether the condition held on it. */
            held: boolean;
        };
        /** One tool read. */
        ToolSource: {
            /** Its picture: an index, 0 to 5, into the images of the posting chat's last question; `null` for a tool known from words alone. */
            image: (number | null);
            /** The tool as the user knows it, 1 to 40 characters, not blank: `TradingView`. */
            name: string;
            /** What it found there, 1 to 3, each 1 to 40 characters, not blank: `Chart layout · 14 parts`. */
            parts: string[];
        };
        /** One tool read. */
        ToolSourceAsk: {
            /** Its picture: an index, 0 to 5, into the images of the posting chat's last question; `null` for a tool known from words alone. */
            image: (number | null);
            /** The tool as the user knows it, 1 to 40 characters, not blank: `TradingView`. */
            name: string;
            /** What it found there, 1 to 3, each 1 to 40 characters, not blank: `Chart layout · 14 parts`. */
            parts: string[];
        };
        /** The tools an agent read for a Desk: one card per tool, its picture one of the posting chat's question's images. */
        ToolSources: {
            /** When it was posted, UTC seconds. */
            at_utc: (number | null);
            /** The chat that posted it (its bridge's `x-taji-chat`); `null` for any other poster. A status, never a grant. */
            chat: (components["schemas"]["ChatRef"] | null);
            /** The Desk's id. */
            desk: (string | null);
            /** In the order read. */
            items: components["schemas"]["ToolSource"][];
        };
        /** The tools an agent read; it replaces the last. `{}` clears it; otherwise `desk` and 1 to 6 `items` are required. */
        ToolSourcesAsk: {
            /** The Desk's id. */
            desk: (string | null);
            /** At most 6, in the order read. */
            items: components["schemas"]["ToolSourceAsk"][];
        };
        /** The price a `touches` hit tests. */
        TouchLevel: (number | {
            column: string;
        });
        /** The side of its live quote a draft's limit follows. */
        Track: ("bid" | "mid" | "ask");
        /** A tracking draft's anchor and whether its price follows it. */
        TrackFace: {
            /** The side of the quote the price follows. */
            anchor: components["schemas"]["Track"];
            /** `null` while the price follows its quote, else why it holds: `no quote to track`, `a live order does not track a delayed quote`, `a plan is written over this entry`, the quotes stream's refusal words, or the seat's refusal words. */
            held: (string | null);
        };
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
         * One exit of a single-instrument order: the qty it exits, a take-profit limit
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
         * One exit of a single-instrument order: the qty it exits, a take-profit limit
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
         * endpoint to the viewport edge. `a` / `b` are `time_price` anchors.
         */
        TrendlineV1: {
            /** The first endpoint, as a time/price anchor (`{"kind":"time_price","time":<utc_seconds>,"price":<price>}`). `time` is UTC seconds; `price` is as the symbol is quoted. */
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
         * A provider a read asked or passed over, and why it did not answer:
         * passed over, failed, or `empty` (it answered no rows).
         */
        Tried: {
            /** The provider. */
            provider: string;
            /** Why it answered no rows. */
            why: string;
        };
        /**
         * What prices a stop or a price rule: the last print or the quote, once or
         * twice in a row, or the midpoint.
         */
        Trigger: ("double_bid_ask" | "last" | "double_last" | "bid_ask" | "last_or_bid_ask" | "midpoint");
        /** `POST /verb/plugins/<id>/provisional`'s body: a pane's TSX and what its manifest implies. */
        TsxPane: {
            /** `ui/pane.css`; absent, none. */
            css: (string | null);
            /** The Desk whose answer it opens as, floating, `add_pane {provisional}`; absent, none opens. */
            desk: (string | null);
            /** `package.json`'s `dependencies`, name to range; absent, none, and the bundle lays no package. */
            packages: { [key: string]: string };
            /** The products it reads, `[grants] reads`; absent, none. */
            reads: string[];
            /** The pane's label and the plugin's name; absent, `<id>`. */
            title: (string | null);
            /** `[ui] trades`: it may stage orders in the ticket and ask to place them; absent, `false`. */
            trades: boolean;
            /** `ui/plugin.tsx`, its default export `definePlugin(...)`. */
            tsx: string;
        };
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
        /** What each vendor Taji has no integration for offers, in the built rows' `offered_*` shapes; every row reads `not measured`. */
        UnadaptedCoverage: {
            data: components["schemas"]["UnadaptedSource"][];
            execution: components["schemas"]["UnadaptedVenue"][];
        };
        /** One data vendor Taji has no integration for, for one class. */
        UnadaptedSource: {
            /** One of `classes`. */
            class: string;
            /** Always `not measured`: no doc of ours measures a vendor Taji has no integration for. */
            measured: string;
            offered_data: (components["schemas"]["OfferedData"] | null);
            /** The vendor's word, which is no `ProviderId`. */
            provider: string;
        };
        /** One venue Taji has no integration for, for one class. */
        UnadaptedVenue: {
            /** One of `classes`. */
            class: string;
            /** Always `not measured`: no doc of ours measures a vendor Taji has no integration for. */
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
        /** One file the Taji pane and a fork's version taken from it hold differently. */
        UpstreamChange: {
            /** Its text in the pane now, the fork's id filled; `null` where the pane lacks it. */
            now: (string | null);
            /** Relative to the plugin's directory, `/` between parts. */
            path: string;
            /** Its text in the fork's version taken from the pane; `null` where that version lacks it. */
            was: (string | null);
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
            /** `touchid` (macOS, `taji-unlock` beside the kernel binary) or `hello` (Windows Hello, Windows 11 24H2 or later), where this device can seal and open the vault (probed once at boot); `null` before then, on Linux, or with no sensor or helper. */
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
        /** What one venue trades of one class, off what Taji's integrations of it declare. */
        VenueCoverage: {
            /** The handles of the venue's `link.accounts` rows reading `approved: true`. */
            approved: string[];
            /** One of `classes`. */
            class: string;
            /** The order constraint words Taji sends the venue. */
            constraints: (string[] | null);
            /** Whether Taji reads the venue's data. */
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
            /** Whether Taji sends the venue multi-leg options. */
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
            /** Whether Taji sends orders in the class; `null` on the `index` row, which routes no order, as is every cell that reads the declaration. */
            trade: (boolean | null);
            /** Whether Taji sends orders in the class and nobody has placed one live yet. */
            unplaced: boolean;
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
         * venue does not say (a multi-leg parent, a notional order).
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
        Verdict: ("usual" | "more_often" | "less_often");
        /**
         * Vertical time line — spans the full visible price range at a fixed time.
         * `anchor` is a `time_only` anchor.
         */
        VerticalV1: {
            /** The moment the line sits at, as a time-only anchor (`{"kind":"time_only","time":<utc_seconds>}`). The line spans the full visible price range. */
            anchor: components["schemas"]["Anchor"];
        };
        /**
         * A run's view: an answer floating over the desk (`GET
         * /read/desk/<id>/layout`'s `answers`), a `taji.card` on the last study and
         * its table with the recipe's layers leased on the focused chart, else a
         * `taji.table` on the last table.
         */
        View: {
            /** Its id, which `focus_pane`, `close_pane`, `set_props` and `keep` take. */
            pane: number;
        };
        /**
         * What a press does. None sends a message or an order: `ask_draft` and
         * `stage_draft` leave a draft for the person to send.
         */
        ViewAction: ({
            /** The param's name. */
            param: string;
            type: "set_param";
            /** One the param takes. */
            value: components["schemas"]["ParamValue"];
        } | {
            symbol: components["schemas"]["ViewSymbol"];
            type: "set_symbol";
        } | {
            /** What it says. */
            text: string;
            type: "ask_draft";
        } | {
            /** The entry price, a decimal above zero, or `$<param>` of a `number` param. */
            price: (string | null);
            /** A decimal above zero, or `$<param>` of a `number` param. */
            qty: (string | null);
            side: components["schemas"]["ViewSide"];
            symbol: components["schemas"]["ViewSymbol"];
            type: "stage_draft";
        });
        /** One figure: a column of a product's latest row, or of the row the enclosing `repeat` is at. */
        ViewBinding: {
            /** The served column's name. */
            column: string;
            /** Its word, `bars` or `<plugin>.<name>`; the `repeat`'s row when unset. */
            product: (string | null);
            /** Its query words, `symbols` among them; `$<param>` in one is that param's value. */
            words: { [key: string]: string };
        };
        /** One figure of a `text`. */
        ViewFigure: {
            /** How it prints; as served when unset. */
            format: (components["schemas"]["Format"] | null);
            value: components["schemas"]["ViewBinding"];
        };
        /** One named price of a view's `levels` or `candles`. */
        ViewLevel: {
            /** The price's name. */
            label: string;
            tone: components["schemas"]["LevelTone"];
            value: components["schemas"]["ViewBinding"];
        };
        /** One part of a view. */
        ViewNode: ({
            children: components["schemas"]["ViewNode"][];
            dir: components["schemas"]["StackDir"];
            type: "stack";
        } | {
            children: components["schemas"]["ViewNode"][];
            /** As many as fit when unset. */
            columns: (number | null);
            type: "grid";
        } | {
            /** What a press does. */
            action: (components["schemas"]["ViewAction"] | null);
            children: components["schemas"]["ViewNode"][];
            /** Its heading; none when unset. */
            title: (string | null);
            type: "card";
        } | {
            children: components["schemas"]["ViewNode"][];
            /** The heading. */
            title: string;
            type: "section";
        } | {
            /** The control's words; the param's name when unset. */
            label: (string | null);
            /** The param's name. */
            param: string;
            type: "slider";
        } | {
            /** The control's words; the param's name when unset. */
            label: (string | null);
            /** The param's name. */
            param: string;
            type: "number_input";
        } | {
            /** The control's words; the param's name when unset. */
            label: (string | null);
            /** The param's name. */
            param: string;
            type: "segmented";
        } | {
            /** The control's words; the param's name when unset. */
            label: (string | null);
            /** The param's name. */
            param: string;
            type: "switch";
        } | {
            /** The control's words; the param's name when unset. */
            label: (string | null);
            /** The param's name. */
            param: string;
            type: "symbol_input";
        } | {
            /** At most 8, each by the name the text's braces hold. */
            figures: { [key: string]: components["schemas"]["ViewFigure"] };
            /** At most 500 characters: `{<name>}` prints that figure, `$<param>` that param as its control shows it. */
            text: string;
            type: "text";
        } | {
            /** What a press does. */
            action: (components["schemas"]["ViewAction"] | null);
            /** A signed figure beside it. */
            delta: (components["schemas"]["ViewBinding"] | null);
            delta_format: (components["schemas"]["Format"] | null);
            /** How it prints; as served when unset. */
            format: (components["schemas"]["Format"] | null);
            /** What the figure is. */
            label: string;
            type: "stat";
            value: components["schemas"]["ViewBinding"];
        } | {
            /** What a press does. */
            action: (components["schemas"]["ViewAction"] | null);
            /** How it prints; as served when unset. */
            format: (components["schemas"]["Format"] | null);
            type: "tick";
            value: components["schemas"]["ViewBinding"];
        } | {
            /** Drawn in order; empty, every served column in its order. */
            columns: components["schemas"]["DrawnColumn"][];
            /** The order rows are drawn in; `null`, as served. */
            sort: (components["schemas"]["Sort"] | null);
            source: components["schemas"]["ProductRead"];
            type: "table";
        } | {
            /** `options/payoff`, `GET /read/options/payoff` with these words. */
            source: components["schemas"]["ProductRead"];
            type: "payoff";
        } | {
            /** `options/surface`, `GET /read/options/surface` with these words. */
            source: components["schemas"]["ProductRead"];
            type: "smile";
        } | {
            /** `options/surface`, `GET /read/options/surface` with these words. */
            source: components["schemas"]["ProductRead"];
            type: "surface";
        } | {
            columns: components["schemas"]["DrawnColumn"][];
            source: components["schemas"]["ProductRead"];
            type: "paths";
        } | {
            /** The served column's name. */
            column: string;
            source: components["schemas"]["ProductRead"];
            type: "histogram";
        } | {
            /** One or two list columns: the first drawn left of the price axis, the second right. */
            columns: string[];
            line: (components["schemas"]["ProfileLine"] | null);
            marks: (components["schemas"]["Marks"] | null);
            /** A product whose latest row holds a `price` list, ascending, beside list columns. */
            source: components["schemas"]["ProductRead"];
            type: "profile";
        } | {
            levels: components["schemas"]["ViewLevel"][];
            price: components["schemas"]["ViewBinding"];
            type: "levels";
        } | {
            /** Prices drawn as lines across them, at most 4. */
            levels: components["schemas"]["ViewLevel"][];
            /** `bars` of one symbol, `GET /get/bars` with these words. */
            source: components["schemas"]["ProductRead"];
            type: "candles";
        } | {
            source: components["schemas"]["ProductRead"];
            /** Its bindings that name no product read the row. */
            template: components["schemas"]["ViewNode"];
            type: "repeat";
        });
        /** One choice of a `select` param. */
        ViewOption: {
            /** What the control shows; the value when unset. */
            label: (string | null);
            /** What the param becomes. */
            value: string;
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
        /** A named value: a word of a read, or a `text`, spells it `$<name>`. */
        ViewParam: ({
            /** Its value now. */
            default: number;
            /** The most it takes. */
            max: (number | null);
            /** The least it takes. */
            min: (number | null);
            /** Above zero. */
            step: (number | null);
            type: "number";
        } | {
            /** Its value now, one of the options'. */
            default: string;
            options: components["schemas"]["ViewOption"][];
            type: "select";
        } | {
            /** Its value now. */
            default: boolean;
            type: "toggle";
        } | {
            /** Its value now, an item as `equity:SPY`. */
            default: string;
            type: "symbol";
        });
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
            /** The chart style; the tick styles (`volume_footprint`, `tpo`, `session_volume_profile`) are refused: they need tick data. */
            style: (components["schemas"]["ChartStyle"] | null);
        };
        /** A `taji.view` pane's props: a tree of parts over kernel reads. */
        ViewProps: {
            /** Each named value a control sets, by name: a lowercase letter or `_`, then those and digits. */
            params: { [key: string]: components["schemas"]["ViewParam"] };
            root: components["schemas"]["ViewNode"];
            /** The head's words; the kind's label when unset. */
            title: (string | null);
            /** The version of this shape; 1 when unset. */
            v: (number | null);
        };
        /** One row of a view stream. */
        ViewRow: {
            /** The row as `…/account`'s `positions` row (the totals `{unrealized, day}`), the view's own figures; `null` a row closed. */
            body: unknown;
            /** `<account>/<symbol>`, or `<account>/*` the account's totals. */
            id: string;
        };
        /** A staged draft's side. */
        ViewSide: ("buy" | "sell");
        /** The symbol an action names. */
        ViewSymbol: (string | components["schemas"]["RowColumn"]);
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
        /** The time range a chart shows, `startUtc` to `endUtc`, both UTC seconds. */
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
        /** What `GET /read/voice` answers: one row per voice provider this build holds. */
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
        /** The delta-neutral order a volatility order's fill sends on the underlying. */
        VolHedge: {
            /** A `Market` or a `Limit`. */
            exec: components["schemas"]["Exec"];
        };
        /** The delta-neutral order a volatility order's fill sends on the underlying. */
        VolHedgeAsk: {
            /** A `Market` or a `Limit`. */
            exec: components["schemas"]["ExecAsk"];
        };
        /** What a volatility order's volatility is per. */
        VolPer: ("daily" | "annual");
        /**
         * The underlying's price a volatility order is computed off: the NBBO's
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
        /** A turn Taji started on an event, or one it did not start. */
        Wake: {
            /** The agent's id, as `GET /read/agent/adapters` lists it; `null` on a `skipped` row. */
            agent: (string | null);
            /** The Unix second Taji started it, or did not. */
            at_utc: number;
            /** The desk its chat is filed under. */
            desk: (string | null);
            /** Events of its subject folded into it, none started. */
            folded: number;
            /** 16 hex. */
            id: string;
            /** What happened: an alert's fire, a tool's fault or a strategy's hold. */
            kind: components["schemas"]["WakeKind"];
            /** Whether the user has opened it, or marked it read. */
            read: boolean;
            /** Its chat; `null` on a `skipped` row. */
            session: (string | null);
            /** Where its turn is: `running`, or how it ended; `skipped`, never started. */
            state: components["schemas"]["WakeState"];
            /** `desk/<desk>/watches/<id>`, `plugins/<id>` or `strategies/<key>`. */
            subject: string;
            /** The turn's line, at most 160 characters. */
            title: string;
            /** `failed`: the error; `skipped` and `stopped`: the reason; else `null`. */
            why: (string | null);
        };
        WakeKind: ("watch" | "fault" | "strategy");
        /** What `GET /read/agent/wakes` answers: the turns Taji started on an event, newest first. */
        WakeLog: {
            rows: components["schemas"]["Wake"][];
            /** The rows not `read`. */
            unread: number;
        };
        WakeState: (("running" | "done" | "failed" | "stopped") | "skipped");
        /** `POST /verb/agent/wakes/read`'s body: the rows read, every row when absent. */
        WakesRead: {
            /** The rows' `id`s; absent, every row. */
            ids?: (string[] | null);
        };
        /** What a modified order rested at before. */
        Was: {
            /** Its resting price; a decimal string. */
            price: (string | null);
            /** Its stop; a decimal string. */
            stop: (string | null);
        };
        /**
         * One alert the Desk holds: a level or an instant, its options, its state
         * and every fire. Each fire is also a desk note.
         */
        Watch: ({
            /** When the alert was made, UTC seconds. */
            added_utc: number;
            /** `None` is Open-ended. */
            expires_utc: (number | null);
            fires: components["schemas"]["Fired"][];
            /** The watch's id, a UUID. */
            id: string;
            /**
             * The text a fire carries; empty carries the default, as
             * `<SYM> Crossing 778.10` or `Time alert`.
             */
            message: string;
            /** The alert's own name, `None` for none. */
            name: (string | null);
            notify: components["schemas"]["Notify"];
            state: components["schemas"]["WatchState"];
            /**
             * A table value's condition as last judged; persisted, so a restart
             * neither refires nor misses. `None` on any other.
             */
            tool?: (components["schemas"]["ToolJudged"] | null);
            trigger: components["schemas"]["Repeat"];
        } | ({
            /**
             * At most one, a price or a move: a drawing or an indicator
             * condition is the first.
             */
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
        /**
         * A watchlist column after the symbol: a figure, else a column added off a
         * product or a stored table, read on the row's symbol.
         */
        WatchColumn: (components["schemas"]["WatchFigure"] | {
            product: components["schemas"]["ProductColumn"];
        } | {
            tool: components["schemas"]["ToolColumn"];
        });
        /**
         * A watchlist column after the symbol: a figure, else a column added off a
         * product or a stored table, read on the row's symbol.
         */
        WatchColumnAsk: (components["schemas"]["WatchFigure"] | {
            product: components["schemas"]["ProductColumnAsk"];
        } | {
            tool: components["schemas"]["ToolColumnAsk"];
        });
        /** A watchlist figure after the symbol, declared in the standard order. */
        WatchFigure: (("last" | "change" | "change_pct" | "volume") | "ext");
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
        /**
         * What an alert fires on: a symbol's price on a condition, and on
         * `and`'s too when it holds one (both on the same poll), over `interval`'s
         * bars when a condition moves; or an instant on a session calendar.
         */
        WatchTrigger: (({
            /**
             * At most one, a price or a move: a drawing or an indicator
             * condition is the first.
             */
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
        /**
         * What an alert fires on: a symbol's price on a condition, and on
         * `and`'s too when it holds one (both on the same poll), over `interval`'s
         * bars when a condition moves; or an instant on a session calendar.
         */
        WatchTriggerAsk: (({
            /**
             * At most one, a price or a move: a drawing or an indicator
             * condition is the first.
             */
            and?: components["schemas"]["ConditionAsk"][];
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
            of: components["schemas"]["OperandAsk"];
            price?: (components["schemas"]["OperandAsk"] | null);
            upper?: (components["schemas"]["OperandAsk"] | null);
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
            fire: components["schemas"]["AlertFireAsk"];
        });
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
            /**
             * One per added column, in `columns`' order: a product column's newest
             * row knowable now, read each minute; a tool column's cell in its stored
             * table. `null` for no row, a null cell or a refused read, never zero.
             */
            added: (components["schemas"]["TableCell"] | null)[];
            /**
             * One per added column, in `columns`' order: why a product column's read
             * was refused, in the hub's words, where its cell holds no row; `null`
             * otherwise.
             */
            added_refused: (string | null)[];
            /** `session_close` (else `last`) less `prev_close`. */
            change: (string | null);
            /** `change` in percent. */
            change_pct: (string | null);
            /** The symbol's class word, `null` for an item with none. */
            class: (string | null);
            /** The figures above Taji worked out, by name: every one but `last` and a `volume` the quote states. */
            computed: string[];
            /** `last - session_close` where the symbol trades past that close (an equity or option: an index has one session). */
            ext_change: (string | null);
            /** `ext_change` in percent. */
            ext_change_pct: (string | null);
            /** What the chart node's `view` carries as `instrument`. */
            instrument: components["schemas"]["InstrumentSpec"];
            /** The newest price off the hub's quote upstream on the symbol (the watches' one). */
            last: (string | null);
            /** The quote day's previous close, Taji's: the trading day before's daily bar. */
            prev_close: (string | null);
            /** Why no provider streams it, `null` while one does. */
            refused: (string | null);
            /** The session's regular close once it ended, an equity's, option's or index's alone. */
            session_close: (string | null);
            /** The provider word streaming the symbol, `null` while none does. */
            source: (string | null);
            /** The item, `kind:key`. */
            symbol: string;
            /** The day's so far as the quote states it, else the session's minutes', else the latest daily bar's through `get/bars`, none bought. */
            volume: (string | null);
        };
        /**
         * What the watchlist keeps beside the active list's rows. Every field
         * defaults to the standard set, so a `desk.json` written before it reads as it
         * was.
         */
        Watchlists: {
            /**
             * The figures each row shows after its symbol, in the standard order,
             * then the added columns in the order added.
             */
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
        /**
         * What the watchlist keeps beside the active list's rows. Every field
         * defaults to the standard set, so a `desk.json` written before it reads as it
         * was.
         */
        WatchlistsAsk: {
            /**
             * The figures each row shows after its symbol, in the standard order,
             * then the added columns in the order added.
             */
            columns: components["schemas"]["WatchColumnAsk"][];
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
            shelved?: components["schemas"]["ShelvedListAsk"][];
            show: components["schemas"]["SymbolDisplay"];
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
         * How a level alert compares the spot with its price, the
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
            /** `taji ui`'s flags: `--background`, `--gl`, `--form <form>`, `--target <desk_id>/<name>`. */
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
            /**
             * The Windows update this machine lacks to confine a process plugin or
             * Python source, which it refuses until then; `null` wherever it has it,
             * always off Windows.
             */
            floor: (components["schemas"]["FloorGap"] | null);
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
            /**
             * `^[a-z_]+$`; a product's own, none of the words every read takes
             * (`symbols`, `from`, `to`, `limit`, ...).
             */
            name: string;
            /** What the word's value is. */
            type: components["schemas"]["WordType"];
            /** A `string` word's choices, 1 to 32 distinct, `default` one of them. */
            values?: (string[] | null);
        };
        /** A word's value type. */
        WordType: ("int" | "float" | "bool" | "string");
        /** A playbook whole, flat, as a file holds it and `Playbook` reads back. */
        Written: {
            /** The view's layout. */
            card: unknown;
            /** The desk it builds in one pass. */
            desk: (components["schemas"]["RecipeDesk"] | null);
            /** Its id, and its file's stem. */
            id: string;
            /** What the kept tool does; alerts worth offering. */
            keep: string;
            /** What the answer must never state. */
            never: string;
            /** The one-line note of the version a write stores, ≤ 1 KiB; never in the file. */
            note?: string;
            /** Each param by name; one with no default the run must give. */
            params: { [key: string]: components["schemas"]["Param"] };
            /** The question it answers. */
            question: string;
            /** What the answer must state, gaps included. */
            say: string;
            /** Run in order. */
            steps: components["schemas"]["RecipeStep"][];
            /** Which questions it answers, and which it does not. */
            when: string;
        };
        /** A playbook whole, flat, as a file holds it and `Playbook` reads back. */
        WrittenAsk: {
            /** The view's layout. */
            card: unknown;
            /** The desk it builds in one pass. */
            desk: (components["schemas"]["RecipeDeskAsk"] | null);
            /** Its id, and its file's stem. */
            id: string;
            /** What the kept tool does; alerts worth offering. */
            keep: string;
            /** What the answer must never state. */
            never: string;
            /** The one-line note of the version a write stores, ≤ 1 KiB; never in the file. */
            note?: string;
            /** Each param by name; one with no default the run must give. */
            params: { [key: string]: components["schemas"]["ParamAsk"] };
            /** The question it answers. */
            question: string;
            /** What the answer must state, gaps included. */
            say: string;
            /** Run in order. */
            steps: components["schemas"]["RecipeStepAsk"][];
            /** Which questions it answers, and which it does not. */
            when: string;
        };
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

/** Kernel constants a client reads rather than restates. */
export const consts = {
    /** The instances a layer may draw. */
    maxLayerInstances: 500000,
} as const;
