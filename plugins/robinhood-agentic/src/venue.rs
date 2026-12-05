//! The venue's declared facts, its arm and the account its grant may trade.

use std::sync::Arc;

use rust_decimal::Decimal;
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::InstrumentClass;
use taji_plugin::vendor::brokerage::egress::Login;
use taji_plugin::vendor::venue::{Owns, assert_broker_id};
use taji_plugin::vendor::{
    Admission, Bind, BindError, Bound, Env, Fee, LinkFacts, LinkMethod, VendorError, VenueArm,
    VenueFacts,
};

/// Robinhood agentic's facts. The credential is one per customer, official,
/// and live only: its record is its own venue word, an OAuth sign-in holding
/// the DCR client id and the refresh token, with no client secret. Not "not
/// built yet": with no paper, the grant names a funded account or it names
/// nothing.
pub static FACTS: VenueFacts = VenueFacts {
    name: "Robinhood",
    // Robinhood has one arm here, so the handle says `robinhood`.
    handle: "robinhood",
    records: &[(Env::Live, "robinhood-agentic")],
    fee,
    declared: || {
        (
            vec![crate::mcp::broker::robinhood_agentic_capabilities()],
            vec![crate::mcp::broker::robinhood_agentic_protection()],
        )
    },
    // `token_endpoint_auth_method: none`.
    public_client: true,
    sign_in_hosts: crate::mcp::HOSTS,
    link: Some(&LINK),
    offer: Some(&crate::offer::VENUE_OFFER),
    // Order cells read offered until the live walk passes (`WALKED`).
    unwalked: !crate::mcp::WALKED,
    ..VenueFacts::NONE
};

static LINK: LinkFacts = LinkFacts::of(LinkMethod::Oauth);

fn fee(class: InstrumentClass) -> Option<Fee> {
    let zero = Decimal::ZERO;
    match class {
        InstrumentClass::Equity => Some(Fee {
            per_order: zero,
            per_share: zero,
            per_contract: zero,
            per_micro: None,
            source: FEES,
            as_of: "2026-09-17",
        }),
        // $0 commission; the non-Gold index-option contract fee.
        InstrumentClass::Option => Some(Fee {
            per_order: zero,
            per_share: zero,
            per_contract: Decimal::new(50, 2),
            per_micro: None,
            source: FEES,
            as_of: "2026-09-17",
        }),
        _ => None,
    }
}

const FEES: &str = "cdn.robinhood.com/assets/robinhood/legal/RHF+Fee+Schedule.pdf";

/// The arm, live only, on the one grant this device stored: the arm and the
/// source share its login's one session. A refresh token the venue rotates is
/// sealed into the login and kept by the host's vault.
pub struct Arm;

#[taji_plugin::async_trait]
impl VenueArm for Arm {
    fn id(&self) -> &'static str {
        crate::ID
    }

    fn facts(&self) -> &'static VenueFacts {
        &FACTS
    }

    async fn bind(&self, _cx: &Cx, row: Bind<'_>) -> Result<Bound, BindError> {
        // No order reaches Robinhood until its live walk passes (`WALKED`).
        if !crate::mcp::WALKED {
            return Err(BindError::Never(VendorError::Config(
                "robinhood-agentic is refused at bind until its live walk passes".into(),
            )));
        }
        arm(row.login, row.account, row.owns, row.tail)
            .await
            .map_err(BindError::from)
    }

    fn admission(&self) -> Admission {
        Admission::OAuth
    }
}

/// The arm on `login`'s one session, behind both halves, and the ONE account
/// the credential may trade.
async fn arm(
    login: Login,
    account: &str,
    owns: Owns<'_>,
    tail: &str,
) -> Result<Bound, VendorError> {
    let slot = login.id().to_string();
    let session = crate::mcp::McpSession::of(login);
    let listed = self::account(&session, owns, tail).await?;
    let venue_account = crate::mcp::AccountRef::new(&listed.number)
        .map_err(|why| VendorError::Config(format!("the venue listed {why}")))?;
    // Crypto routes on the numeric id; a row without one trades no crypto.
    let crypto_account = listed
        .rhs_number
        .and_then(|n| crate::mcp::RhsAccount::new(&n).ok());
    let ops = Arc::new(crate::mcp::broker::RhAgenticBroker::new(
        Arc::clone(&session),
        venue_account.clone(),
        crypto_account,
        account,
    ));
    assert_broker_id(ops.as_ref(), crate::venue().broker_id())?;
    let reads = Arc::new(
        crate::mcp::venue_reads::RhAgenticVenueReads::new(session, venue_account, account)
            .with_account(&listed.kind, listed.option_level.as_deref()),
    );
    // The tuple coerces both halves to `BoundArm`'s trait objects.
    Ok(Bound {
        arm: (ops, reads, None),
        login: slot,
    })
}

/// The account a row's hash names, off the credential's own listing, and only
/// among the accounts it may TRADE: the grant lists every account the login
/// holds, so a hash that matches a read-only one is still not an arm.
///
/// # Errors
/// `Config` when the venue lists no accounts or none the row names.
pub async fn account(
    session: &crate::mcp::McpSession,
    owns: Owns<'_>,
    tail: &str,
) -> Result<crate::mcp::AgenticAccount, VendorError> {
    session
        .accounts()
        .await
        .map_err(|_| VendorError::Config("the venue listed no accounts".into()))?
        .into_iter()
        .filter(|account| account.agentic_allowed)
        .find(|account| owns(&account.number))
        .ok_or_else(|| VendorError::Config(format!("account {tail} not listed")))
}

#[cfg(test)]
mod tests {
    /// The gate stays shut until the live walk passes.
    #[test]
    fn the_agentic_walk_gate_is_shut() {
        const { assert!(!crate::mcp::WALKED) };
    }

    /// Coverage, manifest and README follow `WALKED`: while orders are refused
    /// at bind, `FACTS.unwalked` is true and neither the manifest nor the
    /// plugin README presents live order placement as enabled.
    #[test]
    fn unwalked_gate_matches_facts_manifest_and_readme() {
        assert_eq!(super::FACTS.unwalked, !crate::mcp::WALKED);
        if !crate::mcp::WALKED {
            let manifest = include_str!("../taji-plugin.toml");
            assert!(
                !manifest.contains("live orders and market data")
                    && !manifest.contains("place its orders in this window"),
                "manifest claims orders are active while WALKED=false"
            );
            assert!(
                manifest.contains("disabled until"),
                "manifest must state orders are disabled while WALKED=false"
            );
            let readme = include_str!("../README.md");
            assert!(
                !readme.contains("live orders and market data")
                    && !readme.contains("you place its orders in this window"),
                "README claims orders are active while WALKED=false"
            );
            assert!(
                readme.contains("disabled until"),
                "README must state orders are disabled while WALKED=false"
            );
        }
    }
}
