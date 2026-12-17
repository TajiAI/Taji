use taji::*;

/// Days since 1970-01-01 of a `yyyymmdd` date (Hinnant's days_from_civil).
fn day_number(ymd: f64) -> f64 {
    let m = (ymd / 100.0).floor() % 100.0;
    let y = (ymd / 10000.0).floor() - if m <= 2.0 { 1.0 } else { 0.0 };
    let era = (y / 400.0).floor();
    let yoe = y - era * 400.0;
    let doy =
        ((153.0 * if m > 2.0 { m - 3.0 } else { m + 9.0 } + 2.0) / 5.0).floor() + ymd % 100.0 - 1.0;
    era * 146097.0 + yoe * 365.0 + (yoe / 4.0).floor() - (yoe / 100.0).floor() + doy - 719468.0
}

#[derive(Clone)]
pub struct GexExpiries {
    lens: &'static str,
    units: &'static str,
    expiry: ListColumn,
    net: ListColumn,
}

impl Indicator for GexExpiries {
    const NAME: &'static str = "GEX by expiry";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let lens = d.choice(
            "lens",
            "gamma",
            &["gamma", "delta", "vanna", "charm", "vega", "iv_oi", "oi"],
        );
        d.choice(
            "expiries",
            "all",
            &[
                "all",
                "0dte",
                "week",
                "month",
                "front",
                "to_friday",
                "to_next_friday",
                "to_opex",
                "to_next_opex",
                "to_q_opex",
            ],
        );
        let units = d.choice("units", "usd", &["usd", "underlying"]);
        let gex = d
            .product("gex", "taji-gex.expiries")
            .word_input("lens", "lens")
            .word_input("expiries", "expiries")
            .word_input("units", "units")
            .done();
        GexExpiries {
            lens,
            units,
            expiry: d.list(gex, "expiry"),
            net: d.list(gex, "net"),
        }
    }

    fn next(&mut self, bar: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
        // The panel is the last call's, so only the last bar draws it.
        if !ctx.last || ctx.none(self.expiry) || ctx.none(self.net) {
            return;
        }
        let at = ctx.list(self.expiry);
        let nets = ctx.list(self.net);
        let l = self.lens;
        let unit = if l == "oi" || l == "iv_oi" {
            Unit::Count
        } else if self.units == "usd" {
            Unit::Usd
        } else {
            Unit::Shares
        };
        let today = day_number(bar.date);
        let categories = (0..at.len().min(50))
            .map(|i| {
                // An expiry falls 13:00 to 16:15 New York, the same date at UTC-4 and UTC-5, so -5 h reads its date.
                let t = at[i] - 5.0 * 3600.0;
                let days = (t / 86400.0).floor() - today;
                BarsCategory {
                    label: text::format("{0,date,MMM d}", &[text::Arg::from(t * 1000.0)]),
                    value: nets[i],
                    sub: if days == 0.0 {
                        String::from("0DTE")
                    } else {
                        format!("{}d", days as i64)
                    },
                }
            })
            .collect();
        out.bars_panel(Some(BarsPanel {
            caption: String::new(),
            unit,
            signed: true,
            estimate: true,
            categories,
        }));
    }
}

taji::export!(GexExpiries);
