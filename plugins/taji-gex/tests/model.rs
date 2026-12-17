use std::collections::BTreeMap;

use jiff::civil::Date;
use taji_gex::model::{
    Contract, Expiries, ExpiryRow, Lens, Opts, Right, StrikeRow, Units, expected_move, expires_at,
    greeks, snapshot,
};

#[derive(Debug)]
enum Json {
    Null,
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(BTreeMap<String, Json>),
}

impl Json {
    fn as_obj(&self) -> &BTreeMap<String, Json> {
        match self {
            Json::Obj(m) => m,
            _ => panic!("expected object, got {self:?}"),
        }
    }

    fn as_arr(&self) -> &[Json] {
        match self {
            Json::Arr(a) => a,
            _ => panic!("expected array, got {self:?}"),
        }
    }

    fn as_str(&self) -> &str {
        match self {
            Json::Str(s) => s,
            _ => panic!("expected string, got {self:?}"),
        }
    }

    fn as_f64(&self) -> f64 {
        match self {
            Json::Num(n) => *n,
            _ => panic!("expected number, got {self:?}"),
        }
    }

    fn as_i64(&self) -> i64 {
        #[allow(clippy::cast_possible_truncation)]
        {
            self.as_f64() as i64
        }
    }

    fn as_opt_f64(&self) -> Option<f64> {
        match self {
            Json::Null => None,
            Json::Num(n) => Some(*n),
            _ => panic!("expected null or number, got {self:?}"),
        }
    }

    fn get(&self, key: &str) -> &Json {
        self.as_obj()
            .get(key)
            .unwrap_or_else(|| panic!("missing key {key}"))
    }
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            bytes: src.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> u8 {
        self.skip_ws();
        self.bytes[self.pos]
    }

    fn expect(&mut self, b: u8) {
        self.skip_ws();
        assert_eq!(self.bytes[self.pos], b, "unexpected byte at {}", self.pos);
        self.pos += 1;
    }

    fn parse_value(&mut self) -> Json {
        match self.peek() {
            b'{' => self.parse_obj(),
            b'[' => self.parse_arr(),
            b'"' => Json::Str(self.parse_str()),
            b'n' => {
                assert_eq!(&self.bytes[self.pos..self.pos + 4], b"null");
                self.pos += 4;
                Json::Null
            }
            _ => Json::Num(self.parse_num()),
        }
    }

    fn parse_str(&mut self) -> String {
        self.expect(b'"');
        let start = self.pos;
        while self.bytes[self.pos] != b'"' {
            self.pos += 1;
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos])
            .expect("utf8")
            .to_owned();
        self.pos += 1;
        s
    }

    fn parse_num(&mut self) -> f64 {
        self.skip_ws();
        let start = self.pos;
        while self.pos < self.bytes.len() {
            match self.bytes[self.pos] {
                b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E' => self.pos += 1,
                _ => break,
            }
        }
        std::str::from_utf8(&self.bytes[start..self.pos])
            .expect("utf8")
            .parse()
            .expect("number")
    }

    fn parse_arr(&mut self) -> Json {
        self.expect(b'[');
        let mut out = Vec::new();
        if self.peek() == b']' {
            self.pos += 1;
            return Json::Arr(out);
        }
        loop {
            out.push(self.parse_value());
            match self.peek() {
                b',' => self.pos += 1,
                b']' => {
                    self.pos += 1;
                    return Json::Arr(out);
                }
                other => panic!("unexpected byte {other} in array"),
            }
        }
    }

    fn parse_obj(&mut self) -> Json {
        self.expect(b'{');
        let mut out = BTreeMap::new();
        if self.peek() == b'}' {
            self.pos += 1;
            return Json::Obj(out);
        }
        loop {
            let k = self.parse_str();
            self.expect(b':');
            let v = self.parse_value();
            out.insert(k, v);
            match self.peek() {
                b',' => self.pos += 1,
                b'}' => {
                    self.pos += 1;
                    return Json::Obj(out);
                }
                other => panic!("unexpected byte {other} in object"),
            }
        }
    }
}

fn assert_close(got: f64, want: f64, label: &str) {
    let tol = 1e-9_f64.max(1e-9 * want.abs());
    let diff = (got - want).abs();
    assert!(
        diff <= tol,
        "{label}: got {got} want {want} (diff {diff} > tol {tol})"
    );
}

fn assert_exact_price(got: Option<f64>, want: Option<f64>, label: &str) {
    assert_eq!(got, want, "{label}: got {got:?} want {want:?}");
}

#[test]
fn matches_python_reference_fixture() {
    let fixture = Parser::new(include_str!("fixture.json")).parse_value();
    let now_utc = fixture.get("now_utc").as_i64();
    let spot = fixture.get("spot").as_f64();
    let rate = fixture.get("rate").as_f64();
    let window_pct = fixture.get("window_pct").as_f64();

    let contracts: Vec<Contract> = fixture
        .get("contracts")
        .as_arr()
        .iter()
        .map(|c| Contract {
            strike: c.get("strike").as_f64(),
            right: match c.get("right").as_str() {
                "call" => Right::Call,
                "put" => Right::Put,
                r => panic!("unknown right {r}"),
            },
            expiry: c.get("expiry").as_str().parse().expect("date"),
            expires_utc: c.get("expires_utc").as_i64(),
            iv: Some(c.get("iv").as_f64()),
            oi: c.get("oi").as_f64(),
            multiplier: c.get("multiplier").as_f64(),
        })
        .collect();

    let lenses = [
        ("gamma", Lens::Gamma),
        ("delta", Lens::Delta),
        ("vanna", Lens::Vanna),
        ("charm", Lens::Charm),
        ("vega", Lens::Vega),
        ("iv_oi", Lens::IvOi),
        ("oi", Lens::Oi),
    ];
    let units = [("usd", Units::Usd), ("underlying", Units::Underlying)];

    let cases = fixture.get("cases");
    for (lname, lens) in lenses {
        for (uname, unit) in units {
            let key = format!("{lname}:{uname}");
            let want = cases.get(&key);
            let opts = Opts {
                lens,
                expiries: Expiries::All,
                units: unit,
                rate,
                black76: false,
                window_pct,
            };
            let got = snapshot(&contracts, spot, now_utc, &opts)
                .unwrap_or_else(|| panic!("{key}: expected Some"));

            let wl = want.get("levels");
            assert_close(
                got.levels.net,
                wl.get("net").as_f64(),
                &format!("{key}.net"),
            );
            assert_close(
                got.levels.calls,
                wl.get("calls").as_f64(),
                &format!("{key}.calls"),
            );
            assert_close(
                got.levels.puts,
                wl.get("puts").as_f64(),
                &format!("{key}.puts"),
            );
            assert_close(
                got.levels.same_day,
                wl.get("same_day").as_f64(),
                &format!("{key}.same_day"),
            );
            assert_close(
                got.levels.above_spot,
                wl.get("above_spot").as_f64(),
                &format!("{key}.above_spot"),
            );
            assert_close(
                got.levels.below_spot,
                wl.get("below_spot").as_f64(),
                &format!("{key}.below_spot"),
            );

            assert_exact_price(
                got.levels.flip,
                wl.get("flip").as_opt_f64(),
                &format!("{key}.flip"),
            );
            assert_exact_price(
                got.levels.call_wall,
                wl.get("call_wall").as_opt_f64(),
                &format!("{key}.call_wall"),
            );
            assert_exact_price(
                got.levels.put_wall,
                wl.get("put_wall").as_opt_f64(),
                &format!("{key}.put_wall"),
            );
            assert_exact_price(
                got.levels.magnet,
                wl.get("magnet").as_opt_f64(),
                &format!("{key}.magnet"),
            );
            assert_exact_price(
                got.levels.max_pain,
                wl.get("max_pain").as_opt_f64(),
                &format!("{key}.max_pain"),
            );

            let ws = want.get("strikes").as_arr();
            assert_eq!(got.strikes.len(), ws.len(), "{key}.strikes.len");
            for (i, (g, w)) in got.strikes.iter().zip(ws.iter()).enumerate() {
                let p = format!("{key}.strikes[{i}]");
                let StrikeRow {
                    price,
                    value,
                    calls,
                    puts,
                    d0,
                    d1_7,
                    d8_30,
                    d31_60,
                    d61_120,
                    d121,
                } = *g;
                assert_eq!(price, w.get("price").as_f64(), "{p}.price");
                assert_close(value, w.get("value").as_f64(), &format!("{p}.value"));
                assert_close(calls, w.get("calls").as_f64(), &format!("{p}.calls"));
                assert_close(puts, w.get("puts").as_f64(), &format!("{p}.puts"));
                assert_close(d0, w.get("d0").as_f64(), &format!("{p}.d0"));
                assert_close(d1_7, w.get("d1_7").as_f64(), &format!("{p}.d1_7"));
                assert_close(d8_30, w.get("d8_30").as_f64(), &format!("{p}.d8_30"));
                assert_close(d31_60, w.get("d31_60").as_f64(), &format!("{p}.d31_60"));
                assert_close(d61_120, w.get("d61_120").as_f64(), &format!("{p}.d61_120"));
                assert_close(d121, w.get("d121").as_f64(), &format!("{p}.d121"));
            }

            let wc = want.get("curve").as_arr();
            assert_eq!(got.curve.len(), wc.len(), "{key}.curve.len");
            for (i, (&(gp, gv), w)) in got.curve.iter().zip(wc.iter()).enumerate() {
                let pair = w.as_arr();
                assert_close(gp, pair[0].as_f64(), &format!("{key}.curve[{i}].price"));
                assert_close(gv, pair[1].as_f64(), &format!("{key}.curve[{i}].value"));
            }

            let we = want.get("expiries").as_arr();
            assert_eq!(got.expiries.len(), we.len(), "{key}.expiries.len");
            for (i, (g, w)) in got.expiries.iter().zip(we.iter()).enumerate() {
                let p = format!("{key}.expiries[{i}]");
                let ExpiryRow {
                    expiry_utc,
                    net,
                    calls,
                    puts,
                } = *g;
                assert_eq!(expiry_utc, w.get("expiry_utc").as_i64(), "{p}.expiry_utc");
                assert_close(net, w.get("net").as_f64(), &format!("{p}.net"));
                assert_close(calls, w.get("calls").as_f64(), &format!("{p}.calls"));
                assert_close(puts, w.get("puts").as_f64(), &format!("{p}.puts"));
            }

            println!(
                "rust {key:18} net={:18.6} py_net={:18.6}",
                got.levels.net,
                wl.get("net").as_f64()
            );
        }
    }
}

#[test]
fn greeks_match_finite_differences() {
    let s = 6000.0;
    let k = 5950.0;
    let t = 18.25 / 365.0;
    let iv = 0.21;
    let r = 0.04;
    let ds = 1e-3;
    let div = 1e-6;
    let dt = 1e-7;

    for black76 in [false, true] {
        for right in [Right::Call, Right::Put] {
            let g = greeks(s, k, t, iv, r, right, black76);
            let fd_gamma = (greeks(s + ds, k, t, iv, r, right, black76).delta
                - greeks(s - ds, k, t, iv, r, right, black76).delta)
                / (2.0 * ds);
            let fd_vanna = (greeks(s, k, t, iv + div, r, right, black76).delta
                - greeks(s, k, t, iv - div, r, right, black76).delta)
                / (2.0 * div);
            let fd_charm = -(greeks(s, k, t + dt, iv, r, right, black76).delta
                - greeks(s, k, t - dt, iv, r, right, black76).delta)
                / (2.0 * dt);

            for (name, analytic, numeric) in [
                ("gamma", g.gamma, fd_gamma),
                ("vanna", g.vanna, fd_vanna),
                ("charm", g.charm, fd_charm),
            ] {
                let tol = 1e-6 * numeric.abs().max(1.0);
                assert!(
                    (analytic - numeric).abs() <= tol,
                    "{name} (black76={black76}, {right:?}): {analytic} vs {numeric}"
                );
            }
        }
    }
}

#[test]
fn black76_delta_put_call_parity() {
    for (s, k, t, iv, r) in [
        (6000.0, 6000.0, 30.0 / 365.0, 0.18, 0.045),
        (5800.0, 6100.0, 90.0 / 365.0, 0.25, 0.05),
        (6250.0, 5900.0, 7.0 / 365.0, 0.14, 0.0),
    ] {
        let call = greeks(s, k, t, iv, r, Right::Call, true);
        let put = greeks(s, k, t, iv, r, Right::Put, true);
        let want = (-r * t).exp();
        assert_close(call.delta - put.delta, want, "black76 delta parity");
    }
}

fn contract_on(expiry: Date) -> Contract {
    Contract {
        strike: 100.0,
        right: Right::Call,
        expiry,
        expires_utc: expires_at(expiry, None, false),
        iv: Some(0.2),
        oi: 10.0,
        multiplier: 100.0,
    }
}

fn selected_expiries(today: Date, candidates: &[Date], preset: Expiries) -> Vec<Date> {
    let now_utc = today
        .at(10, 0, 0, 0)
        .in_tz("America/New_York")
        .expect("tz")
        .timestamp()
        .as_second();
    let contracts: Vec<Contract> = candidates.iter().copied().map(contract_on).collect();
    let opts = Opts {
        lens: Lens::Oi,
        expiries: preset,
        ..Opts::default()
    };
    let Some(snap) = snapshot(&contracts, 100.0, now_utc, &opts) else {
        return Vec::new();
    };
    candidates
        .iter()
        .copied()
        .filter(|d| {
            let utc = expires_at(*d, None, false);
            snap.expiries.iter().any(|e| e.expiry_utc == utc)
        })
        .collect()
}

fn d(y: i16, m: i8, day: i8) -> Date {
    Date::new(y, m, day).expect("date")
}

#[test]
fn expiry_presets_on_hand_picked_calendars() {
    // 1. A Friday: 2026-05-01 (Friday). Next Friday: 2026-05-08.
    //    May 2026 third Friday = 2026-05-15; June 2026 third Friday = 2026-06-19 (also Q opex).
    let fri = d(2026, 5, 1);
    let cands = [
        d(2026, 5, 1),
        d(2026, 5, 4),
        d(2026, 5, 8),
        d(2026, 5, 15),
        d(2026, 6, 1),
        d(2026, 6, 19),
        d(2026, 6, 26),
    ];
    assert_eq!(selected_expiries(fri, &cands, Expiries::All), cands);
    assert_eq!(
        selected_expiries(fri, &cands, Expiries::ZeroDte),
        [d(2026, 5, 1)]
    );
    assert_eq!(
        selected_expiries(fri, &cands, Expiries::Front),
        [d(2026, 5, 1)]
    );
    assert_eq!(
        selected_expiries(fri, &cands, Expiries::Week),
        [d(2026, 5, 1), d(2026, 5, 4), d(2026, 5, 8)]
    );
    assert_eq!(
        selected_expiries(fri, &cands, Expiries::Month),
        [
            d(2026, 5, 1),
            d(2026, 5, 4),
            d(2026, 5, 8),
            d(2026, 5, 15),
            d(2026, 6, 1),
        ]
    );
    assert_eq!(
        selected_expiries(fri, &cands, Expiries::ToFriday),
        [d(2026, 5, 1)]
    );
    assert_eq!(
        selected_expiries(fri, &cands, Expiries::ToNextFriday),
        [d(2026, 5, 1), d(2026, 5, 4), d(2026, 5, 8)]
    );
    assert_eq!(
        selected_expiries(fri, &cands, Expiries::ToOpex),
        [d(2026, 5, 1), d(2026, 5, 4), d(2026, 5, 8), d(2026, 5, 15)]
    );
    assert_eq!(
        selected_expiries(fri, &cands, Expiries::ToNextOpex),
        [
            d(2026, 5, 1),
            d(2026, 5, 4),
            d(2026, 5, 8),
            d(2026, 5, 15),
            d(2026, 6, 1),
            d(2026, 6, 19),
        ]
    );
    assert_eq!(
        selected_expiries(fri, &cands, Expiries::ToQOpex),
        [
            d(2026, 5, 1),
            d(2026, 5, 4),
            d(2026, 5, 8),
            d(2026, 5, 15),
            d(2026, 6, 1),
            d(2026, 6, 19),
        ]
    );

    // 2. A Saturday: 2026-05-02. This week's Friday is next Friday 2026-05-08; next is 2026-05-15.
    let sat = d(2026, 5, 2);
    let sat_cands = [d(2026, 5, 4), d(2026, 5, 8), d(2026, 5, 15), d(2026, 5, 22)];
    assert_eq!(selected_expiries(sat, &sat_cands, Expiries::ZeroDte), []);
    assert_eq!(
        selected_expiries(sat, &sat_cands, Expiries::ToFriday),
        [d(2026, 5, 4), d(2026, 5, 8)]
    );
    assert_eq!(
        selected_expiries(sat, &sat_cands, Expiries::ToNextFriday),
        [d(2026, 5, 4), d(2026, 5, 8), d(2026, 5, 15)]
    );
    assert_eq!(
        selected_expiries(sat, &sat_cands, Expiries::Front),
        [d(2026, 5, 4)]
    );

    // 3. An opex week: May 2026 opex is 2026-05-15.
    //    On Thursday 2026-05-14: to_opex = 2026-05-15, to_next_opex = 2026-06-19.
    //    On Saturday 2026-05-16 (past May opex): to_opex = 2026-06-19, to_next_opex = 2026-07-17.
    let opex_cands = [
        d(2026, 5, 15),
        d(2026, 5, 22),
        d(2026, 6, 19),
        d(2026, 7, 17),
        d(2026, 7, 24),
    ];
    assert_eq!(
        selected_expiries(d(2026, 5, 14), &opex_cands, Expiries::ToOpex),
        [d(2026, 5, 15)]
    );
    assert_eq!(
        selected_expiries(d(2026, 5, 14), &opex_cands, Expiries::ToNextOpex),
        [d(2026, 5, 15), d(2026, 5, 22), d(2026, 6, 19)]
    );
    assert_eq!(
        selected_expiries(d(2026, 5, 16), &opex_cands, Expiries::ToOpex),
        [d(2026, 5, 22), d(2026, 6, 19)]
    );
    assert_eq!(
        selected_expiries(d(2026, 5, 16), &opex_cands, Expiries::ToNextOpex),
        [d(2026, 5, 22), d(2026, 6, 19), d(2026, 7, 17)]
    );

    // 4. A December: Dec 2026 opex is 2026-12-18 (year roll to Jan 2027 = 2027-01-15,
    //    Feb 2027 = 2027-02-19, Q opex Mar 2027 = 2027-03-19).
    let dec_cands = [
        d(2026, 12, 18),
        d(2026, 12, 24),
        d(2027, 1, 15),
        d(2027, 2, 19),
        d(2027, 3, 19),
        d(2027, 3, 26),
    ];
    assert_eq!(
        selected_expiries(d(2026, 12, 18), &dec_cands, Expiries::ToOpex),
        [d(2026, 12, 18)]
    );
    assert_eq!(
        selected_expiries(d(2026, 12, 18), &dec_cands, Expiries::ToNextOpex),
        [d(2026, 12, 18), d(2026, 12, 24), d(2027, 1, 15)]
    );
    assert_eq!(
        selected_expiries(d(2026, 12, 18), &dec_cands, Expiries::ToQOpex),
        [d(2026, 12, 18)]
    );
    assert_eq!(
        selected_expiries(d(2026, 12, 19), &dec_cands, Expiries::ToOpex),
        [d(2026, 12, 24), d(2027, 1, 15)]
    );
    assert_eq!(
        selected_expiries(d(2026, 12, 19), &dec_cands, Expiries::ToNextOpex),
        [d(2026, 12, 24), d(2027, 1, 15), d(2027, 2, 19)]
    );
    assert_eq!(
        selected_expiries(d(2026, 12, 19), &dec_cands, Expiries::ToQOpex),
        [
            d(2026, 12, 24),
            d(2027, 1, 15),
            d(2027, 2, 19),
            d(2027, 3, 19),
        ]
    );
}

#[test]
fn no_spot_or_no_priced_contract_returns_none() {
    let expiry = d(2026, 12, 18);
    let exp_utc = expires_at(expiry, None, false);
    let now_utc = exp_utc - 86_400;
    let valid = Contract {
        strike: 100.0,
        right: Right::Call,
        expiry,
        expires_utc: exp_utc,
        iv: Some(0.2),
        oi: 10.0,
        multiplier: 100.0,
    };
    let opts = Opts::default();

    assert!(snapshot(&[valid], 0.0, now_utc, &opts).is_none());
    assert!(snapshot(&[valid], -50.0, now_utc, &opts).is_none());
    assert!(snapshot(&[valid], f64::NAN, now_utc, &opts).is_none());
    assert!(snapshot(&[], 100.0, now_utc, &opts).is_none());

    let unpriced = [
        Contract {
            iv: Some(0.0),
            ..valid
        },
        Contract { oi: 0.0, ..valid },
        Contract {
            expires_utc: now_utc,
            ..valid
        },
        Contract {
            expires_utc: now_utc - 1,
            ..valid
        },
    ];
    assert!(snapshot(&unpriced, 100.0, now_utc, &opts).is_none());
}

#[test]
fn expires_at_respects_override_and_settlement() {
    let day = d(2026, 12, 18);
    assert_eq!(expires_at(day, Some(1_700_000_000), false), 1_700_000_000);
    // Dec 18 is EST (UTC-5): 09:30 -> 14:30Z, 16:00 -> 21:00Z.
    let am = expires_at(day, None, true);
    let pm = expires_at(day, None, false);
    assert_eq!(pm - am, (6 * 60 + 30) * 60);
    assert_eq!(
        jiff::Timestamp::from_second(pm).unwrap().to_string(),
        "2026-12-18T21:00:00Z"
    );
    assert_eq!(
        jiff::Timestamp::from_second(am).unwrap().to_string(),
        "2026-12-18T14:30:00Z"
    );
}

#[test]
fn ties_max_pain_and_zero_net_flip() {
    let exp = d(2026, 12, 18);
    let exp_utc = expires_at(exp, None, false);
    let now_utc = exp_utc - 10 * 86_400;

    // Equal call and put OI at 95 and 105 around spot 100 -> lower strike wins ties.
    let c = |strike, right, oi| Contract {
        strike,
        right,
        expiry: exp,
        expires_utc: exp_utc,
        iv: Some(0.2),
        oi,
        multiplier: 100.0,
    };
    let contracts = [
        c(95.0, Right::Call, 100.0),
        c(105.0, Right::Put, 100.0),
        c(100.0, Right::Call, 50.0),
        c(100.0, Right::Put, 50.0),
    ];
    let snap = snapshot(&contracts, 100.0, now_utc, &Opts::default()).expect("snap");
    // Payout at 95: put@105 pays 10*100*100 + put@100 pays 5*50*100 = 125_000.
    // Payout at 100: call@95 pays 5*100*100 + put@105 pays 5*100*100 = 100_000 (minimum!).
    // Payout at 105: call@95 pays 10*100*100 + call@100 pays 5*50*100 = 125_000.
    assert_eq!(snap.levels.max_pain, Some(100.0));

    // Exact 0 net at spot (symmetric call and put at same strike under gamma -> net == 0).
    let sym = [c(100.0, Right::Call, 100.0), c(100.0, Right::Put, 100.0)];
    let snap_zero = snapshot(&sym, 100.0, now_utc, &Opts::default()).expect("snap");
    assert_eq!(snap_zero.levels.net, 0.0);
    assert_eq!(snap_zero.levels.flip, Some(100.0));
    assert_eq!(snap_zero.levels.call_wall, None);
    assert_eq!(snap_zero.levels.put_wall, None);
}

#[test]
fn max_pain_counts_contracts_with_no_iv_and_exposure_does_not() {
    let exp = d(2026, 12, 18);
    let exp_utc = expires_at(exp, None, false);
    let now_utc = exp_utc - 10 * 86_400;
    let c = |strike, right, oi| Contract {
        strike,
        right,
        expiry: exp,
        expires_utc: exp_utc,
        iv: Some(0.2),
        oi,
        multiplier: 100.0,
    };
    let priced = [
        c(100.0, Right::Call, 10.0),
        c(100.0, Right::Put, 10.0),
        c(110.0, Right::Put, 20.0),
    ];
    let base = snapshot(&priced, 100.0, now_utc, &Opts::default()).expect("snap");
    // Payout per 100 shares of OI at 100: 200 (put@110); at 110: 100 (call@100); at 90: n/a.
    assert_eq!(base.levels.max_pain, Some(110.0));

    // A deep ITM call at 90 with 1000 OI: payout at 90 is 500, at 100 is 10_200, at 110 is 20_100.
    for iv in [None, Some(0.0)] {
        let deep = Contract {
            iv,
            ..c(90.0, Right::Call, 1000.0)
        };
        let with = snapshot(
            &[priced[0], priced[1], priced[2], deep],
            100.0,
            now_utc,
            &Opts::default(),
        )
        .expect("snap");
        assert_eq!(with.levels.max_pain, Some(90.0), "iv {iv:?}");
        let no_pain = |s: &taji_gex::model::Snapshot| taji_gex::model::Levels {
            max_pain: None,
            ..s.levels
        };
        assert_eq!(no_pain(&with), no_pain(&base), "iv {iv:?}");
        assert_eq!(with.strikes, base.strikes, "iv {iv:?}");
        assert_eq!(with.curve, base.curve, "iv {iv:?}");
    }
}

fn leg(strike: f64, right: Right, expiry: Date, iv: Option<f64>) -> Contract {
    Contract {
        strike,
        right,
        expiry,
        expires_utc: expires_at(expiry, None, false),
        iv,
        oi: 10.0,
        multiplier: 100.0,
    }
}

/// The front expiry's call and put at 100 (iv 0.19, 0.21: ATM 0.20) among a strike with another iv
/// and a later expiry with another.
fn planted_chain() -> (Vec<Contract>, i64) {
    let (front, later) = (d(2026, 12, 18), d(2027, 1, 15));
    let contracts = vec![
        leg(100.0, Right::Call, front, Some(0.19)),
        leg(100.0, Right::Put, front, Some(0.21)),
        leg(110.0, Right::Call, front, Some(0.50)),
        leg(100.0, Right::Call, later, Some(0.40)),
        leg(100.0, Right::Put, later, Some(0.40)),
    ];
    (contracts, expires_at(front, None, false) - 86_400)
}

#[test]
fn the_expected_move_is_the_front_atm_iv_for_one_day_off_the_prior_close() {
    let (contracts, now_utc) = planted_chain();
    let snap = snapshot(&contracts, 100.0, now_utc, &Opts::default()).unwrap();
    assert_close(snap.front_iv.unwrap(), 0.20, "front atm iv");

    let m = expected_move(snap.front_iv, Some(100.0), 100.0).unwrap();
    let want = 100.0 * 0.20 * (1.0f64 / 365.0).sqrt();
    assert_close(m.half, want, "move");
    assert!((m.half - 1.047).abs() < 1e-3, "{}", m.half);
    assert_close(m.low, 100.0 - want, "low");
    assert_close(m.high, 100.0 + want, "high");
    assert_eq!(m.used, 0);
}

#[test]
fn the_move_used_is_the_whole_percent_spot_has_travelled_from_the_reference() {
    let m = expected_move(Some(0.20), Some(100.0), 100.52).unwrap();
    assert_eq!(m.used, 50);
    let m = expected_move(Some(0.20), Some(100.0), 99.48).unwrap();
    assert_eq!(m.used, 50);
}

#[test]
fn the_expected_move_is_null_without_a_front_iv_or_a_prior_close() {
    assert!(expected_move(None, Some(100.0), 100.0).is_none());
    assert!(expected_move(Some(0.2), None, 100.0).is_none());
    assert!(expected_move(Some(0.2), Some(0.0), 100.0).is_none());

    let now_utc = planted_chain().1;
    let contracts = [
        leg(100.0, Right::Call, d(2026, 12, 18), None),
        leg(100.0, Right::Put, d(2027, 1, 15), Some(0.3)),
    ];
    // The front expiry (the earliest with an iv) is the later one here: its iv is the ATM one.
    let snap = snapshot(&contracts, 100.0, now_utc, &Opts::default()).unwrap();
    assert_close(
        snap.front_iv.unwrap(),
        0.3,
        "front iv skips an expiry with none",
    );
}
