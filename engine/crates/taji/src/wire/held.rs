//! Requests a trading boot in flight holds until it seats, rather than
//! answering against a root with no models: an exit acts on what the seated
//! model holds (before the boot left the loop it waited behind it and ran).
//! A plugin's held verb (`VerbDecl::held`), whose answer is the seated root's,
//! is held too, and while another runs. A placement is not held: it refuses
//! at once. A row a carry reboot keeps bound reads off its
//! model until the root it leaves is quiet, then off the book rendered from
//! it, and refuses the rest `settling`.

use std::time::Duration;

use super::Request;

/// How long a held request waits for a flight before it is answered against
/// the root as it stands then.
pub const EXIT_WAIT: Duration = Duration::from_secs(30);

#[must_use]
pub fn waits_out_a_flight(request: &Request) -> bool {
    request.method == "POST"
        && request.path.strip_prefix("/verb/").is_some_and(|target| {
            matches!(
                target.split('/').collect::<Vec<_>>().as_slice(),
                ["trading", _, "orders", _, "cancel" | "reprice"]
                    | ["trading", _, "orders", "cancel_all"]
                    | ["trading", _, "plans", "disarm" | "discard"]
                    | ["trading", _, "positions", _, "close" | "exercise"]
            )
        })
}

/// The row a held `trading/<account>/…` verb acts on; `None` for any other,
/// a plugin's held verb, which may boot the root again.
fn account_of(request: &Request) -> Option<String> {
    let target = request.path.strip_prefix("/verb/trading/")?;
    Some(target.split('/').next()?.to_string())
}

/// One held request: its number, the row it acts on, and what answers it.
type Waiting<T> = (u64, Option<String>, Request, T);

/// The held requests, each under its own number, with what answers its
/// caller (`T`: the kernel's reply channel).
pub struct Held<T> {
    holds: u64,
    waiting: Vec<Waiting<T>>,
}

impl<T> Default for Held<T> {
    fn default() -> Self {
        Self {
            holds: 0,
            waiting: Vec::new(),
        }
    }
}

impl<T> Held<T> {
    /// Holds `request`; the number is what [`Self::outlasted`] takes.
    pub fn hold(&mut self, request: Request, reply: T) -> u64 {
        self.holds += 1;
        self.waiting
            .push((self.holds, account_of(&request), request, reply));
        self.holds
    }

    /// How many requests are held.
    #[must_use]
    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    /// The request held under `id` once its wait ran out, if no settle
    /// answered it first.
    pub fn outlasted(&mut self, id: u64) -> Option<(Request, T)> {
        let at = self.waiting.iter().position(|(held, ..)| *held == id)?;
        let (_, _, request, reply) = self.waiting.remove(at);
        Some((request, reply))
    }

    /// The flight seated: every exit on a row in `seated`, then every other
    /// exit (a row that did not come up answers why), then each request on no
    /// row, each in arrival order and handed to `answer`, which says whether
    /// the rest must wait (it started another flight, or runs on); they then
    /// wait for that.
    pub fn drain_for(
        &mut self,
        seated: &std::collections::BTreeSet<String>,
        mut answer: impl FnMut(Request, T) -> bool,
    ) {
        let rank = |(_, account, ..): &Waiting<T>| match account {
            Some(row) if seated.contains(row) => 0,
            Some(_) => 1,
            None => 2,
        };
        while let Some(at) = (0..3).find_map(|want| {
            self.waiting
                .iter()
                .position(|waiting| rank(waiting) == want)
        }) {
            let (_, _, request, reply) = self.waiting.remove(at);
            if answer(request, reply) {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(path: &str) -> Request {
        Request {
            method: "POST".to_string(),
            path: path.to_string(),
            body: Vec::new(),
            token: None,
            scope: taji_plugin::Scope::Local,
            hand: false,
            nonce: None,
            origin: None,
            upgrade: None,
            ws_key: None,
            accept_encoding: None,
            chat: None,
            client: None,
            by: None,
            asked: None,
            pane: None,
        }
    }

    const ONE: &str = "/verb/deep/held/one";
    const TWO: &str = "/verb/deep/held/two";
    const CANCEL_ALL: &str = "/verb/trading/taji_sim/orders/cancel_all";
    const CLOSE: &str = "/verb/trading/taji_sim/positions/AAPL/close";

    /// [`drained_for`] with `taji_sim` seated and no flight started.
    fn drained(held: &mut Held<()>) -> Vec<String> {
        drained_for(held, "taji_sim", None)
    }

    /// Each held request's path as `drain` hands it over with the row `seated`
    /// alone seated, `flies` naming the one that starts a flight.
    fn drained_for(held: &mut Held<()>, seated: &str, flies: Option<&str>) -> Vec<String> {
        let seated = std::iter::once(seated.to_string()).collect();
        let mut ran = Vec::new();
        held.drain_for(&seated, |request, ()| {
            ran.push(request.path.clone());
            Some(request.path.as_str()) == flies
        });
        ran
    }

    /// A plugin's held verbs are its own (`VerbDecl::held`), not these.
    #[test]
    fn the_held_routes_are_the_exits() {
        for path in [
            CANCEL_ALL,
            CLOSE,
            "/verb/trading/taji_sim/orders/abc/cancel",
            "/verb/trading/taji_sim/orders/abc/reprice",
            "/verb/trading/taji_sim/plans/disarm",
            "/verb/trading/taji_sim/plans/discard",
            "/verb/trading/taji_sim/positions/AAPL%20C200/exercise",
        ] {
            assert!(waits_out_a_flight(&post(path)), "{path}");
        }
        for path in [
            "/verb/trading/taji_sim/draft/place",
            "/verb/trading/taji_sim/account/market",
            "/verb/trading/taji_sim/plans/arm",
            "/verb/trading/orders/equity/place",
        ] {
            assert!(!waits_out_a_flight(&post(path)), "{path}");
        }
        let mut read = post(CANCEL_ALL);
        read.method = "GET".to_string();
        assert!(!waits_out_a_flight(&read));
    }

    /// A settle answers the seated rows' exits, then the exits on a row that did not come up (each
    /// answers why), then the plugins' held verbs, on no row whatever their route, each in arrival
    /// order: a verb may boot the root again, and an exit after it would wait through that boot
    /// too. The rest wait for the settle of a flight a verb starts.
    #[test]
    fn a_settle_answers_the_seated_rows_exits_then_the_others_then_plugin_verbs_until_one_flies() {
        const PLUGIN: &str = "/verb/deep/breakout/go";
        const PAPER_CANCEL: &str = "/verb/trading/alpaca_paper_1/orders/cancel_all";
        const PAPER_CLOSE: &str = "/verb/trading/alpaca_paper_1/positions/AAPL/close";
        let mut held = Held::default();
        for (case, holds, seated, flies, answered, next) in [
            (
                "plugin verbs held before exits",
                &[ONE, CANCEL_ALL, TWO, CLOSE][..],
                "taji_sim",
                None,
                &[CANCEL_ALL, CLOSE, ONE, TWO][..],
                &[][..],
            ),
            (
                "a plugin verb that starts a flight",
                &[ONE, CANCEL_ALL, TWO],
                "taji_sim",
                Some(ONE),
                &[CANCEL_ALL, ONE],
                &[TWO],
            ),
            (
                "exits on a row that did not come up",
                &[ONE, PAPER_CANCEL, CANCEL_ALL, TWO, PAPER_CLOSE, CLOSE],
                "taji_sim",
                None,
                &[CANCEL_ALL, CLOSE, PAPER_CANCEL, PAPER_CLOSE, ONE, TWO],
                &[],
            ),
            (
                "the other row alone seated",
                &[PAPER_CANCEL, CANCEL_ALL],
                "alpaca_paper_1",
                None,
                &[PAPER_CANCEL, CANCEL_ALL],
                &[],
            ),
            (
                "a plugin verb under another product, held first",
                &[PLUGIN, PAPER_CANCEL, CANCEL_ALL],
                "taji_sim",
                None,
                &[CANCEL_ALL, PAPER_CANCEL, PLUGIN],
                &[],
            ),
        ] {
            for path in holds {
                held.hold(post(path), ());
            }
            assert_eq!(drained_for(&mut held, seated, flies), answered, "{case}");
            assert_eq!(drained(&mut held), next, "{case}: the next settle");
        }
    }

    #[test]
    fn an_outlasted_request_is_answered_exactly_once() {
        let mut held = Held::default();
        let early = held.hold(post(CANCEL_ALL), ());
        let late = held.hold(post(CLOSE), ());

        assert_eq!(
            held.outlasted(early).map(|(request, ())| request.path),
            Some(CANCEL_ALL.to_string())
        );
        assert!(held.outlasted(early).is_none());
        assert_eq!(drained(&mut held), [CLOSE], "the drain skips it");
        assert!(held.outlasted(late).is_none(), "the drain answered it");
    }
}
