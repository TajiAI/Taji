//! Interactive Brokers through an IB Gateway the user runs: the TWS API over
//! the `ibapi` crate, behind the [`Tws`] seam. Equity bars, quotes, prints,
//! search, instruments, the calendar and clock, orders, positions and the
//! account's reads; option data (the chain with greeks, quotes, bars, tick
//! history) and option positions; dated and continuous future data (bars,
//! quotes, prints, a root's contracts, open interest) and orders; future
//! options and crypto, data and orders; index data. Measured truth and what is
//! unmeasured: `plugins/ibkr/README.md`.

#![forbid(unsafe_code)]

pub mod contract;
pub mod data;
pub mod exec;
pub mod history;
pub mod link;
mod live;
mod offer;
pub mod probe;
pub mod raw;
pub mod reads;
pub mod source;
mod tws;
pub mod venue;

pub use data::{CalendarDay, IbkrData};
pub use exec::IbkrBroker;
pub use history::{BARS_FORMAT, IbkrBars, Pacer, parse_bars};
/// The pinned client, whose types [`IbkrData`] answers in.
pub use ibapi;
pub use live::{Dial, IbkrLive, NO_CONTINUOUS};
pub use probe::probe;
pub use reads::IbkrReads;
pub use tws::{
    BatchFut, CONNECT_TIMEOUT, Frame, Frames, Generic, Greeks, Metered, OrderEvent, Snapshot,
    Summary, Tws, TwsFut, connect, dial, evict, rate_limits, session,
};

use taji_plugin::vendor::LinkRefusal;
use taji_plugin::vendor::brokerage::BrokerageError;

/// The venue's id: the hub provider, the vault venue and the plugin.
pub const ID: &str = "ibkr";

/// The venue, by the id this plugin registers it under.
pub fn venue() -> taji_plugin::vendor::types::Venue {
    taji_plugin::vendor::types::Venue::register(ID).expect("a venue id")
}

/// The hub provider, by the id this plugin registers it under.
pub fn provider() -> taji_plugin::vendor::brokerage::ProviderId {
    taji_plugin::vendor::brokerage::ProviderId::register(ID).expect("a provider id")
}

/// The plugin a binary composes: `taji::Kernel::new().add(taji_ibkr::Plugin::default)`.
#[derive(Default)]
pub struct Plugin;

impl taji_plugin::Plugin for Plugin {
    fn manifest(&self) -> taji_plugin::Manifest {
        taji_plugin::Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut taji_plugin::Build) {
        b.source(source::Ibkr::default);
        b.venue(venue::Arm::default());
        b.auth(link::Auth);
        b.mark(include_bytes!("../ui/mark.svg").as_slice());
    }
}

/// The only ports Taji's own tests and walk may dial: paper Gateway and paper
/// TWS.
pub const PAPER_PORTS: [u16; 2] = [4002, 7497];

/// Live Gateway and live TWS: a live link's candidates, never a paper one's.
pub const LIVE_PORTS: [u16; 2] = [4001, 7496];

/// The client ids a first link tries, in order, on 326. Odd, because the hub
/// dials the record's id `+ 1`.
pub const CLIENT_IDS: [i32; 3] = [1701, 1703, 1705];

/// Where a link looks for the user's Gateway: this env's ports on this
/// machine, the Gateway before TWS.
#[must_use]
pub const fn candidates(paper: bool) -> [u16; 2] {
    if paper { PAPER_PORTS } else { LIVE_PORTS }
}

/// This env's Gateway and TWS on IPv4 and IPv6 loopback, which take a local
/// client's orders on the user's login: no process plugin reaches one.
#[must_use]
pub fn endpoints(paper: bool) -> Vec<std::net::SocketAddr> {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
    let loopback = [
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(Ipv6Addr::LOCALHOST),
    ];
    (candidates(paper).into_iter())
        .flat_map(|port| loopback.map(|ip| SocketAddr::new(ip, port)))
        .collect()
}

/// Whether anything accepts TCP on `host:port`: a closed local port refuses
/// at once, so a machine with no Gateway answers well inside a second.
pub async fn listening(host: &str, port: u16) -> bool {
    matches!(
        tokio::time::timeout(
            std::time::Duration::from_secs(1),
            tokio::net::TcpStream::connect((host, port)),
        )
        .await,
        Ok(Ok(_))
    )
}

/// Why one candidate did not link, ordered by how far it got.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Miss {
    /// Nothing accepts TCP on the port.
    Closed,
    /// It accepted, and the handshake or the listing failed.
    Unreachable,
    /// 326: another client holds the id.
    ClientId,
    /// It listed, and the listing is not this env's (`env`, `no_accounts`).
    Refused(LinkRefusal),
}

impl Miss {
    /// The link's refusal word.
    #[must_use]
    pub const fn word(self) -> LinkRefusal {
        match self {
            Self::Closed => LinkRefusal::NotRunning,
            Self::Unreachable => LinkRefusal::Unreachable,
            Self::ClientId => LinkRefusal::ClientId,
            Self::Refused(word) => word,
        }
    }
}

/// The first of `ports` on `127.0.0.1` whose Gateway `probe` accepts, walking
/// [`CLIENT_IDS`] on 326 and moving to the next port on any other miss, each
/// candidate through [`try_gateway`]. `Err` is the word of the candidate that
/// got furthest.
///
/// # Errors
/// As [`Miss::word`]; `not_running` when no port accepted TCP.
pub async fn discover<T, P, PF, E, EF>(
    ports: &[u16],
    mut probe: P,
    mut evict: E,
) -> Result<(Gateway, T), LinkRefusal>
where
    P: FnMut(Gateway) -> PF,
    PF: std::future::Future<Output = Result<T, (Miss, bool)>>,
    E: FnMut(Gateway) -> EF,
    EF: std::future::Future<Output = ()>,
{
    let mut furthest = Miss::Closed;
    for &port in ports {
        for client_id in CLIENT_IDS {
            let gateway = Gateway {
                host: "127.0.0.1".into(),
                port,
                client_id,
            };
            let miss = match try_gateway(&gateway, &mut probe, &mut evict).await {
                Ok(found) => return Ok((gateway, found)),
                Err(miss) => miss,
            };
            furthest = furthest.max(miss);
            if miss != Miss::ClientId {
                break;
            }
        }
    }
    Err(furthest.word())
}

/// One candidate through `probe`, whose miss says whether it dialled the
/// session itself. A session it dialled and then missed on is `evict`ed: the
/// wrong login or a dead one. A session it found held is a bound arm's and is
/// left alone.
///
/// # Errors
/// The probe's [`Miss`].
pub async fn try_gateway<T, P, PF, E, EF>(
    gateway: &Gateway,
    probe: &mut P,
    evict: &mut E,
) -> Result<T, Miss>
where
    P: FnMut(Gateway) -> PF,
    PF: std::future::Future<Output = Result<T, (Miss, bool)>>,
    E: FnMut(Gateway) -> EF,
    EF: std::future::Future<Output = ()>,
{
    let (miss, dialled) = match probe(gateway.clone()).await {
        Ok(found) => return Ok(found),
        Err(missed) => missed,
    };
    if dialled {
        evict(gateway.clone()).await;
    }
    Err(miss)
}

/// Where the user's Gateway listens, as the vault record holds it: `key` is
/// `host:port`, `secret` the client id. Neither is a secret; the vault is the
/// one record store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gateway {
    pub host: String,
    pub port: u16,
    pub client_id: i32,
}

impl Gateway {
    /// `None` for a key that is not `host:port` or a secret that is not a
    /// positive id: 0 is TWS's master client, which sees and cancels every
    /// client's orders.
    #[must_use]
    pub fn parse(key: &str, secret: &str) -> Option<Self> {
        let (host, port) = key.trim().rsplit_once(':')?;
        Some(Self {
            host: Some(host.trim()).filter(|h| !h.is_empty())?.to_string(),
            port: port.trim().parse().ok()?,
            client_id: secret.trim().parse().ok().filter(|id: &i32| *id > 0)?,
        })
    }

    /// The process's session on this Gateway as `client_id + offset`: the
    /// arm and the link are 0, the hub 1.
    ///
    /// # Errors
    /// As [`connect`].
    pub async fn session(&self, offset: i32) -> Result<std::sync::Arc<Metered>, IbkrError> {
        session(&self.host, self.port, self.client_id + offset).await
    }

    /// [`Gateway::session`], and whether this call dialled it.
    ///
    /// # Errors
    /// As [`connect`].
    pub async fn dial(&self, offset: i32) -> Result<(std::sync::Arc<Metered>, bool), IbkrError> {
        dial(&self.host, self.port, self.client_id + offset).await
    }
}

/// Error 100's wait: IB names none, and its message window is a second.
pub(crate) const ERROR_100_HOLD_MS: u64 = 1000;

/// What a TWS call can answer besides its value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IbkrError {
    /// Error 326: another API client holds this client id.
    #[error("client id in use (326)")]
    ClientIdTaken,
    #[error("gateway: {0}")]
    Unreachable(String),
    #[error("{0}")]
    Unsupported(String),
    /// [`live::NO_CONTINUOUS`].
    #[error("{0}")]
    NoContinuous(String),
    #[error("{symbol} lists on several USD exchanges: {}", names.join(", "))]
    Ambiguous { symbol: String, names: Vec<String> },
    #[error("{0}")]
    NotFound(String),
    /// Error 100, a 162 pacing violation or the history pacer's refusal;
    /// nothing retries.
    #[error("pacing: {message}")]
    RateLimited {
        message: String,
        retry_after_ms: u64,
    },
    /// The connection's message budget refused the request unsent.
    #[error("{0}")]
    Budget(taji_plugin::vendor::brokerage::queue::Held),
    #[error("{code}: {message}")]
    Notice { code: i32, message: String },
    /// ibapi refused the request before writing it (its own checks).
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Api(String),
}

impl From<ibapi::Error> for IbkrError {
    fn from(e: ibapi::Error) -> Self {
        use ibapi::Error as E;
        match e {
            E::Notice(n) => match n.code {
                326 => Self::ClientIdTaken,
                100 => Self::RateLimited {
                    message: n.message,
                    retry_after_ms: ERROR_100_HOLD_MS,
                },
                // IB states no wait after a 162; its rolling window is 10
                // minutes, so this is an upper bound.
                162 if n.message.to_lowercase().contains("pacing") => Self::RateLimited {
                    message: n.message,
                    retry_after_ms: 600_000,
                },
                code => Self::Notice {
                    code,
                    message: n.message,
                },
            },
            E::ClientIdInUse { .. } => Self::ClientIdTaken,
            E::Io(_)
            | E::ConnectionFailed
            | E::ConnectionReset
            | E::Reconnecting
            | E::ConnectionRejected(_)
            | E::Shutdown => Self::Unreachable(e.to_string()),
            E::ServerVersion { .. } | E::InvalidArgument(_) | E::Validation(_) => {
                Self::Invalid(e.to_string())
            }
            E::Gap(gap) => E::Notice(crate::tws::gap_notice(&gap)).into(),
            other => Self::Api(other.to_string()),
        }
    }
}

impl From<IbkrError> for BrokerageError {
    fn from(e: IbkrError) -> Self {
        match e {
            IbkrError::Unreachable(why) => Self::Network(why),
            IbkrError::Unsupported(why) => Self::Unsupported(why),
            IbkrError::NoContinuous(why) => Self::NoContinuous(why),
            IbkrError::NotFound(why) => Self::NotFound(why),
            // The wait each refusal names: a 100's second, a 162's
            // ten-minute bound, the pacer's or the budget's real release.
            IbkrError::RateLimited { retry_after_ms, .. } => Self::RateLimited { retry_after_ms },
            IbkrError::Budget(held) => held.into(),
            other => Self::Provider(other.to_string()),
        }
    }
}

#[cfg(any(test, feature = "fake"))]
pub mod fake;

/// A quarterly future dated off the wall clock, for the code under test that
/// reads it (a one-digit year is this decade's; `future_contracts` drops the
/// expired): `quarterly(0)` is the nearest unexpired, `quarterly(-1)` the one
/// before it.
#[cfg(test)]
pub(crate) mod quarterly {
    use jiff::civil::{Date, Weekday};

    #[derive(Clone, Copy)]
    pub(crate) struct Quarterly(Date);

    pub(crate) fn quarterly(n: i32) -> Quarterly {
        let today = taji_plugin::clock::now()
            .to_zoned_datetime(jiff::tz::TimeZone::system())
            .date();
        let mut month = Date::new(today.year(), today.month(), 1).unwrap();
        while month.month() % 3 != 0 || Quarterly(month).expiry() < today {
            month = month.checked_add(jiff::Span::new().months(1)).unwrap();
        }
        Quarterly(month.checked_add(jiff::Span::new().months(3 * n)).unwrap())
    }

    impl Quarterly {
        pub(crate) fn year(self) -> u16 {
            u16::try_from(self.0.year()).unwrap()
        }

        pub(crate) fn month(self) -> u8 {
            u8::try_from(self.0.month()).unwrap()
        }

        pub(crate) fn code(self) -> char {
            char::from(b"FGHJKMNQUVXZ"[usize::from(self.month()) - 1])
        }

        /// `NQZ26`.
        pub(crate) fn id(self, root: &str) -> String {
            format!("{root}{}{:02}", self.code(), self.year() % 100)
        }

        /// IB's local symbol, `NQZ6`.
        pub(crate) fn local(self, root: &str) -> String {
            format!("{root}{}{}", self.code(), self.year() % 10)
        }

        /// `202612`.
        pub(crate) fn ym(self) -> String {
            format!("{}{:02}", self.year(), self.month())
        }

        /// `20261207`.
        pub(crate) fn ymd(self, day: u8) -> String {
            format!("{}{day:02}", self.ym())
        }

        /// The month before, for a contract that trades a month early.
        pub(crate) fn prior(self) -> Self {
            Self(self.0.checked_sub(jiff::Span::new().months(1)).unwrap())
        }

        pub(crate) fn expiry(self) -> Date {
            self.0.nth_weekday_of_month(3, Weekday::Friday).unwrap()
        }

        /// The third Friday, `20261218`.
        pub(crate) fn expiry8(self) -> String {
            self.ymd(u8::try_from(self.expiry().day()).unwrap())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gateway_record_is_host_port_and_client_id() {
        assert_eq!(
            Gateway::parse("127.0.0.1:4002", " 7 "),
            Some(Gateway {
                host: "127.0.0.1".into(),
                port: 4002,
                client_id: 7
            })
        );
        for (key, secret) in [
            ("127.0.0.1", "7"),
            (":4002", "7"),
            ("h:port", "7"),
            ("h:4002", "x"),
            // 0 is TWS's own master client, which sees every client's orders.
            ("h:4002", "0"),
            ("h:4002", "-1"),
        ] {
            assert_eq!(Gateway::parse(key, secret), None, "{key} {secret}");
        }
    }

    #[test]
    fn each_env_looks_only_at_its_own_ports() {
        assert_eq!(candidates(true), [4002, 7497]);
        assert_eq!(candidates(false), [4001, 7496]);
        assert!(candidates(true).iter().all(|p| !LIVE_PORTS.contains(p)));
    }

    /// Every candidate `discover` tried and every one it evicted, in order,
    /// against misses keyed by `(port, id)`, each dialled fresh unless listed
    /// in `held`; a pair absent from `misses` links.
    async fn walk_held(
        ports: &[u16],
        misses: &[((u16, i32), Miss)],
        held: &[(u16, i32)],
    ) -> (Result<(u16, i32), LinkRefusal>, Vec<String>) {
        let log = std::sync::Mutex::new(Vec::new());
        let found = discover(
            ports,
            |g| {
                log.lock()
                    .unwrap()
                    .push(format!("try {}:{}", g.port, g.client_id));
                let at = (g.port, g.client_id);
                // A dial that failed (closed, 326) holds nothing to evict.
                let dialled = |m: Miss| {
                    matches!(m, Miss::Unreachable | Miss::Refused(_)) && !held.contains(&at)
                };
                let miss = misses
                    .iter()
                    .find(|(k, _)| *k == at)
                    .map(|(_, m)| (*m, dialled(*m)));
                async move { miss.map_or(Ok(()), Err) }
            },
            |g| {
                log.lock()
                    .unwrap()
                    .push(format!("evict {}:{}", g.port, g.client_id));
                async {}
            },
        )
        .await
        .map(|(g, ())| (g.port, g.client_id));
        (found, log.into_inner().unwrap())
    }

    async fn walk(
        ports: &[u16],
        misses: &[((u16, i32), Miss)],
    ) -> (Result<(u16, i32), LinkRefusal>, Vec<String>) {
        walk_held(ports, misses, &[]).await
    }

    #[tokio::test]
    async fn a_held_id_walks_the_band_and_the_whole_band_held_is_client_id() {
        let (found, tried) = walk(&[4002], &[((4002, 1701), Miss::ClientId)]).await;
        assert_eq!(found, Ok((4002, 1703)));
        assert_eq!(tried, ["try 4002:1701", "try 4002:1703"]);

        let held: Vec<_> = CLIENT_IDS
            .iter()
            .map(|id| ((4002, *id), Miss::ClientId))
            .collect();
        let (found, tried) = walk(&[4002], &held).await;
        assert_eq!(found, Err(LinkRefusal::ClientId));
        assert_eq!(tried.len(), 3, "{tried:?}");
    }

    #[tokio::test]
    async fn a_missed_port_evicts_only_what_it_dialled_and_the_furthest_miss_is_named() {
        type Case = (
            &'static str,
            [Option<Miss>; 2],
            &'static [(u16, i32)],
            Result<(u16, i32), LinkRefusal>,
            &'static [&'static str],
        );
        let env = LinkRefusal::EnvMismatch;
        let cases: [Case; 5] = [
            (
                "a refused listing",
                [Some(Miss::Refused(env)), None],
                &[],
                Ok((7497, 1701)),
                &["try 4002:1701", "evict 4002:1701", "try 7497:1701"],
            ),
            // A re-link that finds the bound arm's session already held and
            // misses on it leaves that session connected.
            (
                "a miss on a held session",
                [Some(Miss::Unreachable), None],
                &[(4002, 1701)],
                Ok((7497, 1701)),
                &["try 4002:1701", "try 7497:1701"],
            ),
            (
                "both closed",
                [Some(Miss::Closed), Some(Miss::Closed)],
                &[],
                Err(LinkRefusal::NotRunning),
                &["try 4002:1701", "try 7497:1701"],
            ),
            (
                "unreachable is further than closed",
                [Some(Miss::Unreachable), Some(Miss::Closed)],
                &[],
                Err(LinkRefusal::Unreachable),
                &["try 4002:1701", "evict 4002:1701", "try 7497:1701"],
            ),
            (
                "the wrong env is further than unreachable",
                [Some(Miss::Refused(env)), Some(Miss::Unreachable)],
                &[],
                Err(LinkRefusal::EnvMismatch),
                &[
                    "try 4002:1701",
                    "evict 4002:1701",
                    "try 7497:1701",
                    "evict 7497:1701",
                ],
            ),
        ];
        for (case, [first, second], held, linked, walked) in cases {
            let misses: Vec<_> = [(4002, first), (7497, second)]
                .into_iter()
                .filter_map(|(port, miss)| Some(((port, 1701), miss?)))
                .collect();
            let (found, tried) = walk_held(&[4002, 7497], &misses, held).await;
            assert_eq!(found, linked, "{case}");
            assert_eq!(tried, walked, "{case}");
        }
    }
}
