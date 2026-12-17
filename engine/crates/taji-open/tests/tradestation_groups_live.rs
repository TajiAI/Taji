//! Position groups regrouped through the kernel on TradeStation SIM: a root
//! bound to the SIM margin account holding a call vertical of two or more
//! deletes, creates, splits and merges it by `TradingModel::regroup`, reading
//! each change back from the kernel's own groups, and ends holding one
//! vertical as it began. Keys come from `taji_live::env::secret`; without them
//! it prints SKIP. Prints quantities and waits, never an id.
//!
//! ```text
//! cargo test -p taji-open --test tradestation_groups_live -- --ignored --nocapture --test-threads=1
//! ```

use std::sync::Arc;
use std::time::{Duration, Instant};

use rust_decimal::Decimal;
use taji_brokerage::intent::Instrument;
use taji_brokerage::{GroupEdit, Member, Membership, VenueReads};
use taji_tradestation::auth::{CLIENT_ID, CLIENT_SECRET, REFRESH_TOKEN, TokenStore};
use taji_tradestation::ratelimit::RateLimits;

const ACCOUNT: &str = "ts_sim";
const KEYS: [&str; 3] = [
    "TRADESTATION_API_KEY",
    "TRADESTATION_API_SECRET",
    "TRADESTATION_REFRESH_TOKEN",
];

fn tokens() -> TokenStore {
    let get = |k: &str| zeroize::Zeroizing::new(taji_live::env::secret(k).expect(k));
    let login = taji_brokerage::egress::Egress::new().admit(taji_brokerage::egress::Grant {
        plugin: "tradestation",
        record: "tradestation",
        identity: &[CLIENT_ID, REFRESH_TOKEN],
        fields: vec![
            (CLIENT_ID, get(KEYS[0])),
            (CLIENT_SECRET, get(KEYS[1])),
            (REFRESH_TOKEN, get(KEYS[2])),
        ],
        hosts: taji_tradestation::HOSTS,
        reveal: &[],
    });
    TokenStore::new(login, reqwest::Client::new())
}

fn is_vertical(g: &Membership) -> bool {
    g.members.len() == 2
        && g.members.iter().any(|m| m.qty.is_sign_positive())
        && g.members.iter().any(|m| m.qty.is_sign_negative())
        && g.members.iter().all(|m| m.instrument_id.contains(' '))
}

fn legs(g: &Membership) -> Vec<String> {
    let mut legs: Vec<String> = g.members.iter().map(|m| m.instrument_id.clone()).collect();
    legs.sort();
    legs
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "TradeStation key, secret and refresh token; a SIM margin account holding a call vertical of two or more"]
async fn regroups_through_the_kernel_on_sim() {
    use taji_tradestation::equity_broker::TsEquityBroker;
    use taji_tradestation::venue_reads::TsVenueReads;

    if let Some(missing) = KEYS.iter().find(|k| taji_live::env::secret(k).is_none()) {
        println!("SKIP no {missing}");
        return;
    }
    let env = taji_tradestation::Env::Sim;
    let reads_of = |id: &str| {
        TsVenueReads::new(
            "taji-groups-live",
            env,
            tokens(),
            Arc::new(RateLimits::new()),
            id,
            ACCOUNT,
        )
    };
    let sim = taji_tradestation::http::TsClient::with_http_and_env(
        "taji-groups-live",
        env,
        reqwest::Client::new(),
        tokens(),
        Arc::new(RateLimits::new()),
    );
    let listing = sim
        .get_json(&sim.v3_url("brokerage/accounts"))
        .await
        .unwrap();
    let mut found = None;
    for row in listing["Accounts"].as_array().unwrap() {
        if row["AccountType"] != "Margin" {
            continue;
        }
        let id = row["AccountID"].as_str().unwrap();
        if let Ok(Some(groups)) = reads_of(id).groups(ACCOUNT).await
            && let Some(g) = groups.into_iter().find(is_vertical)
        {
            found = Some((id.to_string(), g));
            break;
        }
    }
    let (id, group) = found.expect("no SIM margin account holds a two-leg option group");
    let q = group.members[0].qty.abs();
    println!("the vertical group holds {q}");
    assert!(q >= Decimal::TWO, "a split needs a vertical of two or more");

    let ops = Arc::new(
        TsEquityBroker::new(
            "taji-groups-live",
            env,
            tokens(),
            Arc::new(RateLimits::new()),
            id.as_str(),
            ACCOUNT,
        )
        .unwrap(),
    );
    let hub = taji_trading::hub::Hub::quiet(tokio::runtime::Handle::current());
    let dir = tempfile::tempdir().unwrap();
    let root = taji_trading::TradingRoot::boot(&taji_trading::TradingConfig {
        carry: Some(taji_trading::config::Carry::hub(hub).arm(
            ACCOUNT,
            taji_trading::config::Armed::venue(ops, Arc::new(reads_of(&id))),
        )),
        state_dir: dir.path().to_path_buf(),
        vault: None,
        egress: taji_brokerage::egress::Egress::new(),
        accounts: vec![taji_trading::AccountConfig {
            account: ACCOUNT.to_string(),
            arm: taji_trading::Arm::Sim,
            hash: String::new(),
            tail: String::new(),
        }],
        reconcile_cadence: Duration::from_secs(3600),
        seat_gates: Vec::new(),
        signed_holds: Vec::new(),
    })
    .await
    .expect("the root binds the SIM account");
    let model = taji_trading::TradingModel::boot(&root, ACCOUNT);

    // The kernel's read of the vertical's groups, once it holds `n` of them.
    let verticals = |n: usize| {
        let root = &root;
        let group = &group;
        async move {
            let start = Instant::now();
            loop {
                let held: Vec<Membership> = (root.read_model().groups(ACCOUNT))
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|g| is_vertical(g) && legs(g) == legs(group))
                    .collect();
                if held.len() == n {
                    println!("  read {n} in {} ms", start.elapsed().as_millis());
                    return held;
                }
                assert!(
                    start.elapsed() < Duration::from_secs(45),
                    "the kernel read {} groups, not {n}",
                    held.len()
                );
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    };
    // Each member in the kernel's spelling, `k` combos.
    let of = |k: Decimal| -> Vec<Member> {
        (group.members.iter())
            .map(|m| Member {
                instrument_id: Instrument::of_symbol(&m.instrument_id).unwrap().id(),
                qty: if m.qty.is_sign_negative() { -k } else { k },
            })
            .collect()
    };
    let regroup = |edit: GroupEdit| {
        let model = &model;
        async move { model.regroup(&edit).await.expect("the venue takes it") }
    };

    let held = verticals(1).await;
    println!("delete");
    regroup(GroupEdit::Update {
        id: held[0].id.clone(),
        members: Vec::new(),
    })
    .await;
    verticals(0).await;

    println!("create");
    let made = regroup(GroupEdit::Create { members: of(q) }).await;
    assert_eq!(made.len(), 1, "a create answers one group");
    let held = verticals(1).await;

    println!("split");
    let parts = regroup(GroupEdit::Split {
        id: held[0].id.clone(),
        parts: vec![of(q - Decimal::ONE), of(Decimal::ONE)],
    })
    .await;
    assert_eq!(parts.len(), 2, "the split answers two groups");
    let held = verticals(2).await;

    println!("merge");
    let merged = regroup(GroupEdit::Merge {
        ids: held.iter().map(|g| g.id.clone()).collect(),
    })
    .await;
    assert_eq!(merged.len(), 1, "the merge answers one group");
    let end = verticals(1).await;
    assert_eq!(
        end[0].members[0].qty.abs(),
        q,
        "the vertical ends as it began"
    );
    assert!(
        !dir.path().join("groups").exists(),
        "the kernel kept no groups of its own"
    );
}
