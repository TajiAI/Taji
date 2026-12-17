fn tape(p: &mut taji_sdk::Plugin) {
    p.product::<Tape>().live(|cx, sub| {
        // The kernel keeps one row an instant, so an instant's batches fold into one row,
        // pushed once the next instant's batch or the feed's end closes it.
        let mut open: Option<Tape> = None;
        for batch in cx.stream(taji_sdk::hub::Trades::of(sub.item()))? {
            let lost = batch.gap.map_or(0, |g| g.to_seq - g.from_seq + 1);
            let lost = i64::try_from(lost).unwrap_or(i64::MAX);
            let volume: taji_sdk::Decimal = batch.rows.iter().filter_map(|t| t.size).sum();
            match &mut open {
                Some(tape) if tape.ts_utc == batch.knowable_utc => {
                    tape.volume += volume;
                    tape.lost = tape.lost.saturating_add(lost);
                }
                _ => {
                    let closed = open.replace(Tape {
                        ts_utc: batch.knowable_utc,
                        volume,
                        lost,
                    });
                    if closed.is_some_and(|tape| sub.push(tape).is_err()) {
                        return Ok(());
                    }
                }
            }
        }
        if let Some(tape) = open {
            let _ = sub.push(tape);
        }
        Ok(())
    });
}
