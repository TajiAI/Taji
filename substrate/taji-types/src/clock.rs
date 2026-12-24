//! The wall clock every Taji crate reads. A debug build run with `TAJI_CLOCK`
//! pins it; a release build never reads the variable, so a shipped kernel never
//! trades on a false clock. Three forms, so every process agrees on now whenever
//! it starts:
//!
//! - `<RFC 3339 instant>`: frozen. Every read is that instant, for the whole
//!   run, and a measured duration an answer carries ([`took`]) is zero.
//! - `<RFC 3339 instant>@<unix seconds>` (the pin and the real moment it was
//!   set): flowing. The clock reads `instant` at the anchor and time passes
//!   from there.
//! - `<RFC 3339 instant>@ready`: frozen until its [`start`], by
//!   `POST /verb/clock/start` or when the kernel first spawns a process plugin
//!   (which is given the start as its anchor), then flowing from `instant`: a
//!   test's lead to a moment need not cover its setup. A wait computed from the
//!   clock before the start ends early.

use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime};

use jiff::{SignedDuration, Timestamp};

/// A parsed `TAJI_CLOCK`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pin {
    Frozen(Timestamp),
    /// `offset` is what to add to the real clock: `instant` less the anchor.
    Flowing {
        instant: Timestamp,
        offset: SignedDuration,
    },
    Ready(Timestamp),
}

static PIN: OnceLock<Option<Pin>> = OnceLock::new();
static STARTED: OnceLock<SystemTime> = OnceLock::new();

/// The wall clock as a timestamp.
pub fn now() -> Timestamp {
    to_timestamp(system_now())
}

/// The wall clock as a `SystemTime`: the pin's instant when frozen, the real
/// clock plus the pin's offset when flowing.
pub fn system_now() -> SystemTime {
    read(read_pin().as_ref(), STARTED.get().copied(), real_now())
}

/// Starts a `@ready` pin's clock, once, and returns the `TAJI_CLOCK` a process
/// spawned now must get to agree on now: `None` unpinned.
pub fn start() -> Option<String> {
    let pin = read_pin()?;
    let started = matches!(pin, Pin::Ready(_)).then(|| *STARTED.get_or_init(real_now));
    Some(value(&pin, started))
}

/// Whether the pin is a `@ready` one, which [`start`] starts.
pub fn ready() -> bool {
    matches!(read_pin(), Some(Pin::Ready(_)))
}

/// The pin's instant under either form; `None` unpinned and in every release
/// build.
pub fn pin() -> Option<Timestamp> {
    read_pin().map(|p| match p {
        Pin::Frozen(instant) | Pin::Flowing { instant, .. } | Pin::Ready(instant) => instant,
    })
}

/// A measured duration an answer or a stored record carries: `since.elapsed()`,
/// zero under a frozen pin.
pub fn took(since: Instant) -> Duration {
    took_under(read_pin().as_ref(), since)
}

/// `None` with no value; panics naming a value that is neither form.
pub fn parse_pin(value: Option<&str>) -> Option<Pin> {
    let value = value?;
    let bad = |why: String| -> ! {
        panic!(
            "TAJI_CLOCK={value:?} is not <RFC 3339 instant>, <RFC 3339 instant>@<unix seconds> or <RFC 3339 instant>@ready: {why}"
        )
    };
    let (instant, anchor) = match value.split_once('@') {
        Some((instant, anchor)) => (instant, Some(anchor)),
        None => (value, None),
    };
    let instant: Timestamp = instant.parse().unwrap_or_else(|e| bad(format!("{e}")));
    let anchor = match anchor {
        None => return Some(Pin::Frozen(instant)),
        Some("ready") => return Some(Pin::Ready(instant)),
        Some(anchor) => anchor,
    };
    let anchor = anchor
        .parse::<f64>()
        .map_err(|e| e.to_string())
        .and_then(|secs| SignedDuration::try_from_secs_f64(secs).map_err(|e| e.to_string()))
        .and_then(|d| Timestamp::from_duration(d).map_err(|e| e.to_string()))
        .unwrap_or_else(|e| bad(e));
    Some(Pin::Flowing {
        instant,
        offset: instant.duration_since(anchor),
    })
}

/// Pins this process's clock to `value`, a `TAJI_CLOCK` form, so a test's own
/// reads agree with the kernels it boots on that value; panics if the clock
/// was read first under another.
#[cfg(feature = "testing")]
pub fn pin_process(value: &str) {
    let pin = parse_pin(Some(value));
    assert_eq!(
        *PIN.get_or_init(|| pin),
        pin,
        "the clock was read before pin_process({value:?})"
    );
}

fn read_pin() -> Option<Pin> {
    *PIN.get_or_init(|| {
        if !cfg!(debug_assertions) {
            return None;
        }
        let value = std::env::var("TAJI_CLOCK").ok();
        if value.is_none() && std::env::var_os("NEXTEST").is_some() {
            crate::stage::unpinned();
        }
        parse_pin(value.as_deref())
    })
}

fn read(pin: Option<&Pin>, started: Option<SystemTime>, real: SystemTime) -> SystemTime {
    match pin {
        None => real,
        Some(Pin::Frozen(instant)) => to_system(*instant),
        Some(Pin::Ready(instant)) => {
            to_system(*instant)
                + started.map_or(Duration::ZERO, |s| {
                    real.duration_since(s).unwrap_or_default()
                })
        }
        Some(Pin::Flowing { offset, .. }) if offset.is_negative() => real - offset.unsigned_abs(),
        Some(Pin::Flowing { offset, .. }) => real + offset.unsigned_abs(),
    }
}

/// `pin` as a `TAJI_CLOCK` value, a `@ready` one anchored at `started`.
fn value(pin: &Pin, started: Option<SystemTime>) -> String {
    let anchored = |instant: Timestamp, anchor: Timestamp| {
        format!("{instant}@{}", anchor.as_duration().as_secs_f64())
    };
    match *pin {
        Pin::Frozen(instant) => instant.to_string(),
        Pin::Flowing { instant, offset } => anchored(instant, instant - offset),
        Pin::Ready(instant) => match started {
            Some(started) => anchored(instant, to_timestamp(started)),
            None => format!("{instant}@ready"),
        },
    }
}

fn took_under(pin: Option<&Pin>, since: Instant) -> Duration {
    match pin {
        Some(Pin::Frozen(_)) => Duration::ZERO,
        _ => since.elapsed(),
    }
}

fn to_timestamp(t: SystemTime) -> Timestamp {
    Timestamp::try_from(t).expect("the wall clock is within jiff's range")
}

fn to_system(t: Timestamp) -> SystemTime {
    SystemTime::try_from(t).expect("a pinned instant is within SystemTime's range")
}

fn real_now() -> SystemTime {
    #[allow(clippy::disallowed_methods)]
    SystemTime::now()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIN: &str = "2026-12-04T15:30:00Z";

    fn at(anchor: &str) -> Pin {
        parse_pin(Some(&format!("{PIN}@{anchor}"))).unwrap()
    }

    fn secs(s: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(s)
    }

    #[test]
    fn no_pin_is_no_pin() {
        assert_eq!(parse_pin(None), None);
        assert_eq!(read(None, None, secs(5)), secs(5));
    }

    #[test]
    fn a_frozen_pin_reads_its_instant_whenever_it_is_read() {
        let pin = parse_pin(Some(PIN)).unwrap();
        let instant: Timestamp = PIN.parse().unwrap();
        assert_eq!(pin, Pin::Frozen(instant));
        assert_eq!(read(Some(&pin), None, secs(1796398000)), to_system(instant));
        assert_eq!(read(Some(&pin), None, secs(1796398999)), to_system(instant));
    }

    #[test]
    fn a_flowing_pin_reads_its_instant_at_its_anchor() {
        let pin = at("1796398000");
        assert_eq!(
            to_timestamp(read(Some(&pin), None, secs(1796398000))),
            PIN.parse().unwrap()
        );
    }

    #[test]
    fn processes_starting_at_different_times_agree_on_now() {
        let pin = at("1796398000.5");
        let read = |real_secs: u64| to_timestamp(read(Some(&pin), None, secs(real_secs)));
        assert_eq!(
            read(1796398010).duration_since(read(1796398000)),
            SignedDuration::from_secs(10)
        );
        assert_eq!(
            read(1796398010).as_millisecond(),
            "2026-12-04T15:30:09.5Z"
                .parse::<Timestamp>()
                .unwrap()
                .as_millisecond()
        );
    }

    #[test]
    fn the_pins_instant_is_the_same_under_both_forms() {
        let instant: Timestamp = PIN.parse().unwrap();
        for pin in [parse_pin(Some(PIN)).unwrap(), at("1796398000"), at("ready")] {
            let (Pin::Frozen(i) | Pin::Flowing { instant: i, .. } | Pin::Ready(i)) = pin;
            assert_eq!(i, instant);
        }
    }

    #[test]
    fn a_ready_pin_stands_still_until_started_then_flows_from_its_instant() {
        let pin = at("ready");
        let instant: Timestamp = PIN.parse().unwrap();
        assert_eq!(read(Some(&pin), None, secs(1796398000)), to_system(instant));
        assert_eq!(read(Some(&pin), None, secs(1796398999)), to_system(instant));
        assert_eq!(
            read(Some(&pin), Some(secs(1796398100)), secs(1796398110)),
            to_system(instant) + Duration::from_secs(10)
        );
    }

    #[test]
    fn a_process_spawned_after_the_start_is_given_the_start_as_its_anchor() {
        let started = secs(1796398100) + Duration::from_millis(500);
        let given = parse_pin(Some(&value(&at("ready"), Some(started)))).unwrap();
        let real = secs(1796398110);
        assert_eq!(
            read(Some(&given), None, real),
            read(Some(&at("ready")), Some(started), real)
        );
        for pin in [parse_pin(Some(PIN)).unwrap(), at("1796398000.5")] {
            assert_eq!(parse_pin(Some(&value(&pin, None))), Some(pin));
        }
    }

    #[test]
    fn took_is_zero_frozen_and_the_elapsed_time_otherwise() {
        let since = Instant::now()
            .checked_sub(Duration::from_millis(20))
            .unwrap();
        assert_eq!(
            took_under(parse_pin(Some(PIN)).as_ref(), since),
            Duration::ZERO
        );
        assert!(took_under(Some(&at("1796398000")), since) >= Duration::from_millis(20));
        assert!(took_under(None, since) >= Duration::from_millis(20));
    }

    #[test]
    #[should_panic(expected = "TAJI_CLOCK=\"noon@1796398000\"")]
    fn an_unparsable_instant_panics_naming_it() {
        parse_pin(Some("noon@1796398000"));
    }

    #[test]
    #[should_panic(expected = "TAJI_CLOCK=\"noon\"")]
    fn a_bare_unparsable_instant_panics_naming_it() {
        parse_pin(Some("noon"));
    }

    #[test]
    #[should_panic(expected = "TAJI_CLOCK=\"2026-12-04T15:30:00Z@soon\"")]
    fn an_unparsable_anchor_panics_naming_it() {
        parse_pin(Some("2026-12-04T15:30:00Z@soon"));
    }
}
