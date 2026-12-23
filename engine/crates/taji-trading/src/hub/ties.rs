//! The build's [`Ties`]: the order among vendors where facts leave them
//! equal; and its [`NoAdapter`] rows. The composer names each ([`name`],
//! through `taji::Kernel::ties`; [`name_no_adapter`]); the kernel names no
//! vendor.

use std::sync::OnceLock;

use taji_brokerage::data_request::Ties;
#[cfg(test)]
use taji_brokerage::{DataProduct, InstrumentClass};
use taji_plugin::vendor::offer::NoAdapter;

static NAMED: OnceLock<&'static Ties> = OnceLock::new();
static NAMED_NO_ADAPTER: OnceLock<&'static [NoAdapter]> = OnceLock::new();

/// Names the build's [`Ties`] once; naming the same table again is a no-op.
///
/// # Panics
/// When a different table was named before.
pub fn name(ties: &'static Ties) {
    let named = *NAMED.get_or_init(|| ties);
    assert!(
        std::ptr::eq(named, ties),
        "the build's ties are already named"
    );
}

/// The build's [`Ties`], for a reader with no hub in hand: the named table,
/// else none (under `test-support`, Taji's).
#[must_use]
pub fn build() -> &'static Ties {
    NAMED.get().copied().unwrap_or(UNNAMED)
}

/// Names the build's [`NoAdapter`] rows once; naming the same slice again is
/// a no-op.
///
/// # Panics
/// When a different slice was named before.
pub fn name_no_adapter(rows: &'static [NoAdapter]) {
    let named = *NAMED_NO_ADAPTER.get_or_init(|| rows);
    assert!(
        std::ptr::eq(named, rows),
        "the build's no-adapter rows are already named"
    );
}

/// The build's [`NoAdapter`] rows: the named slice, else none (under
/// `test-support`, Taji's).
#[must_use]
pub fn no_adapter() -> &'static [NoAdapter] {
    NAMED_NO_ADAPTER
        .get()
        .copied()
        .unwrap_or(UNNAMED_NO_ADAPTER)
}

#[cfg(feature = "test-support")]
static UNNAMED: &Ties = &taji_open_ties::BUILD;
#[cfg(not(feature = "test-support"))]
static UNNAMED: &Ties = &Ties::NONE;
#[cfg(feature = "test-support")]
static UNNAMED_NO_ADAPTER: &[NoAdapter] = taji_open_ties::NO_ADAPTER;
#[cfg(not(feature = "test-support"))]
static UNNAMED_NO_ADAPTER: &[NoAdapter] = &[];

#[cfg(test)]
mod tests {
    use super::*;

    static AB: Ties = Ties {
        seat: &["b", "a"],
        listed: &["a", "b"],
        table: &["b", "a"],
        place: &[("a", 1)],
        stream: &[("b", 2)],
        reference: &[
            (DataProduct::News, None, &["b", "a"]),
            (
                DataProduct::Instrument,
                Some(InstrumentClass::Crypto),
                &["a"],
            ),
        ],
        last: &["a"],
        now_last: &["b"],
        live_first: &["b"],
        ..Ties::NONE
    };

    #[test]
    fn each_tie_reads_its_row_and_an_unnamed_id_its_default() {
        assert!(AB.names("a") && AB.names("b") && !AB.names("c"));
        assert_eq!([AB.seat("b"), AB.seat("a"), AB.seat("c")], [0, 1, 2]);
        assert_eq!([AB.listed("a"), AB.listed("b"), AB.listed("c")], [0, 1, 2]);
        assert_eq!([AB.table("b"), AB.table("a"), AB.table("c")], [0, 1, 2]);
        assert_eq!([AB.place("a"), AB.place("b")], [1, 9]);
        assert_eq!([AB.stream("b"), AB.stream("a")], [2, 9]);
        let news = |id| AB.reference(DataProduct::News, InstrumentClass::Equity, id);
        assert_eq!([news("b"), news("a"), news("c")], [Some(0), Some(1), None]);
        let crypto = |id| AB.reference(DataProduct::Instrument, InstrumentClass::Crypto, id);
        assert_eq!([crypto("a"), crypto("b")], [Some(0), None]);
        assert_eq!(
            AB.reference(DataProduct::Instrument, InstrumentClass::Equity, "a"),
            None
        );
        assert!(AB.last("a") && !AB.last("b"));
        assert!(AB.now_last("b") && !AB.now_last("a"));
    }

    #[test]
    fn none_names_no_provider() {
        let none = &Ties::NONE;
        assert!(!none.names("a"));
        assert_eq!(
            (none.seat("a"), none.place("a"), none.stream("a")),
            (0, 9, 9)
        );
        assert_eq!(
            none.reference(DataProduct::News, InstrumentClass::Equity, "a"),
            None
        );
        assert!(!none.last("a"));
        assert_eq!(none.listed("a"), 0);
        assert!(<&Ties>::default().seat.is_empty());
    }

    static ROWS: &[NoAdapter] = &[NoAdapter {
        word: "a",
        data: |_| None,
        orders: None,
        multi_leg: None,
        unclassed: &[],
    }];

    // One test: the slot is process-wide, so naming it in a second would race.
    #[test]
    fn no_adapter_reads_the_default_until_named_and_names_once() {
        assert!(std::ptr::eq(no_adapter(), UNNAMED_NO_ADAPTER));
        name_no_adapter(ROWS);
        name_no_adapter(ROWS);
        assert!(std::ptr::eq(no_adapter(), ROWS));
        assert!(std::panic::catch_unwind(|| name_no_adapter(&[])).is_err());
    }

    #[test]
    fn live_first_is_its_row_alone() {
        assert!(AB.live_first("b") && !AB.live_first("a") && !AB.live_first("c"));
        assert!(!Ties::NONE.live_first("b"));
    }
}
