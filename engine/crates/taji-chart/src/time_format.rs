//! `TimeFormatter`: the exchange-timezone session boundary `zoom_to_latest_day` anchors to.

use jiff::Timestamp;
use jiff::tz::TimeZone;

#[derive(Debug, Clone)]
pub struct TimeFormatter {
    pub exchange_tz: TimeZone,
}

impl TimeFormatter {
    pub fn new(exchange_tz: TimeZone) -> Self {
        Self { exchange_tz }
    }

    /// UTC instant of the `exchange_tz` midnight that starts `ts_utc`'s
    /// exchange-local day, DST-correct via jiff's tzdb.
    pub fn session_midnight(&self, ts_utc: i64) -> i64 {
        let ts = Timestamp::from_second(ts_utc).unwrap_or(Timestamp::UNIX_EPOCH);
        let local = ts.to_zoned_datetime(self.exchange_tz.clone());
        let midnight = local.date().at(0, 0, 0, 0);
        // Earlier keeps the axis monotonic across a fall-back; compatible handles
        // any spring-forward midnight gap.
        self.exchange_tz
            .to_ambiguous_zoned_datetime(midnight)
            .earlier()
            .or_else(|_| {
                self.exchange_tz
                    .to_ambiguous_zoned_datetime(midnight)
                    .compatible()
            })
            .map(|z| z.timestamp().as_second())
            .unwrap_or_else(|_| ts_utc - ts_utc.rem_euclid(86_400))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ts_from_utc(y: i16, m: i8, d: i8, h: i8, mi: i8) -> i64 {
        jiff::civil::date(y, m, d)
            .at(h, mi, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .unwrap()
            .timestamp()
            .as_second()
    }

    #[test]
    fn session_midnight_inside_session_returns_session_start() {
        let f = TimeFormatter::new(TimeZone::get("America/New_York").unwrap());
        // 14:30 UTC = 10:30 EDT on 2026-04-13 → session midnight = 04:00 UTC same day
        let ts = ts_from_utc(2026, 4, 13, 14, 30);
        let expected = ts_from_utc(2026, 4, 13, 4, 0);
        assert_eq!(f.session_midnight(ts), expected);
    }

    #[test]
    fn session_midnight_winter_uses_5h_offset() {
        let f = TimeFormatter::new(TimeZone::get("America/New_York").unwrap());
        // 14:30 UTC = 09:30 EST on 2026-01-15 → session midnight = 05:00 UTC
        let ts = ts_from_utc(2026, 1, 15, 14, 30);
        let expected = ts_from_utc(2026, 1, 15, 5, 0);
        assert_eq!(f.session_midnight(ts), expected);
    }

    #[test]
    fn session_midnight_for_utc_exchange() {
        let f = TimeFormatter::new(TimeZone::UTC);
        let ts = ts_from_utc(2026, 4, 13, 14, 30);
        let expected = ts_from_utc(2026, 4, 13, 0, 0);
        assert_eq!(f.session_midnight(ts), expected);
    }
}
