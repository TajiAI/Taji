//! One `mbo` record as the order events a by-order book applies.

use databento::dbn;
use rust_decimal::Decimal;
use taji_plugin::vendor::{OrderAction, OrderEvent};

/// Appends `msg`'s events to `out`. `bad` is whether this record carries
/// `F_MAYBE_BAD_BOOK`, which sends a `Gap` first. A record that changes no
/// order but carries `F_LAST` is a `Nothing`, so the book is whole at it.
pub(crate) fn events(msg: &dbn::MboMsg, bad: &mut bool, out: &mut Vec<OrderEvent>) {
    *bad = msg.flags.is_maybe_bad_book();
    let last = msg.flags.is_last();
    let event = |action, bid| OrderEvent {
        ts_event: msg.hd.ts_event as i64,
        action,
        order_id: msg.order_id,
        bid,
        price: Decimal::new(msg.price, 9).normalize(),
        size: Decimal::from(msg.size),
        last,
    };
    let silent = |action| OrderEvent {
        order_id: 0,
        size: Decimal::ZERO,
        price: Decimal::ZERO,
        ..event(action, false)
    };
    if *bad {
        out.push(OrderEvent {
            last: false,
            ..silent(OrderAction::Gap)
        });
    }
    let action = match msg.action as u8 {
        b'R' => return out.push(silent(OrderAction::Clear)),
        b'A' => Some(OrderAction::Add),
        b'M' => Some(OrderAction::Modify),
        b'C' => Some(OrderAction::Reduce),
        b'F' => Some(OrderAction::Fill),
        _ => None,
    };
    let bid = match msg.side as u8 {
        b'B' => Some(true),
        b'A' => Some(false),
        _ => None,
    };
    match (action, bid) {
        (Some(action), Some(bid)) => out.push(event(action, bid)),
        _ if last => out.push(silent(OrderAction::Nothing)),
        _ => {}
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;

    use databento::dbn::decode::{DbnMetadata as _, DecodeRecord as _};
    use databento::dbn::encode::EncodeRecord as _;
    use databento::dbn::{MboMsg, Metadata, RecordHeader, SType, Schema, flags, rtype};

    use super::*;

    fn path() -> PathBuf {
        PathBuf::from(env!("TAJI_CHECKOUT")).join("plugins/databento/tests/mbo/synthetic.dbn")
    }

    pub(crate) fn rec(
        ts: u64,
        action: u8,
        side: u8,
        id: u64,
        price: i64,
        size: u32,
        flag: u8,
    ) -> MboMsg {
        MboMsg {
            hd: RecordHeader::new::<MboMsg>(rtype::MBO, 1, 42, ts),
            order_id: id,
            price,
            size,
            flags: flag.into(),
            channel_id: 0,
            action: action as _,
            side: side as _,
            ts_recv: ts,
            ts_in_delta: 0,
            sequence: ts as u32,
        }
    }

    const SNAP: u8 = flags::SNAPSHOT;
    const LAST: u8 = flags::LAST;
    const BAD: u8 = flags::MAYBE_BAD_BOOK;

    /// A snapshot (clear, a bid, an ask), then live: an add, a modify, a trade
    /// that fills and cancels the ask, a sideless add closing a moment, a
    /// record with a bad book.
    fn records() -> Vec<MboMsg> {
        vec![
            rec(1, b'R', b'N', 0, i64::MIN, 0, SNAP),
            rec(2, b'A', b'B', 11, 100_250_000_000, 5, SNAP),
            rec(3, b'A', b'A', 12, 100_500_000_000, 7, SNAP | LAST),
            rec(4, b'A', b'B', 13, 100_000_000_000, 3, LAST),
            rec(5, b'M', b'B', 13, 100_250_000_000, 2, LAST),
            rec(6, b'T', b'B', 0, 100_500_000_000, 4, 0),
            rec(6, b'F', b'A', 12, 100_500_000_000, 4, 0),
            rec(6, b'C', b'A', 12, 100_500_000_000, 3, LAST),
            rec(7, b'A', b'N', 14, 100_000_000_000, 1, LAST),
            rec(8, b'A', b'A', 15, 100_750_000_000, 6, LAST | BAD),
        ]
    }

    #[test]
    #[ignore = "writes tests/mbo/synthetic.dbn"]
    fn write_mbo_fixture() {
        let meta = Metadata::builder()
            .dataset("GLBX.MDP3".to_string())
            .schema(Some(Schema::Mbo))
            .start(1)
            .stype_in(Some(SType::RawSymbol))
            .stype_out(SType::InstrumentId)
            .build();
        let mut bytes = Vec::new();
        let mut enc = databento::dbn::encode::dbn::Encoder::new(&mut bytes, &meta).unwrap();
        for r in records() {
            enc.encode_record(&r).unwrap();
        }
        std::fs::create_dir_all(path().parent().unwrap()).unwrap();
        std::fs::write(path(), bytes).unwrap();
    }

    fn ev(
        ts: i64,
        action: OrderAction,
        id: u64,
        bid: bool,
        price: i64,
        size: u32,
        last: bool,
    ) -> OrderEvent {
        OrderEvent {
            ts_event: ts,
            action,
            order_id: id,
            bid,
            price: Decimal::new(price, 2),
            size: Decimal::from(size),
            last,
        }
    }

    #[test]
    fn the_fixture_decodes_to_its_events() {
        let file = std::fs::read(path()).expect("run write_mbo_fixture");
        let mut dec = databento::dbn::decode::dbn::Decoder::new(file.as_slice()).unwrap();
        assert_eq!(dec.metadata().schema, Some(Schema::Mbo));
        let (mut out, mut bads) = (Vec::new(), Vec::new());
        while let Some(m) = dec.decode_record::<MboMsg>().unwrap() {
            let mut bad = false;
            events(m, &mut bad, &mut out);
            bads.push(bad);
        }
        let zero = |ts, action, last| OrderEvent {
            ts_event: ts,
            action,
            order_id: 0,
            bid: false,
            price: Decimal::ZERO,
            size: Decimal::ZERO,
            last,
        };
        use OrderAction::*;
        let want = vec![
            zero(1, Clear, false),
            ev(2, Add, 11, true, 10025, 5, false),
            ev(3, Add, 12, false, 10050, 7, true),
            ev(4, Add, 13, true, 10000, 3, true),
            ev(5, Modify, 13, true, 10025, 2, true),
            ev(6, Fill, 12, false, 10050, 4, false),
            ev(6, Reduce, 12, false, 10050, 3, true),
            zero(7, Nothing, true),
            zero(8, Gap, false),
            ev(8, Add, 15, false, 10075, 6, true),
        ];
        assert_eq!(out, want);
        assert_eq!(
            bads,
            [
                false, false, false, false, false, false, false, false, false, true
            ]
        );
    }
}
