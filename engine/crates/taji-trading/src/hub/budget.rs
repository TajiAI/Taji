//! What Taji may spend on data: the device's ceiling in
//! `<state dir>/data_budget.json`, which the user sets in the window
//! (`link/data/budget`) and the agent never raises. [`gate`] holds every buy
//! to it against the whole spend, the buys gated and not yet logged included,
//! and a plugin's buy also to the plugin's own ceiling against its own spend.

use std::path::Path;
use std::sync::Arc;

use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_brokerage::read::usd_string::text as usd;
use taji_brokerage::{ProviderId, ReadError};

use super::store::{Declined, Reservation, Store};

/// The device ceiling's file under the state dir.
pub const DEVICE_JSON: &str = "data_budget.json";

/// The device ceiling, `None` while it was never set: spending then reads $0,
/// and no metered provider links.
#[must_use]
pub fn device_at(state: &Path) -> Option<Decimal> {
    let text = std::fs::read_to_string(state.join(DEVICE_JSON)).ok()?;
    serde_json::from_value(serde_json::from_str::<Value>(&text).ok()?["data_budget"].clone()).ok()
}

/// `link/data/budget`: the device ceiling replaced.
///
/// # Errors
/// The write's.
pub fn set_device_at(state: &Path, usd: Decimal) -> std::io::Result<()> {
    std::fs::create_dir_all(state)?;
    std::fs::write(
        state.join(DEVICE_JSON),
        json!({ "data_budget": usd }).to_string(),
    )
}

/// The ceiling under `state`, else $0.
#[must_use]
pub fn ceiling(state: &Path) -> Decimal {
    device_at(state).unwrap_or_default()
}

/// Hold a buy of `cost_usd` from `provider` to the device `ceiling` against
/// everything spent and every buy gated before it, and a plugin's (`plugin`,
/// its id and ceiling) to its ceiling against what its own pulls cost and its
/// own buys hold, checked and reserved in one step. `Ok` is what is spent,
/// which a `dry_run` answers beside the ceiling, and, but for a `dry_run` or
/// nothing to pay, the buy's [`Reservation`]: the spend counts it until the
/// pull rows carrying its cost are written, and what is left goes back when it
/// drops.
///
/// # Errors
/// [`ReadError::Budget`], the 402 `budget` refusal.
pub fn gate(
    store: &Store,
    ceiling: Decimal,
    cost_usd: Decimal,
    dry_run: bool,
    provider: Option<ProviderId>,
    plugin: Option<(&str, Decimal)>,
) -> Result<(Decimal, Option<Arc<Reservation>>), ReadError> {
    store
        .reserve(cost_usd, ceiling, dry_run, plugin)
        .map_err(|refused| {
            let (spent_usd, budget_usd, reason) = match (refused, plugin) {
                (Declined::Plugin(spent_usd), Some((id, its))) => (
                    spent_usd,
                    its,
                    format!(
                        "the data budget of {id} refuses ${}, ${} spent of ${}; raise it in \
                         Taji's window: Plugins",
                        usd(cost_usd),
                        usd(spent_usd),
                        usd(its)
                    ),
                ),
                (Declined::Over(spent_usd) | Declined::Plugin(spent_usd), _) => (
                    spent_usd,
                    ceiling,
                    format!(
                        "the data budget refuses ${}, ${} spent of ${}; raise the data budget: \
                         ui_open {{form: \"budget\"}} opens Taji's window to set it",
                        usd(cost_usd),
                        usd(spent_usd),
                        usd(ceiling)
                    ),
                ),
                (Declined::LogDown(why), _) => (
                    Decimal::ZERO,
                    ceiling,
                    format!(
                        "the spend log would not open, so a buy of ${} could not be logged \
                         and is refused: {why}",
                        usd(cost_usd)
                    ),
                ),
            };
            ReadError::Budget {
                provider,
                spent_usd,
                budget_usd,
                quote_usd: cost_usd,
                reason,
            }
        })
}
