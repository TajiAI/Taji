//! What analysts expect of a stock and what is said on its earnings calls:
//! `estimates`, `ratings` and `transcripts`. A body is `{symbol, rows}`: the
//! asked symbol, null for the market, and FMP's rows; a `ratings` row is
//! `{grade, target}`, the one or two FMP rows that state one firm's action.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use chrono::{NaiveDate, NaiveDateTime};
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::reference::{
    EstimateLine, Period, RatingAction, estimates, knowable, new_york, ratings, transcripts,
};
use taji_plugin::vendor::{Unit, VendorError, read};

use crate::source::{
    Days, asked, body_rows, date, latest, listed, listed_body, nonzero, now, one_of, symbol,
    trading,
};
use crate::statements::PERIODS;
use crate::{Client, FmpError, stock};

/// The most ratings a page is asked for: a page cut below what it was asked
/// for would read as the last.
const PAGE: u32 = 250;

/// The most characters a speaker's name holds.
const NAME: usize = 60;

/// The words of a name that start in lower case.
const JOINING: [&str; 27] = [
    "al", "and", "ben", "bin", "da", "das", "de", "del", "den", "der", "di", "do", "dos", "du",
    "e", "el", "ibn", "la", "le", "of", "te", "ten", "ter", "van", "von", "y", "zu",
];

/// What follows a comma in a name.
const AFTER: [&str; 9] = ["Jr.", "Jr", "Sr.", "Sr", "II", "III", "IV", "CFA", "PhD"];

/// A line, how FMP's fields of it begin, and the field of how many analysts it
/// is of.
const LINES: [(EstimateLine, &str, Option<&str>); 5] = [
    (EstimateLine::Revenue, "revenue", Some("numAnalystsRevenue")),
    (EstimateLine::Eps, "eps", Some("numAnalystsEps")),
    (EstimateLine::Ebitda, "ebitda", None),
    (EstimateLine::Ebit, "ebit", None),
    (EstimateLine::NetIncome, "netIncome", None),
];

fn none(ask: &Unit) -> VendorError {
    let item = ask.asked.as_ref().map(ToString::to_string);
    VendorError::NoSource(format!(
        "fmp: no {} of {}",
        ask.product.wire(),
        item.unwrap_or_default()
    ))
}

/// The consensus of the asked stock's annual periods, its quarters or both at
/// once, each row stamped `period`; either's refusal is the ask's.
pub(crate) async fn estimates(client: &Client, ask: &Unit) -> Result<Value, VendorError> {
    let symbol = symbol(ask)?;
    let read = async |(period, word, want): (Period, &str, u32)| {
        let query = [symbol.clone(), ("period", word.to_string())];
        let found = client.limited("/stable/analyst-estimates", &query, want);
        let mut rows = found.await.map_err(trading)?;
        for row in rows.iter_mut().filter_map(Value::as_object_mut) {
            row.insert("period".into(), period.word().into());
        }
        Ok::<_, VendorError>(rows)
    };
    let [annual, quarterly] = PERIODS;
    let rows = match ask.words.get("period").map(String::as_str) {
        None => {
            let (annual, quarterly) = tokio::try_join!(read(annual), read(quarterly))?;
            [annual, quarterly].concat()
        }
        Some("annual") => read(annual).await?,
        Some("quarterly") => read(quarterly).await?,
        Some(other) => {
            let why = format!("period {other}: annual or quarterly");
            return Err(VendorError::Ask(why));
        }
    };
    let body = json!({ "symbol": ask.symbol(), "rows": rows });
    if estimates_rows(&body, 0).is_empty() {
        return Err(none(ask));
    }
    Ok(body)
}

/// Each line an [`estimates`] body row states, known when fetched. FMP states
/// no currency and no fiscal year or quarter.
pub(crate) fn estimates_rows(raw: &Value, seen: i64) -> Vec<estimates::Row> {
    let Some(symbol) = read::text(&raw["symbol"]) else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for row in body_rows(raw) {
        let period = row["period"].as_str().and_then(Period::of_word);
        let (Some(period), Some(end)) = (period, date(&row["date"])) else {
            continue;
        };
        rows.extend(LINES.iter().filter_map(|(line, field, analysts)| {
            let [low, mean, high] =
                ["Low", "Avg", "High"].map(|end| nonzero(&row[format!("{field}{end}")]));
            low.or(mean).or(high)?;
            Some(estimates::Row {
                symbol: symbol.clone(),
                knowable_utc: seen,
                period: Some(period),
                period_end_date: Some(end),
                line: Some(*line),
                low,
                mean,
                high,
                analysts: (analysts.and_then(|field| row[field].as_i64())).filter(|n| *n > 0),
                ..Default::default()
            })
        }));
    }
    rows
}

/// Firms' grades and price targets of the asked stock, or the market's latest,
/// the newest action first. A route the plan lacks is left out while the other
/// answers.
pub(crate) async fn ratings(client: &Client, ask: &Unit) -> Result<Value, VendorError> {
    let days = Days::of(ask.from, ask.to);
    let reached = |rows: &[Value]| days.reached(rows, "publishedDate");
    let (grades, targets) = match asked(ask)? {
        Some(symbol) => {
            let query = [symbol];
            tokio::join!(
                async { Ok((client.get("/stable/grades", &query).await?.1, false)) },
                client.paged("/stable/price-target-news", &query, PAGE, reached),
            )
        }
        None => {
            let want = latest(ask).min(PAGE);
            tokio::join!(
                client.paged("/stable/grades-latest-news", &[], want, reached),
                client.paged("/stable/price-target-latest-news", &[], want, reached),
            )
        }
    };
    let (grades, targets, lacked) = match (grades, targets) {
        (Err(e @ FmpError::PlanRefused(_)), targets) => {
            (Default::default(), targets.map_err(one_of)?, Some(e))
        }
        (grades, Err(e @ FmpError::PlanRefused(_))) => {
            (grades.map_err(one_of)?, Default::default(), Some(e))
        }
        (grades, targets) => (grades.map_err(one_of)?, targets.map_err(one_of)?, None),
    };
    let [(grades, graded), (targets, targeted)] =
        [grades, targets].map(|rows| listed(rows, "publishedDate"));
    if ask.asked.is_some() && grades.is_empty() && targets.is_empty() {
        return Err(lacked.map_or_else(|| none(ask), one_of));
    }
    let seen = now();
    let by = read::unit_at(ask, seen).unwrap_or(seen);
    let rows = actions(grades, targets, &days, (by, seen));
    listed_body(ask, rows, graded.max(targeted), &days)
}

/// The actions `grades` and `targets`, read at `seen`, state of US stocks in
/// `days`, known `by` then, the newest first: a firm's one grade and one target
/// of a stock on one day are one action, any more of either each its own. The
/// hub cuts an answer to its `limit` as it comes, before it drops what is not
/// known yet.
fn actions(
    grades: Vec<Value>,
    targets: Vec<Value>,
    days: &Days,
    (by, seen): (i64, i64),
) -> Vec<Value> {
    type Stated = (Vec<Value>, Vec<Value>);
    let mut stated: BTreeMap<(NaiveDate, String, String), Stated> = BTreeMap::new();
    let key = |row: &Value, firm: &str| {
        let day = day(row).filter(|day| days.hold(*day) && stated_at(row, seen) <= by)?;
        Some((day, stock(&row["symbol"])?, read::text(&row[firm])?))
    };
    for grade in grades {
        if let Some(key) = key(&grade, "gradingCompany") {
            stated.entry(key).or_default().0.push(grade);
        }
    }
    for target in targets {
        if let Some(key) = key(&target, "analystCompany") {
            stated.entry(key).or_default().1.push(target);
        }
    }
    let mut actions = Vec::new();
    for (grades, targets) in stated.into_values() {
        if let ([grade], [target]) = (grades.as_slice(), targets.as_slice()) {
            actions.push(json!({ "grade": grade, "target": target }));
            continue;
        }
        actions.extend(grades.iter().map(|grade| json!({ "grade": grade })));
        actions.extend(targets.iter().map(|target| json!({ "target": target })));
    }
    actions.sort_by_cached_key(|action| Reverse(known(action, i64::MAX)));
    actions
}

/// The New York day of a grade or a target.
fn day(row: &Value) -> Option<NaiveDate> {
    date(&row["publishedDate"]).or_else(|| date(&row["date"]))
}

/// When a grade or a target was known: a day alone, when it had ended, or when
/// `seen` if sooner.
fn stated_at(row: &Value, seen: i64) -> i64 {
    published(&row["publishedDate"]).unwrap_or_else(|| knowable(None, day(row), seen).min(seen))
}

/// When the whole of an action was known: the later of its grade's and its
/// target's instants.
fn known(action: &Value, seen: i64) -> i64 {
    [&action["grade"], &action["target"]]
        .into_iter()
        .filter(|row| row.is_object())
        .map(|row| stated_at(row, seen))
        .max()
        .unwrap_or(seen)
}

/// A stamp's instant as New York time, though it ends in `Z`: the later
/// reading of the two, so never known early.
fn published(stamp: &Value) -> Option<i64> {
    let at: NaiveDateTime = stamp.as_str()?.trim_end_matches('Z').parse().ok()?;
    new_york(at.date(), at.time())
}

/// FMP's `word` for an action, in any case; `None` for one that is not surely
/// one of ours (`hold` may be the grade).
fn action(word: &str) -> Option<RatingAction> {
    let word = word.to_ascii_lowercase();
    let initiated = ["initialise", "initialize"].contains(&word.as_str());
    RatingAction::of_word(&word).or(initiated.then_some(RatingAction::Initiate))
}

/// Each [`ratings`] body row. FMP states no target before this one.
pub(crate) fn ratings_rows(raw: &Value, seen: i64) -> Vec<ratings::Row> {
    let asked = read::text(&raw["symbol"]);
    body_rows(raw)
        .filter_map(|row| {
            let (grade, target) = (&row["grade"], &row["target"]);
            let stated = if target.is_object() { target } else { grade };
            let [adjusted, posted] =
                ["adjPriceTarget", "priceTarget"].map(|key| nonzero(&target[key]));
            Some(ratings::Row {
                symbol: asked.clone().or_else(|| stock(&stated["symbol"]))?,
                knowable_utc: known(row, seen),
                date: day(stated),
                firm: read::text(&grade["gradingCompany"])
                    .or_else(|| read::text(&target["analystCompany"]))?,
                analyst: read::text(&target["analystName"]),
                action: read::text(&grade["action"]).and_then(|word| action(&word)),
                grade_from: read::text(&grade["previousGrade"]),
                grade_to: read::text(&grade["newGrade"]),
                target_to: adjusted.or(posted),
                // Before a split the target was adjusted for, it is on the old basis.
                price_then: nonzero(&stated["priceWhenPosted"])
                    .filter(|_| adjusted.is_none_or(|adjusted| Some(adjusted) == posted)),
                url: read::text(&stated["newsURL"]),
                ..Default::default()
            })
        })
        .collect()
}

/// The asked stock's calls, the newest first, or the one of the `call` word.
pub(crate) async fn transcripts(client: &Client, ask: &Unit) -> Result<Value, VendorError> {
    let symbol = symbol(ask)?;
    let rows = match ask.words.get("call") {
        None => {
            let route = "/stable/earning-call-transcript-dates";
            let (_, mut rows) = client.get(route, &[symbol]).await.map_err(one_of)?;
            rows.sort_by_cached_key(|row| Reverse(date(&row["date"])));
            if rows.is_empty() {
                return Err(none(ask));
            }
            rows
        }
        Some(call) => {
            let (year, quarter) = (call.split_once('Q'))
                .and_then(|(year, quarter)| {
                    Some((year.parse::<i64>().ok()?, quarter.parse::<i64>().ok()?))
                })
                .ok_or_else(|| VendorError::Ask(format!("call {call}: as 2025Q3")))?;
            let query = [
                symbol,
                ("year", year.to_string()),
                ("quarter", quarter.to_string()),
            ];
            let found = client.get("/stable/earning-call-transcript", &query);
            let (_, found) = found.await.map_err(one_of)?;
            let mut held = (found.into_iter())
                .find(|row| read::text(&row["content"]).is_some())
                .ok_or_else(|| {
                    let of = ask.symbol().unwrap_or_default();
                    VendorError::NoSource(format!("fmp holds no {call} call of {of}"))
                })?;
            // As the list of calls names them.
            held["fiscalYear"] = year.into();
            held["quarter"] = quarter.into();
            vec![held]
        }
    };
    Ok(json!({ "symbol": ask.symbol(), "rows": rows }))
}

/// A row for each call of a [`transcripts`] body, or for each turn of the one
/// it holds the text of, known when the call's day had ended, or when fetched
/// if sooner.
pub(crate) fn transcripts_rows(raw: &Value, seen: i64) -> Vec<transcripts::Row> {
    let Some(symbol) = read::text(&raw["symbol"]) else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for row in body_rows(raw) {
        let whole = |key: &str| {
            let stated = &row[key];
            stated.as_i64().or_else(|| stated.as_str()?.parse().ok())
        };
        let date = date(&row["date"]);
        let call = transcripts::Row {
            symbol: symbol.clone(),
            knowable_utc: knowable(None, date, seen).min(seen),
            fiscal_year: whole("fiscalYear"),
            fiscal_quarter: whole("quarter"),
            date,
            ..Default::default()
        };
        match read::text(&row["content"]) {
            None => rows.push(call),
            Some(text) => rows.extend(turns(&text).into_iter().zip(1..).map(
                |((speaker, words), turn)| transcripts::Row {
                    turn: Some(turn),
                    speaker: speaker.map(String::from),
                    text: Some(words),
                    ..call.clone()
                },
            )),
        }
    }
    rows
}

/// Who said what in a call's `text`, in order: a line `Name: words` starts a
/// turn that holds the lines after it. What comes before the first is no one's.
fn turns(text: &str) -> Vec<(Option<&str>, String)> {
    let mut turns = vec![(None, Vec::new())];
    for line in text.lines() {
        match (line.trim_start().split_once(": ")).filter(|(name, _)| speaks(name)) {
            Some((name, words)) => turns.push((Some(name), vec![words])),
            None => turns.last_mut().expect("the first turn").1.push(line),
        }
    }
    (turns.into_iter())
        .map(|(name, lines)| (name, lines.join("\n").trim().to_string()))
        .filter(|(_, words)| !words.is_empty())
        .collect()
}

/// Whether the words before a line's `: ` name a speaker: a short run of
/// capitalised words, [`JOINING`] ones between them, one of [`AFTER`] past a
/// comma. An initial's or a title's `.` (`C.J.`, `Jr.`) ends no sentence.
fn speaks(name: &str) -> bool {
    let short = |word: &str| {
        !word.contains('.')
            || (word.split('.').filter(|part| !part.is_empty()))
                .all(|part| part.starts_with(char::is_uppercase) && part.chars().count() <= 2)
    };
    let named = |word: &str| {
        (word.starts_with(char::is_uppercase) && short(word)) || JOINING.contains(&word)
    };
    let (whole, titled) = match name.split_once(", ") {
        Some((whole, after)) => (whole, AFTER.contains(&after)),
        None => (name, true),
    };
    whole.starts_with(char::is_uppercase)
        && name.chars().count() <= NAME
        && titled
        && !whole.contains([',', ';', '!', '?'])
        && !whole.contains(|c: char| c.is_ascii_digit())
        && whole.split_whitespace().all(named)
}

#[cfg(test)]
mod tests;
