//! Numbers, dates and times as text: [`to_string`] (Pine's `str.tostring`)
//! and [`format`] (Pine's `str.format`), in UTC and US English, the same on
//! every machine.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt::{self, Write};

use crate::math::floor;

/// How [`to_string`] writes a number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fmt<'a> {
    /// The shortest form that reads back, at most 10 decimals (`1E21` from
    /// 1e21 up).
    Shortest,
    /// Grouped by thousands with the shortest decimals: 1234.5 gives `1,234.5`
    /// (Pine's `""`).
    Grouped,
    /// Padded to `mintick`'s decimals.
    Mintick,
    /// Padded to `mintick`'s decimals with `%` after; the number is not
    /// multiplied.
    Percent,
    /// A whole number under 1,000, else K, M, B or T with up to 3 decimals.
    Volume,
    /// A subset of Java's `DecimalFormat`: `# 0 . , %` and spaces, `%` and
    /// spaces only around the number, at most 20 decimals; `%` multiplies by
    /// 100. Halves round up on the magnitude: `"0.00"` gives `0.13` from 0.125.
    Pattern(&'a str),
}

/// One argument of [`format`]: `Arg::from(1.5)`, `Arg::from("x")`,
/// `Arg::from(true)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Arg<'a> {
    Num(f64),
    Str(&'a str),
    Bool(bool),
}

impl From<f64> for Arg<'_> {
    fn from(x: f64) -> Self {
        Arg::Num(x)
    }
}

impl From<i32> for Arg<'_> {
    fn from(x: i32) -> Self {
        Arg::Num(f64::from(x))
    }
}

impl<'a> From<&'a str> for Arg<'a> {
    fn from(s: &'a str) -> Self {
        Arg::Str(s)
    }
}

impl From<bool> for Arg<'_> {
    fn from(b: bool) -> Self {
        Arg::Bool(b)
    }
}

/// `x` as text. `mintick` is what [`Fmt::Mintick`] and [`Fmt::Percent`] pad
/// to: pass `ctx.syminfo().mintick` for the chart symbol's; na gives 0.01.
/// A bool is not taken: `b.to_string()` gives `true` or `false`, as
/// `series.tostring(b)` did under any format.
/// Panics on a bad pattern or a `mintick` that is not a positive number.
#[must_use]
#[track_caller]
pub fn to_string(x: impl Into<f64>, format: Fmt<'_>, mintick: f64) -> String {
    let x = x.into();
    let what = "text::to_string";
    match format {
        Fmt::Shortest => shortest(x),
        Fmt::Grouped => patterned(what, x, &GROUPED, false),
        Fmt::Mintick | Fmt::Percent => {
            let tick = if mintick.is_nan() { 0.01 } else { mintick };
            let d = tick_digits(tick);
            let p = if d == 0 {
                String::from("0")
            } else {
                format!("0.{}", "0".repeat(d))
            };
            let n = patterned(what, x, &pattern(what, &p), false);
            if format == Fmt::Percent && !x.is_nan() {
                n + "%"
            } else {
                n
            }
        }
        Fmt::Volume => {
            for (at, unit) in [(1e12, "T"), (1e9, "B"), (1e6, "M"), (1e3, "K")] {
                if x.abs() >= at {
                    return patterned(what, x / at, &pattern(what, "#.###"), false) + unit;
                }
            }
            patterned(what, x, &pattern(what, "#"), false)
        }
        Fmt::Pattern(p) => patterned(what, x, &pattern(what, p), false),
    }
}

/// `template` with each `{n}` replaced by `args[n]`: `{n}` as written (a
/// number shortest), `{n,number,<pattern>}` as [`Fmt::Pattern`] but halves to
/// even, `{n,date[,<pattern>]}` and `{n,time[,<pattern>]}` over a time in UTC
/// milliseconds (`MMM d, yyyy` and `h:mm:ss a` by default). A date pattern is
/// a subset of Java's `SimpleDateFormat`: `yyyy yyy yy MMMM MMM MM M dd d D
/// EEEE EEE w HH H hh h mm m ss s SSS a`, `'…'` quoted text; `w` is the US week
/// of the year. Panics on a bad placeholder or pattern.
#[must_use]
#[track_caller]
pub fn format(template: &str, args: &[Arg<'_>]) -> String {
    let mut out = String::new();
    let b = template.as_bytes();
    let mut i = 0;
    while i < template.len() {
        let close = if b[i] == b'{' {
            b[i + 1..]
                .iter()
                .position(|c| matches!(c, b'{' | b'}'))
                .map(|k| i + 1 + k)
                .filter(|&k| b[k] == b'}')
        } else {
            None
        };
        match close {
            Some(close) => {
                out.push_str(&one(&template[i..=close], &template[i + 1..close], args));
                i = close + 1;
            }
            None => {
                let c = template[i..].chars().next().unwrap_or_default();
                out.push(c);
                i += c.len_utf8();
            }
        }
    }
    out
}

#[track_caller]
fn one(all: &str, inner: &str, args: &[Arg<'_>]) -> String {
    let what = "text::format";
    let i = inner.bytes().take_while(u8::is_ascii_digit).count();
    if i == 0 {
        shape(what, all);
    }
    let n = inner[..i]
        .bytes()
        .fold(0.0, |n, d| n * 10.0 + f64::from(d - b'0'));
    let (word, pat) = match inner[i..].strip_prefix(',') {
        None if i == inner.len() => ("", None),
        None => shape(what, all),
        Some(rest) => {
            let (w, p) = match rest.split_once(',') {
                Some((w, p)) => (w, Some(p)),
                None => (rest, None),
            };
            if !matches!(w, "number" | "date" | "time") {
                shape(what, all);
            }
            (w, p)
        }
    };
    if n >= args.len() as f64 {
        panic!("{what}: {all} has no argument {}", n as i64);
    }
    let x = match (args[n as usize], word) {
        (Arg::Num(x), "") => return shortest(x),
        (Arg::Str(s), "") => return s.to_string(),
        (Arg::Bool(b), "") => return b.to_string(),
        (Arg::Num(x), _) => x,
        _ => panic!("{what}: {all} needs a number"),
    };
    if word == "number" {
        let Some(p) = pat else {
            panic!("{what}: {all} needs a pattern")
        };
        return patterned(what, x, &pattern(what, p), true);
    }
    let default = if word == "date" {
        "MMM d, yyyy"
    } else {
        "h:mm:ss a"
    };
    stamp(what, x, pat.unwrap_or(default))
}

#[track_caller]
fn shape(what: &str, all: &str) -> ! {
    panic!(
        "{what}: {all} is not {{n}}, {{n,number,pattern}}, {{n,date[,pattern]}} or {{n,time[,pattern]}}"
    )
}

/// A non-negative whole number as base-1e9 limbs, least significant first.
struct Big(Vec<u32>);

impl Big {
    const BASE: u64 = 1_000_000_000;

    fn new(mut n: u64) -> Big {
        let mut limbs = Vec::new();
        loop {
            limbs.push((n % Big::BASE) as u32);
            n /= Big::BASE;
            if n == 0 {
                return Big(limbs);
            }
        }
    }

    fn times(&mut self, m: u64) {
        let mut carry = 0;
        for l in &mut self.0 {
            let t = u64::from(*l) * m + carry;
            *l = (t % Big::BASE) as u32;
            carry = t / Big::BASE;
        }
        while carry > 0 {
            self.0.push((carry % Big::BASE) as u32);
            carry /= Big::BASE;
        }
    }

    fn text(&self) -> String {
        let mut limbs = self.0.iter().rev();
        let mut s = limbs.next().map(ToString::to_string).unwrap_or_default();
        for l in limbs {
            s.push_str(&format!("{l:09}"));
        }
        s
    }
}

/// `v` >= 0 and finite, as its exact binary value in decimal: the whole
/// digits and the fraction digits.
fn exact(v: f64) -> (String, String) {
    if v == 0.0 {
        return (String::from("0"), String::new());
    }
    let bits = v.to_bits();
    let biased = ((bits >> 52) & 0x7ff) as i32;
    let mut m = bits & 0xf_ffff_ffff_ffff;
    if biased != 0 {
        m |= 0x10_0000_0000_0000;
    }
    let e = biased.max(1) - 1075;
    let mut big = Big::new(m);
    if e >= 0 {
        let mut k = e;
        while k > 0 {
            big.times(1 << k.min(20));
            k -= 20;
        }
        return (big.text(), String::new());
    }
    let k = (-e) as usize;
    let mut r = k;
    while r > 0 {
        big.times(5u64.pow(r.min(13) as u32));
        r = r.saturating_sub(13);
    }
    let mut s = big.text();
    if s.len() <= k {
        s = "0".repeat(k - s.len() + 1) + &s;
    }
    let (whole, frac) = s.split_at(s.len() - k);
    (whole.to_string(), frac.to_string())
}

/// The decimal digits `d` plus one in the last place.
fn increment(d: &str) -> String {
    let nines = d.bytes().rev().take_while(|&c| c == b'9').count();
    let head = &d[..d.len() - nines];
    let mut out = match head.as_bytes().last() {
        None => String::from("1"),
        Some(&c) => format!("{}{}", &head[..head.len() - 1], char::from(c + 1)),
    };
    out.push_str(&"0".repeat(nines));
    out
}

/// `v` >= 0 to `p` places as (whole, fraction) digits, on `v`'s exact binary
/// value. `even` breaks an exact tie to the even digit, else up.
#[track_caller]
fn digits(what: &str, v: f64, p: usize, even: bool) -> (String, String) {
    if !v.is_finite() {
        panic!("{what}: {v} is too large to format");
    }
    let (whole, frac) = exact(v);
    let mut head = whole;
    if frac.len() >= p {
        head.push_str(&frac[..p]);
    } else {
        head.push_str(&frac);
        head.push_str(&"0".repeat(p - frac.len()));
    }
    let tail = frac.get(p..).unwrap_or("").as_bytes();
    let half = tail.first().map_or(0, |c| c - b'0');
    let more = tail.iter().skip(1).any(|&c| c != b'0');
    let odd = head.as_bytes().last().is_some_and(|c| c & 1 == 1);
    if half > 5 || (half == 5 && (more || !even || odd)) {
        head = increment(&head);
    }
    if head.len() < p + 1 {
        head = "0".repeat(p + 1 - head.len()) + &head;
    }
    let (w, f) = head.split_at(head.len() - p);
    (w.to_string(), f.to_string())
}

/// A parsed [`Fmt::Pattern`].
struct Pattern {
    prefix: String,
    suffix: String,
    percent: bool,
    min_int: usize,
    group: usize,
    min_frac: usize,
    max_frac: usize,
    /// A `.` with no digit after it keeps the point (`"."` gives `1235.`).
    point: bool,
}

/// [`Fmt::Grouped`]'s pattern.
const GROUPED: Pattern = Pattern {
    prefix: String::new(),
    suffix: String::new(),
    percent: false,
    min_int: 1,
    group: 3,
    min_frac: 0,
    max_frac: 10,
    point: false,
};

fn edge(c: u8) -> bool {
    c == b' ' || c == b'%'
}

#[track_caller]
fn pattern(what: &str, p: &str) -> Pattern {
    let b = p.as_bytes();
    let mut i = b.iter().take_while(|&&c| edge(c)).count();
    let prefix = p[..i].to_string();
    let ints_from = i;
    while i < b.len() && matches!(b[i], b'#' | b'0' | b',') {
        i += 1;
    }
    let ints = &b[ints_from..i];
    let (mut min_frac, mut max_frac, mut point) = (0, 0, false);
    if b.get(i) == Some(&b'.') {
        i += 1;
        while i < b.len() && matches!(b[i], b'#' | b'0') {
            min_frac += usize::from(b[i] == b'0');
            max_frac += 1;
            i += 1;
        }
        point = max_frac == 0;
    }
    let from = i;
    while i < b.len() && edge(b[i]) {
        i += 1;
    }
    if i < b.len() {
        panic!("{what}: pattern {p} is not made of # 0 . , % and spaces");
    }
    if max_frac > 20 {
        panic!("{what}: pattern {p} has more than 20 decimals");
    }
    let suffix = p[from..].to_string();
    Pattern {
        percent: prefix.contains('%') || suffix.contains('%'),
        prefix,
        suffix,
        min_int: ints.iter().filter(|&&c| c == b'0').count(),
        group: ints
            .iter()
            .rposition(|&c| c == b',')
            .map_or(0, |k| ints.len() - k - 1),
        min_frac,
        max_frac,
        point,
    }
}

fn non_finite(x: f64) -> String {
    String::from(if x.is_nan() {
        "NaN"
    } else if x < 0.0 {
        "-Infinity"
    } else {
        "Infinity"
    })
}

#[track_caller]
fn patterned(what: &str, x: f64, pat: &Pattern, even: bool) -> String {
    if !x.is_finite() {
        return non_finite(x);
    }
    let v = if pat.percent {
        x.abs() * 100.0
    } else {
        x.abs()
    };
    let (ip, fp) = digits(what, v, pat.max_frac, even);
    let nonzero = ip.bytes().chain(fp.bytes()).any(|c| c != b'0');
    let mut end = fp.len();
    while end > pat.min_frac && fp.as_bytes()[end - 1] == b'0' {
        end -= 1;
    }
    let fp = &fp[..end];
    let lead = ip
        .bytes()
        .take(ip.len() - 1)
        .take_while(|&c| c == b'0')
        .count();
    let mut ip = ip[lead..].to_string();
    if ip.len() < pat.min_int {
        ip = "0".repeat(pat.min_int - ip.len()) + &ip;
    }
    if pat.group > 0 {
        let mut g = String::new();
        for (i, c) in ip.chars().enumerate() {
            if i > 0 && (ip.len() - i) % pat.group == 0 {
                g.push(',');
            }
            g.push(c);
        }
        ip = g;
    }
    let sign = if x < 0.0 && nonzero { "-" } else { "" };
    let frac = if fp.is_empty() {
        String::from(if pat.point { "." } else { "" })
    } else {
        format!(".{fp}")
    };
    format!("{sign}{}{ip}{frac}{}", pat.prefix, pat.suffix)
}

/// The shortest form that reads back, at most 10 decimals (`E` for 1e21 and
/// up).
fn shortest(x: f64) -> String {
    if !x.is_finite() {
        return non_finite(x);
    }
    let v = x.abs();
    if v == 0.0 {
        return String::from("0");
    }
    // `{:e}` is the shortest round trip as `d.ddde<x>`.
    let s = format!("{v:e}");
    let (mant, exp) = s.split_once('e').unwrap_or((&s, "0"));
    let exp: i64 = exp.parse().unwrap_or(0);
    let dot = mant.find('.');
    let mut d: String = mant.chars().filter(|&c| c != '.').collect();
    let mut point = dot.unwrap_or(mant.len()) as i64 + exp;
    let lead = d
        .bytes()
        .take(d.len() - 1)
        .take_while(|&c| c == b'0')
        .count();
    d.drain(..lead);
    point -= lead as i64;
    let end = d.len() - d.bytes().skip(1).rev().take_while(|&c| c == b'0').count();
    d.truncate(end);
    let sign = if x < 0.0 { "-" } else { "" };
    if point > 21 {
        let rest = if d.len() > 1 {
            format!(".{}", &d[1..])
        } else {
            String::new()
        };
        return format!("{sign}{}{rest}E{}", &d[..1], point - 1);
    }
    let n = d.len() as i64;
    let whole = if point > 0 {
        if n >= point {
            d[..point as usize].to_string()
        } else {
            d.clone() + &"0".repeat((point - n) as usize)
        }
    } else {
        String::from("0")
    };
    let frac = if point >= n {
        String::new()
    } else if point > 0 {
        d[point as usize..].to_string()
    } else {
        "0".repeat((-point) as usize) + &d
    };
    if frac.len() <= 10 {
        return if frac.is_empty() {
            format!("{sign}{whole}")
        } else {
            format!("{sign}{whole}.{frac}")
        };
    }
    let (w, f) = digits("text::to_string", v, 10, false);
    let f = f.trim_end_matches('0');
    if f.is_empty() {
        format!("{sign}{w}")
    } else {
        format!("{sign}{w}.{f}")
    }
}

/// [`Fmt::Mintick`]'s digits: the tick's decimals (0.25 gives 2).
#[track_caller]
fn tick_digits(tick: f64) -> usize {
    if !(tick > 0.0 && tick.is_finite()) {
        panic!("text::to_string: mintick {tick} is not a positive number");
    }
    let s = shortest(tick);
    s.find('.').map_or(0, |dot| s.len() - dot - 1)
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const BEFORE: [f64; 12] = [
    0.0, 31.0, 59.0, 90.0, 120.0, 151.0, 181.0, 212.0, 243.0, 273.0, 304.0, 334.0,
];
const LETTERS: &str = "yMdDwHhmsSEa";

/// `ms` (UTC milliseconds) under the date pattern `p`, in UTC.
#[track_caller]
fn stamp(what: &str, ms: f64, p: &str) -> String {
    if !ms.is_finite() {
        panic!("{what}: {ms} is not a time");
    }
    let days = floor(ms / 86_400_000.0);
    let rem = ms - days * 86_400_000.0;
    let z = days + 719_468.0;
    let era = floor(z / 146_097.0);
    let doe = z - era * 146_097.0;
    let yoe =
        floor((doe - floor(doe / 1460.0) + floor(doe / 36524.0) - floor(doe / 146_096.0)) / 365.0);
    let doy = doe - (365.0 * yoe + floor(yoe / 4.0) - floor(yoe / 100.0));
    let mp = floor((5.0 * doy + 2.0) / 153.0);
    let d = doy - floor((153.0 * mp + 2.0) / 5.0) + 1.0;
    let m = if mp < 10.0 { mp + 3.0 } else { mp - 9.0 };
    let y = yoe + era * 400.0 + if m <= 2.0 { 1.0 } else { 0.0 };
    let leap = y % 4.0 == 0.0 && (y % 100.0 != 0.0 || y % 400.0 == 0.0);
    let yday = BEFORE[m as usize - 1] + d + if m > 2.0 && leap { 1.0 } else { 0.0 };
    let dow = ((days + 4.0) % 7.0 + 7.0) % 7.0;
    let week = if yday + 6.0 - dow > if leap { 366.0 } else { 365.0 } {
        1.0
    } else {
        floor((yday - 1.0 + ((dow - yday + 1.0) % 7.0 + 7.0) % 7.0) / 7.0) + 1.0
    };
    let hour = floor(rem / 3_600_000.0);
    let c: Vec<char> = p.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch == '\'' && c.get(i + 1) == Some(&'\'') {
            out.push('\'');
            i += 2;
        } else if ch == '\'' {
            i += 1;
            loop {
                let Some(&q) = c.get(i) else {
                    panic!("{what}: pattern {p} has an unclosed quote")
                };
                if q != '\'' {
                    out.push(q);
                } else if c.get(i + 1) == Some(&'\'') {
                    out.push('\'');
                    i += 1;
                } else {
                    break;
                }
                i += 1;
            }
            i += 1;
        } else if ch.is_ascii_alphabetic() {
            let n = c[i..].iter().take_while(|&&x| x == ch).count();
            let bad = match ch {
                'E' => !(3..=4).contains(&n),
                'a' => n != 1,
                'M' => n > 4,
                'y' => !(2..=4).contains(&n),
                'S' => n != 3,
                'D' => n > 3,
                _ => !LETTERS.contains(ch) || n > 2,
            };
            if bad {
                panic!(
                    "{what}: pattern {p} has {}, outside yyyy yyy yy MMMM MMM MM M dd d D EEEE EEE w HH H hh h mm m ss s SSS a",
                    ch.to_string().repeat(n)
                );
            }
            match ch {
                'E' => {
                    let day = DAYS[dow as usize];
                    out.push_str(if n == 3 { &day[..3] } else { day });
                }
                'a' => out.push_str(if hour < 12.0 { "AM" } else { "PM" }),
                'M' if n >= 3 => {
                    let name = MONTHS[m as usize - 1];
                    out.push_str(if n == 3 { &name[..3] } else { name });
                }
                _ => {
                    let f = match ch {
                        'y' if n == 2 => y % 100.0,
                        'y' => y,
                        'M' => m,
                        'd' => d,
                        'D' => yday,
                        'w' => week,
                        'H' => hour,
                        'h' if hour % 12.0 == 0.0 => 12.0,
                        'h' => hour % 12.0,
                        'm' => floor(rem / 60_000.0) % 60.0,
                        's' => floor(rem / 1000.0) % 60.0,
                        _ => rem % 1000.0,
                    };
                    let v = (f as i64).to_string();
                    out.push_str(&"0".repeat(n.saturating_sub(v.len())));
                    out.push_str(&v);
                }
            }
            i += n;
        } else {
            out.push(ch);
            i += 1;
        }
    }
    out
}

// JSON text for the host: the manifest, drawings, logs and a panic.

/// Writes `s` as JSON string content.
pub(crate) struct Escaped<'a, W: Write> {
    out: &'a mut W,
    /// Bytes left; a char whose escape does not fit stops the writing with an error.
    left: usize,
}

impl<'a, W: Write> Escaped<'a, W> {
    pub(crate) fn new(out: &'a mut W, cap: usize) -> Self {
        Escaped { out, left: cap }
    }
}

impl<W: Write> Write for Escaped<'_, W> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for c in s.chars() {
            let mut buf = [0u8; 6];
            let e: &str = match c {
                '"' => "\\\"",
                '\\' => "\\\\",
                '\n' => "\\n",
                '\r' => "\\r",
                '\t' => "\\t",
                c if (c as u32) < 0x20 => {
                    let hex = b"0123456789abcdef";
                    buf = [
                        b'\\',
                        b'u',
                        b'0',
                        b'0',
                        hex[c as usize >> 4],
                        hex[c as usize & 15],
                    ];
                    core::str::from_utf8(&buf).map_err(|_| fmt::Error)?
                }
                c => c.encode_utf8(&mut buf),
            };
            if e.len() > self.left {
                self.left = 0;
                return Err(fmt::Error);
            }
            self.left -= e.len();
            self.out.write_str(e)?;
        }
        Ok(())
    }
}

/// `"s"` onto `out`.
pub(crate) fn quote(out: &mut String, s: &str) {
    out.push('"');
    // A String takes every write.
    let _ = Escaped::new(out, usize::MAX).write_str(s);
    out.push('"');
}

/// `["a","b"]` onto `out`.
pub(crate) fn strings<'a>(out: &mut String, items: impl IntoIterator<Item = &'a str>) {
    out.push('[');
    for (i, s) in items.into_iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        quote(out, s);
    }
    out.push(']');
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::math::round_to;
    use crate::rt::tests::{caught, line_of};
    use alloc::string::ToString;

    // `(x, format, want)`, `None` the default format.
    #[test]
    fn to_string_reads_the_literal_table() {
        let p = |s| Some(Fmt::Pattern(s));
        let cases: &[(f64, Option<Fmt<'_>>, &str)] = &[
            (0.125, p("#.##"), "0.13"),
            (0.125, p("#"), "0"),
            (0.125, None, "0.125"),
            (0.125, Some(Fmt::Percent), "0.13%"),
            (0.125, Some(Fmt::Volume), "0"),
            (0.135, p("#.##"), "0.14"),
            (0.135, p("#"), "0"),
            (0.135, None, "0.135"),
            (0.135, Some(Fmt::Percent), "0.14%"),
            (0.135, Some(Fmt::Volume), "0"),
            (-0.125, p("#.##"), "-0.13"),
            (-0.125, p("#"), "0"),
            (-0.125, None, "-0.125"),
            (-0.125, Some(Fmt::Percent), "-0.13%"),
            (-0.125, Some(Fmt::Volume), "0"),
            (2.5, p("#.##"), "2.5"),
            (2.5, p("#"), "3"),
            (2.5, None, "2.5"),
            (2.5, Some(Fmt::Percent), "2.50%"),
            (2.5, Some(Fmt::Volume), "3"),
            (1_234_567.891, p("#.##"), "1234567.89"),
            (1_234_567.891, p("#"), "1234568"),
            (1_234_567.891, None, "1234567.891"),
            (1_234_567.891, Some(Fmt::Percent), "1234567.89%"),
            (1_234_567.891, Some(Fmt::Volume), "1.235M"),
            (1.0 / 3.0, None, "0.3333333333"),
            (1.0 / 3.0, p("#.##"), "0.33"),
            (1.0 / 3.0, p("#"), "0"),
            (1.0 / 3.0, p("0.0"), "0.3"),
            (1.0 / 3.0, p("#,###.#"), "0.3"),
            (1.0 / 3.0, Some(Fmt::Volume), "0"),
            (2.0 / 3.0, None, "0.6666666667"),
            (2.0 / 3.0, p("#.##"), "0.67"),
            (2.0 / 3.0, p("#"), "1"),
            (2.0 / 3.0, p("0.0"), "0.7"),
            (2.0 / 3.0, p("#,###.#"), "0.7"),
            (2.0 / 3.0, Some(Fmt::Volume), "1"),
            (5e-9, None, "0.000000005"),
            (5e-9, p("#.##"), "0"),
            (5e-9, p("#"), "0"),
            (5e-9, p("0.0"), "0.0"),
            (5e-9, p("#,###.#"), "0"),
            (5e-9, Some(Fmt::Volume), "0"),
            (987_654_321.246_813_5, None, "987654321.2468135"),
            (987_654_321.246_813_5, p("#.##"), "987654321.25"),
            (987_654_321.246_813_5, p("#"), "987654321"),
            (987_654_321.246_813_5, p("0.0"), "987654321.2"),
            (987_654_321.246_813_5, p("#,###.#"), "987,654,321.2"),
            (987_654_321.246_813_5, Some(Fmt::Volume), "987.654M"),
            (-2.5, None, "-2.5"),
            (-2.5, p("#.##"), "-2.5"),
            (-2.5, p("#"), "-3"),
            (-2.5, p("0.0"), "-2.5"),
            (-2.5, p("#,###.#"), "-2.5"),
            (-2.5, Some(Fmt::Volume), "-3"),
            (1e21, None, "1E21"),
            (1e21, p("#.##"), "1000000000000000000000"),
            (1e21, p("#"), "1000000000000000000000"),
            (1e21, p("0.0"), "1000000000000000000000.0"),
            (1e21, p("#,###.#"), "1,000,000,000,000,000,000,000"),
            (1e21, Some(Fmt::Volume), "1000000000T"),
            (0.5, p("#"), "1"),
            (0.5, Some(Fmt::Volume), "1"),
            (1.5, p("#"), "2"),
            (1.5, Some(Fmt::Volume), "2"),
            (3.5, p("#"), "4"),
            (3.5, Some(Fmt::Volume), "4"),
            (2_345_678.912, p("#.##%"), "234567891.2%"),
            (1_234_567.891, p("0.000"), "1234567.891"),
            (1_234_567.891, Some(Fmt::Mintick), "1234567.89"),
            (round_to(1_234_567.891, 2), None, "1234567.89"),
            (0.12345, p("#.##"), "0.12"),
            (0.12345, p("#.##%"), "12.35%"),
            (0.12345, p("0.000"), "0.123"),
            (0.12345, Some(Fmt::Mintick), "0.12"),
            (0.12345, Some(Fmt::Percent), "0.12%"),
            (0.12345, Some(Fmt::Volume), "0"),
            (round_to(0.12345, 2), None, "0.12"),
            (0.12345, None, "0.12345"),
            (-0.5, p("#.##"), "-0.5"),
            (-0.5, p("#.##%"), "-50%"),
            (-0.5, p("0.000"), "-0.500"),
            (-0.5, Some(Fmt::Mintick), "-0.50"),
            (-0.5, Some(Fmt::Percent), "-0.50%"),
            (-0.5, Some(Fmt::Volume), "-1"),
            (round_to(-0.5, 2), None, "-0.5"),
            (f64::NAN, None, "NaN"),
            (1_792_799_700_000.0, None, "1792799700000"),
            (1234.5, Some(Fmt::Grouped), "1,234.5"),
            (1234.5, p("."), "1235."),
            // EDGES' patterns, non-finite, volume and mintick.
            (5.0, p("0.00"), "5.00"),
            (0.5, p("#.00"), "0.50"),
            (0.5, p("0.##"), "0.5"),
            (1_234_567.891, p("#,###.#"), "1,234,567.9"),
            (1234.0, p("#,##0"), "1,234"),
            (12.0, p("000"), "012"),
            (-1234.5, p("#,###.##"), "-1,234.5"),
            (0.0001, p("#.##"), "0"),
            (-0.0001, p("#.##"), "0"),
            (0.256, p("0.0%"), "25.6%"),
            (0.256, p("#.# %"), "25.6 %"),
            (1e22, p("#"), "10000000000000000000000"),
            (0.125, p("0.00"), "0.13"),
            (-0.125, p("0.00"), "-0.13"),
            (0.285, p("0.00"), "0.28"),
            (0.375, p("0.00"), "0.38"),
            (0.250_000_000_1, p("0.0"), "0.3"),
            (f64::INFINITY, None, "Infinity"),
            (f64::NEG_INFINITY, p("#"), "-Infinity"),
            (999.0, None, "999"),
            (12345.0, Some(Fmt::Volume), "12.345K"),
            (-2.5e9, Some(Fmt::Volume), "-2.5B"),
            (f64::NAN, Some(Fmt::Percent), "NaN"),
            // OPERATORS: `%` and `/` on f64.
            (-7.0 % 3.0, None, "-1"),
            (7.0 % -3.0, None, "1"),
            (7.5 % 2.0, None, "1.5"),
            (7.0 % 0.0, None, "NaN"),
            (0.0 % 3.0, None, "0"),
            (7.0 / 2.0, None, "3.5"),
        ];
        for (x, f, want) in cases {
            let got = to_string(*x, f.unwrap_or(Fmt::Shortest), f64::NAN);
            assert_eq!(got, *want, "{x} {f:?}");
        }
        for (x, tick, f, want) in [
            (1.5, 0.25, Fmt::Mintick, "1.50"),
            (1.5, 1.0, Fmt::Mintick, "2"),
            (1.5, 0.00001, Fmt::Percent, "1.50000%"),
        ] {
            assert_eq!(to_string(x, f, tick), want, "{x} {tick}");
        }
        assert_eq!(to_string(1234.5, Fmt::Grouped, f64::NAN).len(), 7);
        assert_eq!(to_string(1234.5, Fmt::Pattern("."), f64::NAN).len(), 5);
    }

    // The shortest and closest digits, where a Grisu2 `toString` gives
    // 3111508.0909283857, 60496564131597907, 20796181086732.759 and
    // 3.8829499302840466E21 for these.
    #[test]
    fn shortest_is_the_shortest_closest_round_trip() {
        for (bits, want) in [
            (4_703_936_324_093_315_733_u64, "3111508.0909283855"),
            (4_857_938_869_194_473_930, "60496564131597900"),
            (4_806_161_025_135_152_322, "20796181086732.758"),
            (4_929_840_531_956_758_796, "3.8829499302840464E21"),
        ] {
            let x = f64::from_bits(bits);
            assert_eq!(to_string(x, Fmt::Shortest, f64::NAN), want, "{bits}");
            assert_eq!(format("{0}", &[Arg::from(x)]), want, "{bits}");
        }
    }

    #[test]
    fn format_reads_the_literal_table() {
        let n = Arg::from;
        let cases: &[(&str, &[Arg<'_>], &str)] = &[
            ("{0,number,#.0}", &[n(2.25)], "2.2"),
            ("{0,number,#.0}", &[n(2.35)], "2.4"),
            ("{0,number,#.0}", &[n(2.45)], "2.5"),
            ("{0,number,#.0}", &[n(-2.25)], "-2.2"),
            ("{0,number,#}", &[n(2.5)], "2"),
            ("{0,number,#}", &[n(3.5)], "4"),
            ("{0}", &[n(2.5)], "2.5"),
            ("{0,number,#.#}", &[n(1_234_567.891)], "1234567.9"),
            ("{0,number,#.#}", &[n(0.12345)], "0.1"),
            ("{0,number,#.#}", &[n(-0.5)], "-0.5"),
            (
                "{0,date,yyyy-MM-dd}",
                &[n(1_792_799_700_000.0)],
                "2026-10-23",
            ),
            ("{0,time,HH:mm}", &[n(1_792_799_700_000.0)], "23:55"),
            ("{0,date,MMM}", &[n(1_792_799_700_000.0)], "Oct"),
            ("{0,date,MMM}", &[n(1_772_892_309_000.0)], "Mar"),
            ("{0,date,MMMM}", &[n(1_792_799_700_000.0)], "October"),
            ("{0,date,MMMM}", &[n(1_772_892_309_000.0)], "March"),
            ("{0,date,EEE}", &[n(1_792_799_700_000.0)], "Fri"),
            ("{0,date,EEE}", &[n(1_772_892_309_000.0)], "Sat"),
            ("{0,date,EEEE}", &[n(1_792_799_700_000.0)], "Friday"),
            ("{0,date,EEEE}", &[n(1_772_892_309_000.0)], "Saturday"),
            ("{0,date,hh:mm a}", &[n(1_792_799_700_000.0)], "11:55 PM"),
            ("{0,date,hh:mm a}", &[n(1_772_892_309_000.0)], "02:05 PM"),
            ("{0,date,h a}", &[n(1_792_799_700_000.0)], "11 PM"),
            ("{0,date,h a}", &[n(1_772_892_309_000.0)], "2 PM"),
            ("{0,date,yyy}", &[n(1_792_799_700_000.0)], "2026"),
            ("{0,date,yyy}", &[n(1_772_892_309_000.0)], "2026"),
            ("{0,date,D}", &[n(1_792_799_700_000.0)], "296"),
            ("{0,date,D}", &[n(1_772_892_309_000.0)], "66"),
            ("{0,date,w}", &[n(1_792_799_700_000.0)], "43"),
            ("{0,date,w}", &[n(1_772_892_309_000.0)], "10"),
            ("{0,time}", &[n(1_792_799_700_000.0)], "11:55:00 PM"),
            ("{0,time}", &[n(1_772_892_309_000.0)], "2:05:09 PM"),
            ("{0,date}", &[n(1_792_799_700_000.0)], "Oct 23, 2026"),
            ("{0,date}", &[n(1_772_892_309_000.0)], "Mar 7, 2026"),
            (
                "{0,date,yyyy-MM-dd HH:mm:ss}",
                &[n(1_792_799_700_000.0)],
                "2026-10-23 23:55:00",
            ),
            (
                "{0,date,yyyy-MM-dd HH:mm:ss}",
                &[n(1_772_892_309_000.0)],
                "2026-03-07 14:05:09",
            ),
            ("{0,date,w}", &[n(1_798_675_200_000.0)], "1"),
            ("{0,date,w}", &[n(1_767_225_600_000.0)], "1"),
            ("{0,date,w}", &[n(1_767_484_800_000.0)], "2"),
            (
                "{0,number,#.0}|{1,number,#.0}|{2,number,#.0}|{3,number,#}|{4,number,#}|{5}",
                &[n(2.35), n(2.45), n(-2.25), n(2.5), n(3.5), n(2.5)],
                "2.4|2.5|-2.2|2|4|2.5",
            ),
            ("{0} of {1}", &[n(1.5), Arg::from("x")], "1.5 of x"),
            ("{1}{0}", &[Arg::from(true), n(2.0)], "2true"),
            ("a {0,number,#.##}% b", &[n(3.14359)], "a 3.14% b"),
            ("{ {0} }{", &[n(1.0)], "{ 1 }{"),
            (
                "{0,date,yyyy-MM-dd HH:mm:ss.SSS}",
                &[n(1_792_799_700_123.0)],
                "2026-10-23 23:55:00.123",
            ),
            ("{0,date,d/M/yy}", &[n(0.0)], "1/1/70"),
            ("{0,date,yyyy-MM-dd}", &[n(-1.0)], "1969-12-31"),
            (
                "{0,date,yyyy-MM-dd HH:mm}",
                &[n(951_782_400_000.0)],
                "2000-02-29 00:00",
            ),
            ("{0,date,yyyy'T'HH}", &[n(0.0)], "1970T00"),
            ("{0,date,'it''s' ''}", &[n(0.0)], "it's '"),
        ];
        for (template, args, want) in cases {
            assert_eq!(format(template, args), *want, "{template}");
        }
    }

    // Each refused call, at the caller's line.
    #[test]
    fn a_refused_call_panics_naming_itself_at_the_callers_line() {
        let to = |f: Fmt<'static>, tick: f64| move || _ = to_string(1.0, f, tick); // to_string
        let fm = |t: &'static str, a: Arg<'static>| move || _ = format(t, &[a]); // format
        let src = include_str!("text.rs");
        for (f, message) in [
            (
                to(Fmt::Pattern("#.##x"), f64::NAN),
                "text::to_string: pattern #.##x is not made of # 0 . , % and spaces",
            ),
            (
                to(Fmt::Pattern("#.#####################"), f64::NAN),
                "text::to_string: pattern #.##################### has more than 20 decimals",
            ),
            (
                to(Fmt::Mintick, 0.0),
                "text::to_string: mintick 0 is not a positive number",
            ),
        ] {
            assert_eq!(
                caught(f),
                (message.to_string(), line_of(src, "// to_string"))
            );
        }
        for (t, a, message) in [
            (
                "{0,number}",
                Arg::from(1.0),
                "text::format: {0,number} needs a pattern",
            ),
            ("{1}", Arg::from(1.0), "text::format: {1} has no argument 1"),
            (
                "{0,number,#}",
                Arg::from("x"),
                "text::format: {0,number,#} needs a number",
            ),
            (
                "{x}",
                Arg::from(1.0),
                "text::format: {x} is not {n}, {n,number,pattern}, {n,date[,pattern]} or {n,time[,pattern]}",
            ),
            (
                "{0,}",
                Arg::from(1.5),
                "text::format: {0,} is not {n}, {n,number,pattern}, {n,date[,pattern]} or {n,time[,pattern]}",
            ),
            (
                "{0,,x}",
                Arg::from(1.5),
                "text::format: {0,,x} is not {n}, {n,number,pattern}, {n,date[,pattern]} or {n,time[,pattern]}",
            ),
            (
                "{0,date,Z}",
                Arg::from(0.0),
                "text::format: pattern Z has Z, outside yyyy yyy yy MMMM MMM MM M dd d D EEEE EEE w HH H hh h mm m ss s SSS a",
            ),
            (
                "{0,date,MMMMM}",
                Arg::from(0.0),
                "text::format: pattern MMMMM has MMMMM, outside yyyy yyy yy MMMM MMM MM M dd d D EEEE EEE w HH H hh h mm m ss s SSS a",
            ),
            (
                "{0,date,aa}",
                Arg::from(0.0),
                "text::format: pattern aa has aa, outside yyyy yyy yy MMMM MMM MM M dd d D EEEE EEE w HH H hh h mm m ss s SSS a",
            ),
            (
                "{0,date,E}",
                Arg::from(0.0),
                "text::format: pattern E has E, outside yyyy yyy yy MMMM MMM MM M dd d D EEEE EEE w HH H hh h mm m ss s SSS a",
            ),
            (
                "{0,date,'x}",
                Arg::from(0.0),
                "text::format: pattern 'x has an unclosed quote",
            ),
            (
                "{0,date,yyyy}",
                Arg::from(f64::NAN),
                "text::format: NaN is not a time",
            ),
        ] {
            assert_eq!(
                caught(fm(t, a)),
                (message.to_string(), line_of(src, "// format"))
            );
        }
    }

    #[test]
    fn quotes_json_and_stops_at_its_cap() {
        let mut s = String::new();
        quote(&mut s, "a\"b\\c\nd\re\tf\u{1}g▲");
        assert_eq!(s, "\"a\\\"b\\\\c\\nd\\re\\tf\\u0001g▲\"");
        let mut t = String::new();
        assert!(Escaped::new(&mut t, 3).write_str("ab\"").is_err());
        assert_eq!(t, "ab");
    }
}
