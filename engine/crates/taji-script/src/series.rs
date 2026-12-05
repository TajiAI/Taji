//! `series.*`, the SDK's number helpers, through a script's own `test` export.

use crate::{Lane, Report};
use serde_json::Value;

const RSI: &str = include_str!("../examples/rsi.ts");

fn tested(tests: &str) -> Report {
    let lane = Lane::shared();
    let def = lane.compile("c.ts", RSI).unwrap().def;
    lane.check(def, &Value::Null, &Value::Null, Some(tests))
}

fn all_pass(r: &Report) {
    let failed: Vec<_> = r.tests.iter().filter(|t| !t.ok).collect();
    assert!(!r.tests.is_empty() && failed.is_empty(), "{failed:?}");
}

/// (input, format, expected) for `series.tostring`. `None` is no format. A pattern rounds half up on the magnitude; the default is the shortest form with at most 10
/// decimals; `percent` pads to mintick's decimals (default two) and appends `%`, never multiplied; `mintick` pads without the `%`; `volume` is an integer under 1000, else K/M/B/T with up to 3.
const TOSTRING: &[(&str, Option<&str>, &str)] = &[
    ("0.125", Some("#.##"), "0.13"),
    ("0.125", Some("#"), "0"),
    ("0.125", None, "0.125"),
    ("0.125", Some("percent"), "0.13%"),
    ("0.125", Some("volume"), "0"),
    ("0.135", Some("#.##"), "0.14"),
    ("0.135", Some("#"), "0"),
    ("0.135", None, "0.135"),
    ("0.135", Some("percent"), "0.14%"),
    ("0.135", Some("volume"), "0"),
    ("-0.125", Some("#.##"), "-0.13"),
    ("-0.125", Some("#"), "0"),
    ("-0.125", None, "-0.125"),
    ("-0.125", Some("percent"), "-0.13%"),
    ("-0.125", Some("volume"), "0"),
    ("2.5", Some("#.##"), "2.5"),
    ("2.5", Some("#"), "3"),
    ("2.5", None, "2.5"),
    ("2.5", Some("percent"), "2.50%"),
    ("2.5", Some("volume"), "3"),
    ("1234567.891", Some("#.##"), "1234567.89"),
    ("1234567.891", Some("#"), "1234568"),
    ("1234567.891", None, "1234567.891"),
    ("1234567.891", Some("percent"), "1234567.89%"),
    ("1234567.891", Some("volume"), "1.235M"),
    ("(1/3)", None, "0.3333333333"),
    ("(1/3)", Some("#.##"), "0.33"),
    ("(1/3)", Some("#"), "0"),
    ("(1/3)", Some("0.0"), "0.3"),
    ("(1/3)", Some("#,###.#"), "0.3"),
    ("(1/3)", Some("volume"), "0"),
    ("(2/3)", None, "0.6666666667"),
    ("(2/3)", Some("#.##"), "0.67"),
    ("(2/3)", Some("#"), "1"),
    ("(2/3)", Some("0.0"), "0.7"),
    ("(2/3)", Some("#,###.#"), "0.7"),
    ("(2/3)", Some("volume"), "1"),
    ("5e-9", None, "0.000000005"),
    ("5e-9", Some("#.##"), "0"),
    ("5e-9", Some("#"), "0"),
    ("5e-9", Some("0.0"), "0.0"),
    ("5e-9", Some("#,###.#"), "0"),
    ("5e-9", Some("volume"), "0"),
    ("987654321.246813579", None, "987654321.2468135"),
    ("987654321.246813579", Some("#.##"), "987654321.25"),
    ("987654321.246813579", Some("#"), "987654321"),
    ("987654321.246813579", Some("0.0"), "987654321.2"),
    ("987654321.246813579", Some("#,###.#"), "987,654,321.2"),
    ("987654321.246813579", Some("volume"), "987.654M"),
    ("-2.5", None, "-2.5"),
    ("-2.5", Some("#.##"), "-2.5"),
    ("-2.5", Some("#"), "-3"),
    ("-2.5", Some("0.0"), "-2.5"),
    ("-2.5", Some("#,###.#"), "-2.5"),
    ("-2.5", Some("volume"), "-3"),
    ("1e21", None, "1E21"),
    ("1e21", Some("#.##"), "1000000000000000000000"),
    ("1e21", Some("#"), "1000000000000000000000"),
    ("1e21", Some("0.0"), "1000000000000000000000.0"),
    ("1e21", Some("#,###.#"), "1,000,000,000,000,000,000,000"),
    ("1e21", Some("volume"), "1000000000T"),
    ("0.5", Some("#"), "1"),
    ("0.5", Some("volume"), "1"),
    ("1.5", Some("#"), "2"),
    ("1.5", Some("volume"), "2"),
    ("3.5", Some("#"), "4"),
    ("3.5", Some("volume"), "4"),
    // SPY 5m, mintick 0.01
    // x = 1234567.891
    ("1234567.891", Some("#.##"), "1234567.89"),
    ("2345678.912", Some("#.##%"), "234567891.2%"),
    ("1234567.891", Some("0.000"), "1234567.891"),
    ("1234567.891", Some("mintick"), "1234567.89"),
    ("1234567.891", Some("percent"), "1234567.89%"),
    ("1234567.891", Some("volume"), "1.235M"),
    ("series.round(1234567.891, 2)", None, "1234567.89"),
    ("1234567.891", None, "1234567.891"),
    // x = 0.12345
    ("0.12345", Some("#.##"), "0.12"),
    ("0.12345", Some("#.##%"), "12.35%"),
    ("0.12345", Some("0.000"), "0.123"),
    ("0.12345", Some("mintick"), "0.12"),
    ("0.12345", Some("percent"), "0.12%"),
    ("0.12345", Some("volume"), "0"),
    ("series.round(0.12345, 2)", None, "0.12"),
    ("0.12345", None, "0.12345"),
    // x = -0.5
    ("-0.5", Some("#.##"), "-0.5"),
    ("-0.5", Some("#.##%"), "-50%"),
    ("-0.5", Some("0.000"), "-0.500"),
    ("-0.5", Some("mintick"), "-0.50"),
    ("-0.5", Some("percent"), "-0.50%"),
    ("-0.5", Some("volume"), "-1"),
    ("series.round(-0.5, 2)", None, "-0.5"),
    ("-0.5", None, "-0.5"),
    ("NaN", None, "NaN"),
    ("series.na(750.6422)", None, "false"),
    ("1792799700000", None, "1792799700000"),
    // Pattern formatting of grouped and trailing-dot forms
    ("1234.5", Some(""), "1,234.5"),
    ("1234.5", Some("."), "1235."),
];

/// (template, argument, expected): `str.format` rounds half even on the binary value.
const FORMAT: &[(&str, &str, &str)] = &[
    ("{0,number,#.0}", "2.25", "2.2"),
    ("{0,number,#.0}", "2.35", "2.4"),
    ("{0,number,#.0}", "2.45", "2.5"),
    ("{0,number,#.0}", "-2.25", "-2.2"),
    ("{0,number,#}", "2.5", "2"),
    ("{0,number,#}", "3.5", "4"),
    ("{0}", "2.5", "2.5"),
    // Number patterns
    ("{0,number,#.#}", "1234567.891", "1234567.9"),
    ("{0,number,#.#}", "0.12345", "0.1"),
    ("{0,number,#.#}", "-0.5", "-0.5"),
    // UTC, whatever the exchange zone; the bar opened 19:55 ET
    ("{0,date,yyyy-MM-dd}", "1792799700000", "2026-10-23"),
    ("{0,time,HH:mm}", "1792799700000", "23:55"),
    // The last bar `time`, then `timestamp("UTC", 2026, 3, 7, 14, 5, 9)`
    ("{0,date,MMM}", "1792799700000", "Oct"),
    ("{0,date,MMM}", "1772892309000", "Mar"),
    ("{0,date,MMMM}", "1792799700000", "October"),
    ("{0,date,MMMM}", "1772892309000", "March"),
    ("{0,date,EEE}", "1792799700000", "Fri"),
    ("{0,date,EEE}", "1772892309000", "Sat"),
    ("{0,date,EEEE}", "1792799700000", "Friday"),
    ("{0,date,EEEE}", "1772892309000", "Saturday"),
    ("{0,date,hh:mm a}", "1792799700000", "11:55 PM"),
    ("{0,date,hh:mm a}", "1772892309000", "02:05 PM"),
    ("{0,date,h a}", "1792799700000", "11 PM"),
    ("{0,date,h a}", "1772892309000", "2 PM"),
    ("{0,date,yyy}", "1792799700000", "2026"),
    ("{0,date,yyy}", "1772892309000", "2026"),
    ("{0,date,D}", "1792799700000", "296"),
    ("{0,date,D}", "1772892309000", "66"),
    ("{0,date,w}", "1792799700000", "43"),
    ("{0,date,w}", "1772892309000", "10"),
    ("{0,time}", "1792799700000", "11:55:00 PM"),
    ("{0,time}", "1772892309000", "2:05:09 PM"),
    ("{0,date}", "1792799700000", "Oct 23, 2026"),
    ("{0,date}", "1772892309000", "Mar 7, 2026"),
    (
        "{0,date,yyyy-MM-dd HH:mm:ss}",
        "1792799700000",
        "2026-10-23 23:55:00",
    ),
    // the last digit was hidden under the price-scale badge: 14:05:0? read, 09 from the timestamp call
    (
        "{0,date,yyyy-MM-dd HH:mm:ss}",
        "1772892309000",
        "2026-03-07 14:05:09",
    ),
    // Java's US week rule: the week holding January 1 is week 1
    ("{0,date,w}", "1798675200000", "1"),
    ("{0,date,w}", "1767225600000", "1"),
    ("{0,date,w}", "1767484800000", "2"),
    (
        "{0,number,#.0}|{1,number,#.0}|{2,number,#.0}|{3,number,#}|{4,number,#}|{5}",
        "2.35, 2.45, -2.25, 2.5, 3.5, 2.5",
        "2.4|2.5|-2.2|2|4|2.5",
    ),
];

/// (expression, cell): `%` and `/`, each cell the `series.tostring` of the expression.
/// The sign follows the dividend and a zero divisor is na, which is JS's `%`; an int over an int is fractional.
const OPERATORS: &[(&str, &str)] = &[
    ("-7 % 3", "-1"),
    ("7 % -3", "1"),
    ("-7 % -3", "-1"),
    ("7.5 % 2", "1.5"),
    ("-7.5 % 2", "-1.5"),
    ("7.5 % -2", "1.5"),
    ("7 % 0", "NaN"),
    ("0 % 3", "0"),
    ("-7.0 % 3", "-1"),
    ("-7 % 3.0", "-1"),
    ("7.0 % 0", "NaN"),
    ("7 % (2 * 0)", "NaN"),
    ("7 / 2", "3.5"),
    ("series.tostring(1234.5, '').length", "7"),
    ("series.tostring(1234.5, '.').length", "5"),
];

/// (x, precision, expected): `math.round`, half away from zero.
const ROUND: &[(&str, Option<&str>, &str)] = &[
    ("2.5", None, "3"),
    ("-2.5", None, "-3"),
    ("0.125", Some("2"), "0.13"),
    ("0.5", None, "1"),
    ("1.5", None, "2"),
    ("3.5", None, "4"),
    ("(1/3)", None, "0"),
    ("(2/3)", None, "1"),
    ("5e-9", None, "0"),
    ("987654321.246813579", None, "987654321"),
    ("1e21", None, "1e21"),
    ("1e300", Some("20"), "1e300"),
];

fn rows(table: &[(String, String)]) -> String {
    let mut js = String::from("import { series } from \"@taji/indicators\";\nexport default {\n");
    for (i, (call, want)) in table.iter().enumerate() {
        js += &format!(
            "  \"{i} {}\"(t) {{ const got = {call}; t.assert(got === {want}, `got ${{JSON.stringify(got)}}`); }},\n",
            call.replace('"', "'")
        );
    }
    js + "};\n"
}

/// The literal tables: `tostring`, `format`, `round` and the operators' cells.
#[test]
fn tostring_format_and_round_read_the_literal_table() {
    let mut table = Vec::new();
    for (x, format, want) in TOSTRING {
        let arg = format.map(|f| format!(", \"{f}\"")).unwrap_or_default();
        table.push((format!("series.tostring({x}{arg})"), format!("{want:?}")));
    }
    for (template, arg, want) in FORMAT {
        table.push((
            format!("series.format(\"{template}\", {arg})"),
            format!("{want:?}"),
        ));
    }
    for (x, precision, want) in ROUND {
        let arg = precision.map(|p| format!(", {p}")).unwrap_or_default();
        table.push((format!("series.round({x}{arg})"), (*want).into()));
    }
    for (expr, want) in OPERATORS {
        table.push((format!("series.tostring({expr})"), format!("{want:?}")));
    }
    all_pass(&tested(&rows(&table)));
}

#[test]
fn comparisons_equal_within_1e_10_and_na_is_false() {
    all_pass(&tested(
        "import { series } from \"@taji/indicators\";\n\
export default {\n\
  eq(t) { t.assert(series.eq(1, 1 + 5e-11) && !series.eq(1, 1 + 2e-10) && series.eq(Infinity, Infinity), \"eq\"); },\n\
  ne(t) { t.assert(!series.ne(1, 1 + 5e-11) && series.ne(1, 1 + 2e-10) && series.ne(NaN, NaN), \"ne\"); },\n\
  gt(t) { t.assert(series.gt(1 + 2e-10, 1) && !series.gt(1 + 5e-11, 1) && !series.gt(1, 2), \"gt\"); },\n\
  ge(t) { t.assert(series.ge(1 + 5e-11, 1) && series.ge(1, 1 + 5e-11) && !series.ge(1, 1 + 2e-10), \"ge\"); },\n\
  lt(t) { t.assert(series.lt(1, 1 + 2e-10) && !series.lt(1, 1 + 5e-11) && !series.lt(2, 1), \"lt\"); },\n\
  le(t) { t.assert(series.le(1, 1 + 5e-11) && series.le(1 + 5e-11, 1) && !series.le(1 + 2e-10, 1), \"le\"); },\n\
  na(t) { t.assert(![series.eq, series.gt, series.ge, series.lt, series.le].some((f) => f(NaN, 1) || f(1, NaN)), \"na\"); },\n\
};\n",
    ));
}

#[test]
fn nz_and_na_read_nan() {
    all_pass(&tested(
        "import { series } from \"@taji/indicators\";\n\
export default {\n\
  nz(t) { t.assert(series.nz(NaN) === 0 && series.nz(NaN, 7) === 7 && series.nz(3, 7) === 3 && series.nz(0, 7) === 0, \"nz\"); },\n\
  na(t) { t.assert(series.na(NaN) && !series.na(0) && !series.na(Infinity), \"na\"); },\n\
};\n",
    ));
}

#[test]
fn round_tostring_and_format_edges() {
    all_pass(&tested(
        "import { series } from \"@taji/indicators\";\n\
const throws = (f: () => unknown) => { try { f(); } catch { return true; } return false; };\n\
export default {\n\
  round(t) {\n\
    t.assert(series.round(1.4) === 1 && series.round(-1.4) === -1 && Number.isNaN(series.round(NaN)), \"integer\");\n\
    t.assert(series.round(1.2345, 2) === 1.23 && series.round(-1.2355, 3) === -1.236 && series.round(12.5, 0) === 13, \"places\");\n\
    t.assert(throws(() => series.round(1, -1)) && throws(() => series.round(1, 0.5)), \"precision\");\n\
  },\n\
  patterns(t) {\n\
    const c = (x: number, f: string, w: string) => t.assert(series.tostring(x, f) === w, `${f} of ${x}: ${series.tostring(x, f)}`);\n\
    c(5, \"0.00\", \"5.00\"); c(0.5, \"#.00\", \"0.50\"); c(0.5, \"0.##\", \"0.5\"); c(1234567.891, \"#,###.#\", \"1,234,567.9\");\n\
    c(1234, \"#,##0\", \"1,234\"); c(12, \"000\", \"012\"); c(-1234.5, \"#,###.##\", \"-1,234.5\"); c(0.0001, \"#.##\", \"0\");\n\
    c(-0.0001, \"#.##\", \"0\"); c(0.256, \"0.0%\", \"25.6%\"); c(0.256, \"#.# %\", \"25.6 %\"); c(1e22, \"#\", \"10000000000000000000000\");\n\
    c(0.125, \"0.00\", \"0.13\"); c(-0.125, \"0.00\", \"-0.13\"); c(0.285, \"0.00\", \"0.28\"); c(0.375, \"0.00\", \"0.38\"); c(0.2500000001, \"0.0\", \"0.3\");\n\
  },\n\
  special(t) {\n\
    t.assert(series.tostring(NaN) === \"NaN\" && series.tostring(Infinity) === \"Infinity\" && series.tostring(-Infinity, \"#\") === \"-Infinity\", \"non-finite\");\n\
    t.assert(series.tostring(999) === \"999\" && series.tostring(12345, \"volume\") === \"12.345K\" && series.tostring(-2.5e9, \"volume\") === \"-2.5B\", \"volume\");\n\
    t.assert(throws(() => series.tostring(1, \"#.##x\")) && throws(() => series.tostring(1, \"#.\" + \"#\".repeat(21))), \"pattern\");\n\
  },\n\
  format(t) {\n\
    t.assert(series.format(\"{0} of {1}\", 1.5, \"x\") === \"1.5 of x\" && series.format(\"{1}{0}\", true, 2) === \"2true\", \"plain\");\n\
    t.assert(series.format(\"a {0,number,#.##}% b\", 3.14159) === \"a 3.14% b\", \"pattern\");\n\
    t.assert(throws(() => series.format(\"{0,number}\", 1)) && throws(() => series.format(\"{1}\", 1)) && throws(() => series.format(\"{0,number,#}\", \"x\")), \"refused\");\n\
  },\n\
};\n",
    ));
}

#[test]
fn fixnan_mintick_and_time_stamps() {
    all_pass(&tested(
        "import { series } from \"@taji/indicators\";\n\
const throws = (f: () => unknown) => { try { f(); } catch { return true; } return false; };\n\
export default {\n\
  fixnan(t) {\n\
    let last = NaN; const out: number[] = [];\n\
    for (const x of [NaN, 1, NaN, NaN, 2, NaN]) { last = series.fixnan(x, last); out.push(last); }\n\
    t.assert(Number.isNaN(out[0]) && out.slice(1).join() === \"1,1,1,2,2\", out.join());\n\
  },\n\
  mintick(t) {\n\
    t.assert(series.tostring(1.5, \"mintick\", 0.25) === \"1.50\" && series.tostring(1.5, \"mintick\", 1) === \"2\" && series.tostring(1.5, \"percent\", 0.00001) === \"1.50000%\", \"ticks\");\n\
    t.assert(series.tostring(NaN, \"percent\") === \"NaN\" && throws(() => series.tostring(1, \"mintick\", 0)), \"edges\");\n\
  },\n\
  boolean(t) { t.assert(series.tostring(true) === \"true\" && series.tostring(false, \"#\") === \"false\", \"bool\"); },\n\
  stamps(t) {\n\
    const f = (p: string, ms: number) => series.format(`{0,date,${p}}`, ms);\n\
    t.assert(f(\"yyyy-MM-dd HH:mm:ss.SSS\", 1792799700123) === \"2026-10-23 23:55:00.123\", f(\"yyyy-MM-dd HH:mm:ss.SSS\", 1792799700123));\n\
    t.assert(f(\"d/M/yy\", 0) === \"1/1/70\" && f(\"yyyy-MM-dd\", -1) === \"1969-12-31\" && f(\"yyyy-MM-dd HH:mm\", 951782400000) === \"2000-02-29 00:00\", \"epoch\");\n\
    t.assert(f(\"yyyy'T'HH\", 0) === \"1970T00\" && f(\"'it''s' ''\", 0) === \"it's '\", f(\"yyyy'T'HH\", 0));\n\
    t.assert(throws(() => f(\"Z\", 0)) && throws(() => f(\"MMMMM\", 0)) && throws(() => f(\"aa\", 0)) && throws(() => f(\"E\", 0)) && throws(() => f(\"'x\", 0)) && throws(() => f(\"yyyy\", NaN)), \"refused\");\n\
  },\n\
};\n",
    ));
}
