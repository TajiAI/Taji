use cboe_daily::{FORMAT, HOST, ID, LAG_S, SYMBOLS};

#[test]
fn the_manifest_is_the_published_one() {
    assert_eq!(ID, "cboe-daily");
    assert_eq!(HOST, "cdn-api.cboe.com");
    assert_eq!(LAG_S, 100_800);
    assert_eq!(FORMAT, "cboe-daily-csv-1");
    assert_eq!(SYMBOLS, ["SPX", "VIX", "VIX1D", "VVIX"]);
}
