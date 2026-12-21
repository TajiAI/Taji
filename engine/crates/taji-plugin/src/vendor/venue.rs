//! A venue's execution arm: what binds one account row to the venue and what
//! the venue declares of itself, and the one module of this crate that names a
//! broker handle.

use std::sync::Arc;

use rust_decimal::Decimal;
use taji_brokerage::InstrumentClass;
use taji_brokerage::capabilities::{
    AssetCapability, CapabilityMatrix, OrderCoverage, ProtectionCapability, ProtectionMatrix,
    SessionSet, Tri,
};
use taji_brokerage::egress::Login;
use taji_brokerage::traits::{ExecutionOps, VenueReads};
use tokio::sync::broadcast;

use super::{Env, VendorError};
use crate::Cx;

/// One bound arm: what the root places through, what it reads the venue with,
/// and the venue's order or position push where it has one, which wakes
/// reconcile and carries nothing else.
pub type BoundArm = (
    Arc<dyn ExecutionOps>,
    Arc<dyn VenueReads>,
    Option<broadcast::Receiver<()>>,
);

/// A venue's execution arm: what binds one account row to the venue.
#[async_trait::async_trait]
pub trait VenueArm: Send + Sync + 'static {
    /// Its `Venue::wire` word.
    fn id(&self) -> &'static str;

    /// The row's arm, unqueued: the kernel puts it on `Bound::login`'s write
    /// slot.
    async fn bind(&self, cx: &Cx, row: Bind<'_>) -> Result<Bound, BindError>;

    /// The hosts a row of `env`'s login may reach beside its provider's.
    fn hosts(&self, _env: Env) -> Vec<String> {
        Vec::new()
    }

    /// Which record a row's login is admitted from before `bind`.
    fn admission(&self) -> Admission {
        Admission::Pair
    }

    /// Whether the admitted record is well formed for this venue.
    fn admits(&self, _login: &Login) -> bool {
        true
    }

    /// The accounts `login` lists in `env`, as a link mints rows from them;
    /// `None` where the arm lists none.
    async fn accounts(&self, _env: Env, _login: &Login) -> Option<Result<Listed, LinkRefusal>> {
        None
    }

    /// What the venue declares of itself.
    fn facts(&self) -> &'static VenueFacts {
        &VenueFacts::NONE
    }

    /// Why `account`'s venue is not serving this moment; `None` while it serves.
    fn reason(&self, _account: &str) -> Option<String> {
        None
    }
}

/// What a venue declares of itself: read by the kernel, never probed.
pub struct VenueFacts {
    /// The venue as a person names it: a row's default alias opens with it.
    pub name: &'static str,
    /// The word a row id spells it with, `[a-z0-9]+`.
    pub handle: &'static str,
    /// The vault record holding each env's credential; an env with no row is one the venue lacks.
    pub records: &'static [(Env, &'static str)],
    /// Its commission for a class, in its own published numbers; `None` is not measured.
    pub fee: fn(InstrumentClass) -> Option<Fee>,
    /// The regulatory charges its published fee page says it passes through;
    /// a levy it does not declare is not measured.
    pub levies: &'static [Levy],
    /// Each adapter's capability and protection matrices, unmerged.
    pub declared: fn() -> (Vec<CapabilityMatrix>, Vec<ProtectionMatrix>),
    /// Its OAuth client holds no secret.
    pub public_client: bool,
    /// The hosts its sign-in reaches at link.
    pub sign_in_hosts: &'static [&'static str],
    /// The `.env` variables that supply its paper pair where the vault holds none.
    pub env_pair: Option<(&'static str, &'static str)>,
    /// How it links; `None`: no link verb reaches it.
    pub link: Option<&'static LinkFacts>,
    /// What its vendor's docs and specs offer, for `data/coverage`; `None`
    /// declares none.
    pub offer: Option<&'static super::offer::VenueOffer>,
    /// The classes whose order path is built and not exercised against the
    /// venue: `data/coverage` reads what each sends as `offered` alone until it is.
    pub unwalked: &'static [InstrumentClass],
    /// The provider registered under this venue's id is not its bars provider.
    pub unprovided: bool,
}

impl VenueFacts {
    /// A venue that declares nothing: no name, handle or record, no fee, and
    /// the default matrices.
    pub const NONE: Self = Self {
        name: "",
        handle: "",
        records: &[],
        fee: |_| None,
        levies: &[],
        declared: || (Vec::new(), Vec::new()),
        public_client: false,
        sign_in_hosts: &[],
        env_pair: None,
        link: None,
        offer: None,
        unwalked: &[],
        unprovided: false,
    };
}

/// How a venue links: the word its marker and `link.venues.<id>.method` carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkMethod {
    /// An API key pair.
    Key,
    /// An OAuth sign-in.
    Oauth,
    /// The address of a Gateway the user runs, which holds the login.
    Gateway,
    /// The user's own login and API key, sealed as typed.
    Login,
}

impl LinkMethod {
    /// The word the marker and `link.venues.<id>.method` carry.
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Self::Key => "key",
            Self::Oauth => "oauth",
            Self::Gateway => "gateway",
            Self::Login => "login",
        }
    }

    /// An absent or foreign word is a key pair: every marker written before the
    /// sign-in existed is one.
    #[must_use]
    pub fn from_wire(word: Option<&str>) -> Self {
        match word {
            Some("oauth") => Self::Oauth,
            Some("gateway") => Self::Gateway,
            Some("login") => Self::Login,
            _ => Self::Key,
        }
    }
}

/// What a venue declares of its link: read by the link verbs with no registry in reach.
pub struct LinkFacts {
    /// How the venue links.
    pub method: LinkMethod,
    /// A `Login`'s words on `link/venue/link`, each required. Empty for the rest.
    pub typed: &'static [&'static str],
    /// The record fields its `Auth`, its arm and its source read as values; a
    /// venue that declares none reads none.
    pub reveal: &'static [&'static str],
    /// An `Oauth` sign-in's life in seconds where the venue bounds it; such a venue signs in again off its sealed client.
    pub lapses_s: Option<i64>,
    /// An `Oauth` sign-in takes the callback the user registered with their app.
    pub callback: bool,
    /// An `Oauth` sign-in takes a refresh token the user already holds.
    pub refresh_given: bool,
    /// `link.venues.<id>.tier` is each class's learned access (the grants), not the marker's plan word.
    pub tier_by_class: bool,
    /// The link has a plan tier the kernel probes (`link/venue/redetect`), so a
    /// null `tier` reads as undetected rather than none.
    pub plans: bool,
}

impl LinkFacts {
    /// `method`, nothing typed, revealed or bounded.
    #[must_use]
    pub const fn of(method: LinkMethod) -> Self {
        Self {
            method,
            typed: &[],
            reveal: &[],
            lapses_s: None,
            callback: false,
            refresh_given: false,
            tier_by_class: false,
            plans: false,
        }
    }
}

/// A venue's verdict on the credential a link proves, before anything is sealed.
#[async_trait::async_trait]
pub trait Auth: Send + Sync + 'static {
    /// Its `Venue::wire` word.
    fn id(&self) -> &'static str;
    /// The hosts a candidate of `env` may reach.
    fn hosts(&self, env: Env) -> Vec<String>;
    /// Where `env`'s venue takes orders on this machine with no credential of
    /// its own (a local gateway), apart from `hosts`: no process plugin reaches one.
    fn endpoints(&self, _env: Env) -> Vec<std::net::SocketAddr> {
        Vec::new()
    }
    /// The venue's verdict on `candidate`, before anything is sealed.
    async fn check(&self, candidate: Candidate<'_>) -> LinkVerdict;
    /// Its verdict on the login already sealed (`link/venue/redetect`); `None`: it re-detects nothing.
    async fn again(&self, _candidate: Candidate<'_>) -> Option<LinkVerdict> {
        None
    }
    /// Best effort at an unlink: ask the venue to revoke the grant `candidate`'s login holds
    /// (RFC 7009), answered with nothing; the default asks nothing.
    async fn revoke(&self, _candidate: Candidate<'_>) {}
    /// An `Oauth` venue's sign-in, which the kernel runs as it runs a process plugin's `[sign_in]`.
    fn sign_in(&self) -> Option<crate::SignInDecl> {
        None
    }
    /// The client a sign-in with nothing typed signs in as, registered for `redirect_uri`; `None`: the user types their own app's.
    async fn client(&self, _redirect_uri: &str) -> Option<Result<String, LinkRefusal>> {
        None
    }
}

/// What a link hands its venue to prove. Only the kernel builds one.
pub struct Candidate<'a> {
    /// The environment it is for.
    pub env: Env,
    /// The typed or signed-in credential, admitted toward `hosts(env)`; `None` for a `Gateway`.
    pub login: Option<&'a Login>,
    /// A `Gateway`'s typed address and client id, neither a secret; `None`: find it on this machine.
    pub gateway: Option<(&'a str, &'a str)>,
    /// When the access token `login` holds lapses, Unix seconds; 0 where it
    /// holds none or its life is unknown: refresh before the first call.
    pub expires_at_unix: i64,
    /// The plugin's home, `Cx::home()` (`<state dir>/plugins/<id>`), for what
    /// the venue keeps across runs.
    pub home: &'a std::path::Path,
}

/// A venue's verdict on a link's candidate login.
pub enum LinkVerdict {
    /// The login proved.
    Accepted(Accepted),
    /// Refused or unanswered, in one word of the link's vocabulary; never
    /// the venue's text.
    Refused(LinkRefusal),
    /// The venue's own words on the login, shown as written.
    Denied(String),
}

/// The link's vocabulary for a refused or unanswered login: the word the
/// kernel answers 409 with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LinkRefusal {
    /// The venue asks for a captcha first.
    Captcha,
    /// The code or token exchange failed.
    Exchange,
    /// The venue refused the key.
    InvalidKey,
    /// A key or secret is missing or not one.
    Key,
    /// The login holds more than one agentic account.
    ManyAgentic,
    /// The venue links no such way.
    Method,
    /// The login holds no account.
    NoAccounts,
    /// The login holds no agentic account.
    NoAgentic,
    /// The venue is holding logins back for now.
    Penalized,
    /// The login's record could not be read or written.
    Record,
    /// The venue would not register the client.
    RegisterRefused,
    /// The venue did not answer.
    Unreachable,
    /// Every client id the Gateway offers is held.
    ClientId,
    /// The login is the other side of the paper/live line.
    EnvMismatch,
    /// The typed Gateway address does not parse.
    Gateway,
    /// No Gateway is running.
    NotRunning,
}

impl std::fmt::Display for LinkRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl LinkRefusal {
    /// Its wire word.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ClientId => "client_id",
            Self::EnvMismatch => "env_mismatch",
            Self::Gateway => "gateway",
            Self::NotRunning => "not_running",
            Self::Captcha => "captcha",
            Self::Exchange => "exchange",
            Self::InvalidKey => "invalid_key",
            Self::Key => "key",
            Self::ManyAgentic => "many_agentic",
            Self::Method => "method",
            Self::NoAccounts => "no_accounts",
            Self::NoAgentic => "no_agentic",
            Self::Penalized => "penalized",
            Self::Record => "record",
            Self::RegisterRefused => "register_refused",
            Self::Unreachable => "unreachable",
        }
    }
}

/// What a venue proved of an accepted login.
#[derive(Default)]
pub struct Accepted {
    /// One row each: number, funded, the kind the venue calls it.
    pub accounts: Vec<(String, bool, String)>,
    /// The plan tier it proved, as the marker's word (`basic`, `atp`); `None`: none proved.
    pub tier: Option<&'static str>,
    /// The account its record and marker name; `None`: neither names one.
    pub named: Option<String>,
    /// A `Gateway`'s address and client id as found, sealed as its pair.
    pub found: Option<(String, String)>,
}

/// What one order costs at one venue, in the venue's own published numbers.
/// The router adds them: `per_order + per_share·qty + per_contract·contracts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fee {
    /// Charged once per order.
    pub per_order: Decimal,
    /// Charged per share.
    pub per_share: Decimal,
    /// Charged per contract.
    pub per_contract: Decimal,
    /// A micro contract's `per_contract` where the venue prices the product
    /// family apart; `None` = the same as `per_contract`.
    pub per_micro: Option<Decimal>,
    /// The vendor page this was read off, and the day it was read. Both ride
    /// the row so a `why` can cite them and `plugins/<venue>/README.md` can be
    /// checked against them.
    pub source: &'static str,
    /// The day the page was read.
    pub as_of: &'static str,
}

/// A regulatory charge a venue may pass through to its customer on top of its
/// commission. Its rates are Taji's (`taji_trading::config::levy`), not the venue's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Levy {
    /// The SEC Section 31 fee on a covered sale.
    Sec31,
}

impl Levy {
    /// Every levy.
    pub const ALL: &'static [Self] = &[Self::Sec31];

    /// The classes whose sale it falls on.
    #[must_use]
    pub const fn classes(self) -> &'static [InstrumentClass] {
        match self {
            Self::Sec31 => &[InstrumentClass::Equity, InstrumentClass::Option],
        }
    }

    /// Its name in a cost's basis.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Sec31 => "SEC fee",
        }
    }
}

/// Which record a row's login is admitted from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    /// The env's key pair.
    Pair,
    /// The venue's OAuth record, one sign-in for every env.
    OAuth,
    /// The env's typed login record; every typed field and the env are its
    /// identity. The host injects them toward `hosts(env)` and reveals only
    /// `LinkFacts.reveal`.
    Login,
}

/// A listing's accounts: each one's number, its lowercased kind word and its
/// options level, `None` where the venue names none.
pub type Listed = Vec<(String, String, Option<String>)>;

/// Whether a number the venue lists is the row's account: the host's check
/// under the open vault's key, so a venue sees neither the key nor the row's
/// hash.
pub type Owns<'a> = &'a (dyn Fn(&str) -> bool + Send + Sync);

/// The row a venue binds.
pub struct Bind<'a> {
    /// The environment the row is in.
    pub env: Env,
    /// The row's account number as the venue states it.
    pub account: &'a str,
    /// Whether a number the venue lists is the row's account.
    pub owns: Owns<'a>,
    /// The last four of its number.
    pub tail: &'a str,
    /// The row's login off the root's vault, admitted under the row's id; an
    /// [`Admission::Login`]'s under its env's record, which its rows share.
    pub login: Login,
}

/// A bound arm and the login whose one write slot the kernel queues it on.
/// No `Debug`: `login` holds key material.
pub struct Bound {
    /// The arm.
    pub arm: BoundArm,
    /// The id of the login its writes queue on.
    pub login: String,
}

/// Why a venue bound nothing: no retry binds a `Never` (a paper/live pin, or
/// an env the venue lacks); a `Later` may.
#[derive(Debug)]
pub enum BindError {
    /// Binding can never succeed.
    Never(VendorError),
    /// Binding may succeed on a later attempt.
    Later(VendorError),
}

impl BindError {
    /// The error, whichever way it refused.
    #[must_use]
    pub fn error(self) -> VendorError {
        match self {
            Self::Never(e) | Self::Later(e) => e,
        }
    }
}

impl From<VendorError> for BindError {
    fn from(e: VendorError) -> Self {
        match e {
            VendorError::PaperPin(_) | VendorError::LivePin(_) | VendorError::SignIn(_) => {
                Self::Never(e)
            }
            e => Self::Later(e),
        }
    }
}

/// The map key and what the adapter says it is must be the same word: account
/// binding resolves on the key while stadium's own guards key on `broker_id()`,
/// so a disagreement resolves to "no broker bound" with a confusing message.
pub fn assert_broker_id(ops: &dyn ExecutionOps, expected: &str) -> Result<(), VendorError> {
    let got = ops.broker_id();
    if got != expected {
        return Err(VendorError::PaperPin(format!(
            "the adapter reports broker_id {got:?} but the root binds it under {expected:?}"
        )));
    }
    Ok(())
}

/// Every adapter `facts` declares, merged: a class nobody declares stays the
/// all-false / `Unverified` default.
#[must_use]
pub fn declaration(facts: &VenueFacts) -> (CapabilityMatrix, ProtectionMatrix) {
    let (caps, protection) = (facts.declared)();
    (
        caps.iter().fold(CapabilityMatrix::default(), |a, b| {
            merge_capabilities(&a, b)
        }),
        protection
            .iter()
            .fold(ProtectionMatrix::default(), |a, b| merge_protection(&a, b)),
    )
}

/// Per class, the union: one adapter routing options and another equities is
/// one venue that does both.
fn merge_capabilities(a: &CapabilityMatrix, b: &CapabilityMatrix) -> CapabilityMatrix {
    let cell = |class| {
        let (a, b) = (a.get(class), b.get(class));
        AssetCapability {
            trade: a.trade || b.trade,
            data: a.data || b.data,
            multi_leg: a.multi_leg || b.multi_leg,
            index_underlyings: a.index_underlyings || b.index_underlyings,
            orders: merge_orders(&a.orders, &b.orders),
        }
    };
    CapabilityMatrix {
        equity: cell(InstrumentClass::Equity),
        option: cell(InstrumentClass::Option),
        future: cell(InstrumentClass::Future),
        crypto: cell(InstrumentClass::Crypto),
        future_option: cell(InstrumentClass::FutureOption),
    }
}

/// Lists and sessions unioned, the bools or-ed, the first declared `short`.
fn merge_orders(a: &OrderCoverage, b: &OrderCoverage) -> OrderCoverage {
    fn union<T: Copy + PartialEq>(a: &[T], b: &[T]) -> Vec<T> {
        let mut all = a.to_vec();
        all.extend(b.iter().filter(|word| !a.contains(word)));
        all
    }
    OrderCoverage {
        kinds: union(&a.kinds, &b.kinds),
        tifs: union(&a.tifs, &b.tifs),
        sessions: SessionSet {
            regular: a.sessions.regular || b.sessions.regular,
            extended: a.sessions.extended || b.sessions.extended,
            h24: a.sessions.h24 || b.sessions.h24,
            pre: a.sessions.pre || b.sessions.pre,
            post: a.sessions.post || b.sessions.post,
        },
        notional: a.notional || b.notional,
        fractional: a.fractional || b.fractional,
        constraints: union(&a.constraints, &b.constraints),
        short: if a.short == Tri::Unverified {
            b.short
        } else {
            a.short
        },
    }
}

/// Per class, the first DECLARED cell: `Unverified` is the absence of a
/// declaration, never a fact to merge into one.
fn merge_protection(a: &ProtectionMatrix, b: &ProtectionMatrix) -> ProtectionMatrix {
    let cell = |class| {
        let (a, b) = (*a.get(class), *b.get(class));
        if a == ProtectionCapability::default() {
            b
        } else {
            a
        }
    };
    ProtectionMatrix {
        equity: cell(InstrumentClass::Equity),
        option: cell(InstrumentClass::Option),
        future: cell(InstrumentClass::Future),
        crypto: cell(InstrumentClass::Crypto),
        future_option: cell(InstrumentClass::FutureOption),
    }
}
