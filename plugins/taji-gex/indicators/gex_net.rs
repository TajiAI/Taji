use taji::*;

const LENSES: [&str; 7] = ["gamma", "delta", "vanna", "charm", "vega", "iv_oi", "oi"];
const NAMES: [&str; 7] = ["gamma", "delta", "vanna", "charm", "vega", "IV x OI", "OI"];
const PER: [&str; 7] = [
    "per 1% move",
    "of delta",
    "per unit of IV",
    "per calendar day",
    "per vol point",
    "IV x contracts",
    "contracts",
];
const EXPIRIES: [&str; 10] = [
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
];

#[derive(Clone)]
pub struct GexNet {
    lens: &'static str,
    units: &'static str,
    net_col: NumberColumn,
    same_day: NumberColumn,
    calls: NumberColumn,
    puts: NumberColumn,
    magnet: NumberColumn,
    flip: NumberColumn,
    above_spot: NumberColumn,
    below_spot: NumberColumn,
    net: Plot,
}

impl Indicator for GexNet {
    const NAME: &'static str = "GEX net";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let lens = d.choice("lens", "gamma", &LENSES);
        d.choice("expiries", "all", &EXPIRIES);
        let units = d.choice("units", "usd", &["usd", "underlying"]);
        let gex = d
            .product("gex", "taji-gex.levels")
            .word_input("lens", "lens")
            .word_input("expiries", "expiries")
            .word_input("units", "units")
            .done();
        let net_col = d.number(gex, "net");
        let same_day = d.number(gex, "same_day");
        let calls = d.number(gex, "calls");
        let puts = d.number(gex, "puts");
        let magnet = d.number(gex, "magnet");
        let flip = d.number(gex, "flip");
        let above_spot = d.number(gex, "above_spot");
        let below_spot = d.number(gex, "below_spot");
        let net = d.plot("net", Kind::Line);
        d.title(net, "Net");
        d.unit(net, Unit::Usd);
        d.levels("zero", &[0.0]);
        GexNet {
            lens,
            units,
            net_col,
            same_day,
            calls,
            puts,
            magnet,
            flip,
            above_spot,
            below_spot,
            net,
        }
    }

    fn next(&mut self, _bar: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
        let v = ctx.number(self.net_col);
        out.set(self.net, v);
        if !ctx.last {
            return;
        }
        let l = self.lens;
        let k = LENSES
            .iter()
            .position(|x| *x == l)
            .expect("a lens of LENSES");
        let count = l == "oi" || l == "iv_oi";
        // `underlying` restates the spot-scaled lenses in shares; vega is not one, so it stays in dollars.
        let usd = self.units == "usd" || l == "vega";
        let unit = if count {
            Unit::Count
        } else if usd {
            Unit::Usd
        } else {
            Unit::Shares
        };
        // After the close the last bar can predate every held snapshot: say so rather than show bare dashes.
        let caption = if na(v) {
            String::from("no chain snapshot at or before the last bar")
        } else if count {
            String::from(PER[k])
        } else {
            format!("{}{}", if usd { "USD " } else { "shares " }, PER[k])
        };
        let pill = if v > 0.0 {
            Pill {
                text: format!("Long {}", NAMES[k]),
                tone: Tone::Positive,
            }
        } else if v < 0.0 {
            Pill {
                text: format!("Short {}", NAMES[k]),
                tone: Tone::Negative,
            }
        } else {
            Pill {
                text: String::from(NAMES[k]),
                tone: Tone::Neutral,
            }
        };
        let value = |label: &str, value: f64, unit: Unit, signed: bool| CardValue {
            label: String::from(label),
            value,
            unit,
            signed,
        };
        let values = vec![
            value("Net", v, unit, true),
            value("Same-day", ctx.number(self.same_day), unit, true),
            value("Calls", ctx.number(self.calls), unit, true),
            value("Puts", ctx.number(self.puts), unit, true),
            value("Magnet", ctx.number(self.magnet), Unit::Price, false),
            value("Flip", ctx.number(self.flip), Unit::Price, false),
            value("Above spot", ctx.number(self.above_spot), unit, true),
            value("Below spot", ctx.number(self.below_spot), unit, true),
        ];
        let card = Card {
            pill: Some(pill),
            caption,
            estimate: true,
            values,
        };
        out.card(Position::TopLeft, Some(card));
    }
}

taji::export!(GexNet);
