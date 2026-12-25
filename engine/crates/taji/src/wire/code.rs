//! Every refusal code the kernel answers, each with its one HTTP status: a
//! refusal is built from a [`Code`], so a code and its status cannot drift
//! apart, and `schema RefusalCode` publishes the set. A plugin's refusal keeps
//! its own code and status ([`super::answers::PluginRefusal`]).

use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::{Serialize, Serializer};

macro_rules! codes {
    ($($status:literal => { $($code:ident = $wire:literal,)* },)*) => {
        /// A refusal's `error`.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Code {
            $($($code,)*)*
        }

        impl Code {
            /// Every code, by status.
            pub const ALL: &[Code] = &[$($(Code::$code,)*)*];

            /// The HTTP status it is answered with.
            #[must_use]
            pub const fn status(self) -> u16 {
                match self {
                    $($(Code::$code)|* => $status,)*
                }
            }

            /// Its wire word.
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $($(Code::$code => $wire,)*)*
                }
            }
        }
    };
}

codes! {
    400 => {
        Action = "action",
        Alias = "alias",
        Approved = "approved",
        AtUtc = "at_utc",
        BadAgent = "bad_agent",
        BadArgs = "bad_args",
        BadAsk = "bad_ask",
        BadColumn = "bad_column",
        BadConfig = "bad_config",
        BadDesk = "bad_desk",
        BadDevice = "bad_device",
        BadProps = "bad_props",
        BadRecipe = "bad_recipe",
        BadSession = "bad_session",
        Class = "class",
        Content = "content",
        Continuous = "continuous",
        Current = "current",
        DataBudget = "data_budget",
        Edit = "edit",
        Env = "env",
        Fields = "fields",
        Hours = "hours",
        Id = "id",
        Ids = "ids",
        Images = "images",
        Kind = "kind",
        Lookahead = "lookahead",
        Mentions = "mentions",
        Name = "name",
        NoProps = "no_props",
        On = "on",
        Option = "option",
        Password = "password",
        Q = "q",
        Reads = "reads",
        Source = "source",
        TargetFrom = "target_from",
        Text = "text",
        Title = "title",
        TooMany = "too_many",
        Upgrade = "upgrade",
        Url = "url",
        Value = "value",
        Venue = "venue",
        WrongClass = "wrong_class",
    },
    401 => {
        Code = "code",
        Login = "login",
        Passkey = "passkey",
        Token = "token",
        Unauthorized = "unauthorized",
    },
    402 => {
        Budget = "budget",
    },
    403 => {
        Hand = "hand",
        NotForkable = "not_forkable",
        Origin = "origin",
        PluginDisabled = "plugin_disabled",
        ReportsOff = "reports_off",
        Scope = "scope",
        Secret = "secret",
        StateDir = "state_dir",
    },
    404 => {
        Account = "account",
        Chat = "chat",
        Desk = "desk",
        Device = "device",
        Field = "field",
        Flow = "flow",
        Layout = "layout",
        List = "list",
        NoApproval = "no_approval",
        NoBinding = "no_binding",
        NoCapture = "no_capture",
        NoChannel = "no_channel",
        NoCode = "no_code",
        NoDataset = "no_dataset",
        NoExpiry = "no_expiry",
        NoGroup = "no_group",
        NoNode = "no_node",
        NoPane = "no_pane",
        NoPlan = "no_plan",
        NoProduct = "no_product",
        NoVerb = "no_verb",
        NotFound = "not_found",
        NotListed = "not_listed",
        Note = "note",
        Pane = "pane",
        Proposal = "proposal",
        Provider = "provider",
        Queued = "queued",
        Report = "report",
        Request = "request",
        Series = "series",
        Session = "session",
        Sound = "sound",
        Step = "step",
        Symbol = "symbol",
        Task = "task",
        Unknown = "unknown",
        UnknownPane = "unknown_pane",
        UnknownRoute = "unknown_route",
        UnknownSplit = "unknown_split",
        Version = "version",
        Wake = "wake",
        Watch = "watch",
    },
    405 => {
        NotAProxy = "not_a_proxy",
    },
    409 => {
        AccountRequired = "account_required",
        AlreadySealed = "already_sealed",
        Ambiguous = "ambiguous",
        Arming = "arming",
        Base = "base",
        Bounds = "bounds",
        BudgetUnset = "budget_unset",
        Busy = "busy",
        Callback = "callback",
        Cancelled = "cancelled",
        Captcha = "captcha",
        Changed = "changed",
        Claim = "claim",
        ClassRequired = "class_required",
        ClassUnsupported = "class_unsupported",
        ClientId = "client_id",
        Closing = "closing",
        Consent = "consent",
        Declined = "declined",
        Denied = "denied",
        DeviceInvalid = "device_invalid",
        DeviceUnavailable = "device_unavailable",
        DraftOccupied = "draft_occupied",
        Duplicate = "duplicate",
        Editing = "editing",
        EnvMismatch = "env_mismatch",
        Exchange = "exchange",
        Expired = "expired",
        ExtendedBracket = "extended_bracket",
        FetchFirst = "fetch_first",
        Fetching = "fetching",
        Flat = "flat",
        Full = "full",
        Gateway = "gateway",
        Halted = "halted",
        Held = "held",
        HeldExits = "held_exits",
        HistoryLoading = "history_loading",
        HoldsExits = "holds_exits",
        HoldsSecret = "holds_secret",
        Idle = "idle",
        InFlight = "in_flight",
        Incapable = "incapable",
        Installed = "installed",
        InvalidKey = "invalid_key",
        Journal = "journal",
        Key = "key",
        LastLayout = "last_layout",
        Linking = "linking",
        ListFull = "list_full",
        ListShown = "list_shown",
        LiveClosed = "live_closed",
        LiveGrant = "live_grant",
        LiveIntent = "live_intent",
        Locked = "locked",
        Manifest = "manifest",
        ManyAgentic = "many_agentic",
        Method = "method",
        MoveFirst = "move_first",
        Moved = "moved",
        NoAccounts = "no_accounts",
        NoAgent = "no_agent",
        NoAgentic = "no_agentic",
        NoBasis = "no_basis",
        NoDesk = "no_desk",
        NoDevice = "no_device",
        NoFeed = "no_feed",
        NoImages = "no_images",
        NoMultiplier = "no_multiplier",
        NoRoom = "no_room",
        NoRoute = "no_route",
        NoSessions = "no_sessions",
        NoSource = "no_source",
        NoSpot = "no_spot",
        NoWindow = "no_window",
        Node = "node",
        NotActive = "not_active",
        NotAdoptable = "not_adoptable",
        NotBound = "not_bound",
        NotByHand = "not_by_hand",
        NotComparable = "not_comparable",
        NotConfirmed = "not_confirmed",
        NotHalted = "not_halted",
        NotInstalled = "not_installed",
        NotLive = "not_live",
        NotOpen = "not_open",
        NotReopenable = "not_reopenable",
        NotRunning = "not_running",
        NotSealed = "not_sealed",
        NotSighted = "not_sighted",
        NotSignedIn = "not_signed_in",
        NotWorking = "not_working",
        Parked = "parked",
        PartlyFilled = "partly_filled",
        NothingStaged = "nothing_staged",
        NothingToCompare = "nothing_to_compare",
        OneClickOff = "one_click_off",
        Penalized = "penalized",
        PopupOpen = "popup_open",
        Port = "port",
        Queue = "queue",
        Reach = "reach",
        ReasonRequired = "reason_required",
        Record = "record",
        Redirect = "redirect",
        Refused = "refused",
        RegisterRefused = "register_refused",
        Rejected = "rejected",
        ReportUrl = "report_url",
        Rev = "rev",
        Seam = "seam",
        Sent = "sent",
        Settling = "settling",
        StaleDraft = "stale_draft",
        Starting = "starting",
        State = "state",
        Stateless = "stateless",
        StillHalted = "still_halted",
        Stopped = "stopped",
        StorageFailed = "storage_failed",
        StoredOlder = "stored_older",
        Superseded = "superseded",
        ThroughMarket = "through_market",
        Unlinked = "unlinked",
        Unsealed = "unsealed",
        Unsupported = "unsupported",
        Vault = "vault",
        VaultBusy = "vault_busy",
        VaultLocked = "vault_locked",
        VenueClosed = "venue_closed",
        Write = "write",
        WrongAgent = "wrong_agent",
        WrongPassword = "wrong_password",
    },
    410 => {
        AgentQuit = "agent_quit",
        CursorExpired = "cursor_expired",
        Lapsed = "lapsed",
    },
    413 => {
        Image = "image",
        Mention = "mention",
        TooLarge = "too_large",
    },
    415 => {
        NotText = "not_text",
    },
    421 => {
        Host = "host",
    },
    422 => {
        Check = "check",
        Compile = "compile",
        Fault = "fault",
        IntentIdReused = "intent_id_reused",
        NoReplay = "no_replay",
        NotLinked = "not_linked",
        NotMacos = "not_macos",
        TooManyRows = "too_many_rows",
    },
    429 => {
        ApprovalsFull = "approvals_full",
        RateLimited = "rate_limited",
    },
    431 => {
        HeadTooLarge = "head_too_large",
    },
    500 => {
        Checker = "checker",
        Internal = "internal",
        Io = "io",
        NoWindowBuild = "no_window_build",
        Panicked = "panicked",
        Registration = "registration",
        Restore = "restore",
        Rows = "rows",
        Spawn = "spawn",
        Store = "store",
        Unknowable = "unknowable",
        Unsaved = "unsaved",
    },
    501 => {
        NoBundle = "no_bundle",
        NoRegister = "no_register",
        NotServed = "not_served",
    },
    502 => {
        Agent = "agent",
        Artifact = "artifact",
        Channel = "channel",
        Config = "config",
        Mode = "mode",
        NoChain = "no_chain",
        Register = "register",
        Registry = "registry",
        Remote = "remote",
        SendFailed = "send_failed",
        Signature = "signature",
        Start = "start",
        Unreachable = "unreachable",
        Vendor = "vendor",
        Voice = "voice",
    },
    503 => {
        AppGone = "app_gone",
        Network = "network",
        NoAnswer = "no_answer",
        NoRegistry = "no_registry",
        NotReady = "not_ready",
    },
    504 => {
        Capture = "capture",
        StartTimeout = "start_timeout",
        Timeout = "timeout",
    },
}

impl Code {
    /// The code `word` spells, if any.
    #[must_use]
    pub fn parse(word: &str) -> Option<Code> {
        Code::ALL.iter().copied().find(|code| code.as_str() == word)
    }
}

impl From<&taji_trading::GroupRefusal> for Code {
    fn from(refusal: &taji_trading::GroupRefusal) -> Self {
        use taji_trading::GroupRefusal;
        match refusal {
            GroupRefusal::BadAsk(_) => Code::BadAsk,
            GroupRefusal::NoGroup(_) => Code::NoGroup,
            GroupRefusal::Declined(_) => Code::Declined,
            GroupRefusal::Refused(_) => Code::Refused,
            GroupRefusal::Unsaved(_) => Code::Unsaved,
        }
    }
}

impl From<taji_trading::Word> for Code {
    fn from(word: taji_trading::Word) -> Self {
        use taji_trading::Word;
        match word {
            Word::Account => Code::Account,
            Word::Alias => Code::Alias,
            Word::Arming => Code::Arming,
            Word::ClassRequired => Code::ClassRequired,
            Word::ClassUnsupported => Code::ClassUnsupported,
            Word::Halted => Code::Halted,
            Word::LiveIntent => Code::LiveIntent,
            Word::Locked => Code::Locked,
            Word::Moved => Code::Moved,
            Word::NoBasis => Code::NoBasis,
            Word::NotAdoptable => Code::NotAdoptable,
            Word::NotConfirmed => Code::NotConfirmed,
            Word::NotHalted => Code::NotHalted,
            Word::NotLive => Code::NotLive,
            Word::NotOpen => Code::NotOpen,
            Word::NotSighted => Code::NotSighted,
            Word::NotWorking => Code::NotWorking,
            Word::PartlyFilled => Code::PartlyFilled,
            Word::ReasonRequired => Code::ReasonRequired,
            Word::Rev => Code::Rev,
            Word::StaleDraft => Code::StaleDraft,
            Word::StillHalted => Code::StillHalted,
            Word::ThroughMarket => Code::ThroughMarket,
            Word::Write => Code::Write,
        }
    }
}

impl From<taji_plugin::vendor::LinkRefusal> for Code {
    fn from(word: taji_plugin::vendor::LinkRefusal) -> Self {
        use taji_plugin::vendor::LinkRefusal as L;
        match word {
            L::Captcha => Code::Captcha,
            L::ClientId => Code::ClientId,
            L::EnvMismatch => Code::EnvMismatch,
            L::Exchange => Code::Exchange,
            L::Gateway => Code::Gateway,
            L::InvalidKey => Code::InvalidKey,
            L::Key => Code::Key,
            L::ManyAgentic => Code::ManyAgentic,
            L::Method => Code::Method,
            L::NoAccounts => Code::NoAccounts,
            L::NoAgentic => Code::NoAgentic,
            L::NotRunning => Code::NotRunning,
            L::Penalized => Code::Penalized,
            L::Record => Code::Record,
            L::RegisterRefused => Code::RegisterRefused,
            L::Unreachable => Code::Unreachable,
        }
    }
}

impl std::fmt::Display for Code {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Serialize for Code {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl JsonSchema for Code {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Code".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        let words: Vec<&str> = Code::ALL.iter().map(|code| code.as_str()).collect();
        schemars::json_schema!({
            "description": "A refusal's code: one condition, answered with one status.",
            "type": "string",
            "enum": words,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use serde_json::{Value, json};

    use super::Code;
    use crate::wire::Reply;
    use crate::wire::routes::{EVERY_ROUTE_REFUSALS, documented, extract_refusals};

    fn body(reply: &Reply) -> (u16, Value) {
        let body = serde_json::from_slice(&reply.body).expect("json");
        (reply.status, body)
    }

    #[test]
    fn a_refusal_prints_as_it_did_before_the_codes_were_typed() {
        assert_eq!(
            body(&Reply::refusal(Code::BadAsk, "the body is not JSON")),
            (
                400,
                json!({"error": "bad_ask", "reason": "the body is not JSON"})
            )
        );
        assert_eq!(
            body(&Reply::refusal_with(
                Code::NoNode,
                "nothing at desk/x",
                json!({"path": "desk/x"})
            )),
            (
                404,
                json!({"error": "no_node", "reason": "nothing at desk/x", "path": "desk/x"})
            )
        );
    }

    /// Every code is one word of its own; every pair a header row names is a
    /// code answered with that status, and every code is named by a row or
    /// answered by every route.
    #[test]
    fn the_header_names_the_codes() {
        let words: BTreeSet<&str> = Code::ALL.iter().map(|code| code.as_str()).collect();
        assert_eq!(words.len(), Code::ALL.len(), "two codes share a word");
        assert!(
            (words.iter()).all(|word| word.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')),
            "{words:?}"
        );

        let mut named = BTreeSet::new();
        let mut wrong = Vec::new();
        for row in documented() {
            for (status, word) in extract_refusals(row.answer) {
                match Code::parse(&word) {
                    Some(code) if code.status() == status => {
                        named.insert(code);
                    }
                    Some(code) => wrong.push(format!(
                        "{} {}: {status} `{word}`, which is {}",
                        row.method,
                        row.route,
                        code.status()
                    )),
                    None => wrong.push(format!(
                        "{} {}: {status} `{word}` is no code",
                        row.method, row.route
                    )),
                }
            }
        }
        named.extend(EVERY_ROUTE_REFUSALS.iter().copied());
        let unnamed: Vec<&str> = (Code::ALL.iter())
            .filter(|code| !named.contains(*code))
            .map(|code| code.as_str())
            .collect();
        wrong.sort();
        wrong.dedup();
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        assert!(unnamed.is_empty(), "codes no row names: {unnamed:?}");
    }
}
