//! The route table atop `src/wire/mod.rs` against a headless kernel's wire,
//! both ways: every `GET` the table lists answers (not 404), and every route
//! it once listed, or the code once served, is 404. The dispatch side, every
//! literal the dispatchers match being in the table, is
//! `wire::tests::every_dispatched_route_literal_is_in_the_header`.

const KERNEL: &str = env!("CARGO_BIN_EXE_taji");

mod header;
mod kernel;

use header::header_gets;
use kernel::Kernel;

fn boot() -> Kernel {
    Kernel::boot(
        KERNEL.as_ref(),
        tempfile::tempdir().unwrap(),
        |_| {},
        |kernel| kernel.status("GET", "/held?product=bars") == Some(200),
    )
}

impl Kernel {
    /// A Desk the kernel holds, opened here: a fresh state dir has none.
    fn desk(&self) -> String {
        let (code, body) = self
            .ask("POST", "/verb/desks/new", r#"{"name":"routes"}"#)
            .expect("desks/new answers");
        let body = String::from_utf8_lossy(&body);
        assert_eq!(code, 200, "{body}");
        body.split("\"desk\":\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .unwrap_or_else(|| panic!("no desk id in {body}"))
            .to_string()
    }

    fn status(&self, method: &str, path: &str) -> Option<u16> {
        self.ask(method, path, "{}").map(|(code, _)| code)
    }
}

/// Header routes that answer 404 on a fresh kernel for a reason of their own,
/// each with that reason.
const PENDING: &[(&str, &str)] = &[];

#[test]
fn heavy_every_get_the_header_lists_is_served() {
    let kernel = boot();
    let desk = kernel.desk();
    let routes = header_gets(&desk);
    assert!(routes.len() > 40, "{routes:?}");
    let missing: Vec<String> = routes
        .iter()
        .filter(|route| kernel.status("GET", route) == Some(404))
        .filter(|route| !PENDING.iter().any(|(word, _)| word == route))
        .cloned()
        .collect();
    assert!(missing.is_empty(), "listed, answered 404: {missing:#?}");
    let served: Vec<String> = PENDING
        .iter()
        .filter(|(word, _)| kernel.status("GET", word) != Some(404))
        .map(|(word, slice)| format!("{word} ({slice}) is served: drop it from PENDING"))
        .collect();
    assert!(served.is_empty(), "{served:#?}");
}

/// Routes the wire once had: the `/read/data/` forms, the chart's bars node
/// and visible-bars verb, the change feed, the calendar
/// and option-chain products.
#[test]
fn heavy_the_deleted_routes_are_404_on_the_wire() {
    let kernel = boot();
    let desk = kernel.desk();
    let gone = [
        ("GET", "/read/data/providers".to_string()),
        ("GET", "/read/data/option_chains".to_string()),
        ("GET", "/read/data/bars".to_string()),
        ("GET", "/read/data/quotes".to_string()),
        ("GET", "/read/data/held".to_string()),
        ("POST", "/verb/data/fetch".to_string()),
        ("GET", "/changes".to_string()),
        ("GET", format!("/read/desk/{desk}/chart/bars")),
        ("POST", format!("/verb/desk/{desk}/chart/get_visible_bars")),
        ("GET", "/get/calendar?class=equity".to_string()),
        ("GET", "/get/option_chains".to_string()),
    ];
    for (method, path) in gone {
        assert_eq!(kernel.status(method, &path), Some(404), "{method} {path}");
    }
}

/// The kernel is exactly its own: the root's keys and the plugins it
/// composes are these lists, so a key or plugin added elsewhere is not here.
#[test]
fn heavy_the_root_and_the_plugins_are_exactly_opens() {
    let kernel = boot();
    let (code, root) = kernel.ask("GET", "/", "").expect("the root answers");
    let root: serde_json::Value = serde_json::from_slice(&root).expect("the root's JSON");
    assert_eq!(code, 200, "{root}");
    let mut keys: Vec<&str> = root
        .as_object()
        .expect("the root is an object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ROOT_KEYS, "{root}");
    let (code, plugins) = kernel
        .ask("GET", "/read/plugins", "")
        .expect("the plugins answer");
    let plugins: serde_json::Value = serde_json::from_slice(&plugins).expect("the plugins' JSON");
    assert_eq!(code, 200, "{plugins}");
    let mut ids: Vec<&str> = plugins
        .as_array()
        .expect("the plugins are an array")
        .iter()
        .map(|row| row["id"].as_str().expect("a plugin's id"))
        .collect();
    ids.sort_unstable();
    // `taji_open::kernel` registers iMessage on macOS alone.
    let want: Vec<&str> = PLUGIN_IDS
        .into_iter()
        .filter(|id| cfg!(target_os = "macos") || *id != "imessage")
        .collect();
    assert_eq!(ids, want, "{plugins}");
}

const ROOT_KEYS: [&str; 12] = [
    "active", "agent", "busy", "data", "desk", "desks", "link", "plugins", "trading", "ui",
    "update", "version",
];
const PLUGIN_IDS: [&str; 27] = [
    "alpaca",
    "bitstamp",
    "cboe-daily",
    "coinbase",
    "databento",
    "discord",
    "edgar",
    "fred",
    "gemini",
    "ibkr",
    "imessage",
    "indicators",
    "kraken",
    "massive",
    "openai",
    "robinhood-agentic",
    "robinhood-web",
    "schwab",
    "slack",
    "ssga",
    "tailscale",
    "taji",
    "tradestation",
    "tradovate",
    "unusual-whales",
    "webhook",
    "yahoo",
];

/// What the plugin's own build seats, as the kernel's registry reads it.
fn robinhood_web_facts() -> &'static taji_plugin::vendor::Facts {
    use taji_plugin::Plugin as _;
    let mut build = taji_plugin::Build::new(taji_plugin::Post::new(|_| {}));
    taji_robinhood_web::Plugin.build(&mut build);
    (build.sources[0])().facts()
}

/// The harness's default switches off every source the build seats on no key,
/// so a keyless source added later reaches no test's network: this table is
/// every source the build seats (`Ties.seat`), and the keyless among it are the
/// harness's.
#[test]
fn the_harness_switches_off_every_keyless_source() {
    let facts: [&taji_plugin::vendor::Facts; 18] = [
        &taji_alpaca::source::FACTS,
        &cboe_daily::source::FACTS,
        &ssga::source::FACTS,
        &taji_coinbase::source::FACTS,
        &taji_kraken::source::FACTS,
        &taji_bitstamp::source::FACTS,
        &taji_massive::source::FACTS,
        &taji_unusual_whales::source::FACTS,
        &taji_fred::source::FACTS,
        &taji_databento::source::FACTS,
        &taji_robinhood::source::FACTS,
        robinhood_web_facts(),
        &taji_schwab::source::FACTS,
        &taji_yahoo::source::FACTS,
        &taji_edgar::source::FACTS,
        &taji_ibkr::source::FACTS,
        &taji_tradovate::source::FACTS,
        &taji_tradestation::source::FACTS,
    ];
    let mut ids: Vec<&str> = facts.iter().map(|f| f.id).collect();
    let mut seated = taji_open_ties::BUILD.seat.to_vec();
    ids.sort_unstable();
    seated.sort_unstable();
    assert_eq!(
        ids, seated,
        "a source the build seats is missing from the table"
    );
    let mut keyless: Vec<&str> = facts
        .iter()
        .filter(|f| f.seat.keyless())
        .map(|f| f.id)
        .collect();
    let mut off = kernel::KEYLESS.to_vec();
    keyless.sort_unstable();
    off.sort_unstable();
    assert_eq!(keyless, off);
}

/// nextest kills a test at `period` x `terminate-after`; a backstop past that
/// kill never prints its kernel's log.
#[test]
fn the_backstop_fires_before_nextest_kills_the_test() {
    let config = include_str!("../../../../.config/nextest.toml");
    let line = config
        .lines()
        .find(|line| line.starts_with("slow-timeout"))
        .expect("nextest.toml sets slow-timeout");
    let number = |key: &str| -> u64 {
        let rest = line
            .split(key)
            .nth(1)
            .unwrap_or_else(|| panic!("{key} in {line}"));
        let digits: String = rest
            .chars()
            .skip_while(|c| !c.is_ascii_digit())
            .take_while(char::is_ascii_digit)
            .collect();
        digits.parse().unwrap()
    };
    let kill = std::time::Duration::from_secs(number("period") * number("terminate-after"));
    let backstop = kernel::HANG;
    assert!(backstop < kill, "{backstop:?} >= {kill:?}");
}

/// A kernel that dies before its wire answers fails the boot at once, with its
/// logs, rather than at the backstop: `TAJI_SYMBOL` that is no symbol exits 2.
#[test]
#[should_panic(expected = "exited")]
fn heavy_a_kernel_that_exits_fails_the_boot_at_once() {
    Kernel::boot(
        KERNEL.as_ref(),
        tempfile::tempdir().unwrap(),
        |command| {
            command.env("TAJI_SYMBOL", "nonsense");
        },
        |_| true,
    );
}

/// A peer that takes the request and never answers is no answer once the
/// bound passes, not a hang.
#[test]
fn a_peer_that_never_answers_is_no_answer() {
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let root = tempfile::tempdir().unwrap();
    // Only the port is under test; the child exits at once.
    let child = kernel::command(KERNEL.as_ref(), root.path())
        .env("TAJI_SYMBOL", "nonsense")
        .spawn()
        .unwrap();
    let kernel = Kernel {
        child,
        port: silent.local_addr().unwrap().port(),
        token: String::new(),
        root,
    };
    let asked = kernel.ask_within(std::time::Duration::from_millis(200), "", "GET", "/", "");
    assert_eq!(asked, None);
}

/// The real binary's composition holds the scopes: the agent's token is 403
/// `scope` on an account's approvals switch the wire token reaches, and a verb nothing serves
/// is 404 `unknown_route` on either.
#[test]
fn heavy_the_agent_token_is_refused_what_the_wire_token_may_call() {
    let mut kernel = boot();
    let wire = kernel.token.clone();
    let agent = std::fs::read_to_string(kernel.root.path().join("state/agent-token"))
        .expect("the agent's token")
        .trim()
        .to_string();
    assert_ne!(agent, wire);
    let approvals = |kernel: &Kernel| {
        let (code, body) = kernel
            .ask(
                "POST",
                "/verb/link/accounts/taji_sim/approvals",
                r#"{"on":true}"#,
            )
            .expect("approvals answers");
        (code, String::from_utf8_lossy(&body).into_owned())
    };
    let nope = |kernel: &Kernel| {
        let (code, body) = kernel
            .ask("POST", "/verb/nope/nope", "{}")
            .expect("nope answers");
        (code, String::from_utf8_lossy(&body).into_owned())
    };
    kernel.token = agent;
    let (code, body) = approvals(&kernel);
    assert_eq!(code, 403, "{body}");
    assert!(body.contains("\"error\":\"scope\""), "{body}");
    let (code, body) = nope(&kernel);
    assert_eq!(code, 404, "{body}");
    assert!(body.contains("\"error\":\"unknown_route\""), "{body}");
    kernel.token = wire;
    let (code, body) = approvals(&kernel);
    assert_eq!(code, 200, "{body}");
    let (code, body) = nope(&kernel);
    assert_eq!(code, 404, "{body}");
    assert!(body.contains("\"error\":\"unknown_route\""), "{body}");
}

/// The real binary's one-click door reads the kernel's own setting: a flagged
/// place is 409 `one_click_off` while `taji.trading.one_click` is unset, and
/// once `ui/settings/set` turns it on the same send reaches the draft.
#[test]
fn heavy_a_one_click_place_waits_on_the_kernels_setting() {
    let kernel = boot();
    let place = |kernel: &Kernel| {
        let (code, body) = kernel
            .ask(
                "POST",
                "/verb/trading/taji_sim/draft/place",
                r#"{"one_click":true}"#,
            )
            .expect("the place answers");
        (code, String::from_utf8_lossy(&body).into_owned())
    };
    let (code, body) = place(&kernel);
    assert_eq!(code, 409, "{body}");
    assert!(body.contains("\"error\":\"one_click_off\""), "{body}");
    let (code, body) = kernel
        .ask(
            "POST",
            "/verb/ui/settings/set",
            r#"{"key":"taji.trading","value":{"one_click":true}}"#,
        )
        .expect("the set answers");
    assert_eq!(code, 200, "{}", String::from_utf8_lossy(&body));
    let (code, body) = place(&kernel);
    assert!(!body.contains("one_click_off"), "{code} {body}");
}
