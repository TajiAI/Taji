use taji_orderflow::studies::{
    Absorption, AbsorptionWords, Bursts, BurstsWords, Mark, Sweeps, SweepsWords,
};
use taji_orderflow::{Prints, prints};
use taji_sdk::Batch;
use taji_sdk::hub::Trades;

/// 2026-12-01 15:00 UTC, the fixture's second 0 (`fixtures/gen.py`'s `T0`).
const T0_MS: i64 = 1_796_137_200_000;

/// The fixture's prints in file order, at the kernel's sides.
fn tape() -> Vec<Prints> {
    let text = std::fs::read_to_string(format!(
        "{}/plugins/taji-orderflow/fixtures/trades.jsonl",
        env!("TAJI_CHECKOUT")
    ))
    .unwrap();
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let v: serde_json::Value = serde_json::from_str(line).ok()?;
            let rows = serde_json::from_value(v.get("rows")?.clone()).ok()?;
            Some(prints(&Batch::<Trades> {
                rows,
                knowable_utc: v["knowable_utc"].as_i64()?,
                knowable_ms: v["knowable_utc"].as_i64()? * 1000,
                symbol: None,
                shut: None,
                gap: None,
                spot: None,
                scope: None,
                cursor: None,
                provider: None,
                sampled: false,
                delay_s: None,
            }))
        })
        .flatten()
        .collect()
}

fn marks(mut take: impl FnMut(&Prints) -> Option<Mark>) -> Vec<Mark> {
    tape().iter().filter_map(&mut take).collect()
}

/// Each study's marks at its default words.
fn studies() -> [(&'static str, Vec<Mark>); 3] {
    let mut a = Absorption::new(&AbsorptionWords::default());
    let mut s = Sweeps::new(&SweepsWords::default());
    let mut b = Bursts::new(&BurstsWords::default());
    [
        ("absorption", marks(|p| a.take(p))),
        ("sweeps", marks(|p| s.take(p))),
        ("bursts", marks(|p| b.take(p))),
    ]
}

#[test]
fn the_fixture_holds_a_mark_of_each_study() {
    for (name, found) in studies() {
        assert!(!found.is_empty(), "{name} marks nothing on the fixture");
    }
}

#[test]
fn no_study_marks_in_the_first_75_seconds() {
    for (name, found) in studies() {
        let early: Vec<_> = found.iter().filter(|m| m.ts_ms < T0_MS + 75_000).collect();
        assert!(early.is_empty(), "{name} marks early: {early:?}");
    }
}

#[test]
fn each_scripted_pattern_is_marked_where_the_fixture_scripts_it() {
    let at = |second: i64| T0_MS + second * 1000;
    let [(_, absorbed), (_, swept), (_, burst)] = studies();
    assert!(
        absorbed
            .iter()
            .any(|m| (at(340)..at(346)).contains(&m.ts_ms) && m.side == 1)
    );
    assert!(
        swept
            .iter()
            .any(|m| (at(350)..at(351)).contains(&m.ts_ms) && m.side == 1)
    );
    assert!(
        burst
            .iter()
            .any(|m| m.ts_ms >= at(360) && m.ts_ms < at(361) && m.prints == Some(5))
    );
}
