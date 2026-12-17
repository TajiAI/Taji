//! SEC's Form 13F data sets in two tables (`schema.sql`): `holdings_13f`,
//! every filer's lines, and `holdings_13f_sets`, the sets held. A set is
//! loaded off the tables its source stages, by DuckDB's own `read_csv`; a
//! 13F-HR filed after the newest set's window is put beside them, read per
//! filing ([`put`]). [`Sets`] is a source's door to them.

use std::path::Path;

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_plugin::vendor::filings::{Filing, accepted_utc};
#[cfg(test)]
use taji_plugin::vendor::holdings::Sets as _;
pub use taji_plugin::vendor::holdings::is_cusip;
use taji_plugin::vendor::holdings::{self as vendor, Chosen, Flow, Fund, HeldSet, Report, SetLine};

use super::{Pull, PullAsk, Store, db};
use taji_plugin::vendor::VendorError;

/// The sets held, newest window first.
///
/// # Errors
/// The store's words.
pub fn held(root: &Path) -> Result<Vec<HeldSet>, String> {
    db::read(root, |c| {
        let mut statement = c
            .prepare(
                "SELECT name, CAST(window_end AS VARCHAR), loaded_utc FROM holdings_13f_sets
                 ORDER BY window_end DESC",
            )
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        let mut held = Vec::new();
        for row in rows {
            let (name, end, loaded_utc) = row.map_err(|e| e.to_string())?;
            let window_end =
                NaiveDate::parse_from_str(&end, "%Y-%m-%d").map_err(|e| e.to_string())?;
            held.push(HeldSet {
                name,
                window_end,
                loaded_utc,
            });
        }
        Ok(held)
    })
}

/// `dir`'s staged set `name` (its `SUBMISSION.tsv`, `COVERPAGE.tsv`,
/// `INFOTABLE.tsv` and `units.tsv`) into `holdings_13f`, summed per
/// (accession, CUSIP, put/call), `value` times the accession's multiplier,
/// in place of any lines a filing read on its own [`put`]; a line with no
/// CUSIP has no identity and is dropped. The lines and the sets row are one
/// transaction: a failed load holds nothing of the set. Answers the lines
/// written.
///
/// # Errors
/// DuckDB's words.
pub fn load(
    root: &Path,
    name: &str,
    window_end: NaiveDate,
    dir: &Path,
    loaded_utc: i64,
) -> Result<usize, String> {
    let table = |file: &str| {
        let path = dir.join(file).to_string_lossy().replace('\'', "''");
        format!(
            "read_csv('{path}', delim = '\\t', header = true, quote = '', escape = '', all_varchar = true)"
        )
    };
    // The first stated issuer and class of a security, in the table's order.
    let sql = format!(
        "INSERT INTO holdings_13f (accession, filer_cik, filer_name, form, amendment, quarter, filed, cusip,
                                   issuer, class_title, put_call, principal, shares, value, value_unit_ambiguous)
         SELECT i.ACCESSION_NUMBER, CAST(s.CIK AS BIGINT),
                any_value(nullif(trim(c.FILINGMANAGER_NAME), '')), any_value(trim(s.SUBMISSIONTYPE)),
                any_value(nullif(trim(c.AMENDMENTTYPE), '')),
                any_value(strptime(c.REPORTCALENDARORQUARTER, '%d-%b-%Y')::DATE),
                any_value(strptime(s.FILING_DATE, '%d-%b-%Y')::DATE),
                upper(trim(i.CUSIP)),
                arg_min(nullif(trim(i.NAMEOFISSUER), ''), TRY_CAST(i.INFOTABLE_SK AS BIGINT)),
                arg_min(nullif(trim(i.TITLEOFCLASS), ''), TRY_CAST(i.INFOTABLE_SK AS BIGINT)),
                nullif(upper(trim(i.PUTCALL)), ''),
                arg_min(trim(i.SSHPRNAMTTYPE), TRY_CAST(i.INFOTABLE_SK AS BIGINT)) = 'PRN',
                sum(coalesce(TRY_CAST(i.SSHPRNAMT AS HUGEINT), 0)),
                sum(coalesce(TRY_CAST(i.VALUE AS HUGEINT), 0)) * any_value(CAST(u.multiplier AS HUGEINT)),
                any_value(CAST(u.ambiguous AS BOOLEAN))
         FROM {info} i
         JOIN {sub} s USING (ACCESSION_NUMBER)
         JOIN {cover} c USING (ACCESSION_NUMBER)
         JOIN {units} u ON u.accession = i.ACCESSION_NUMBER
         WHERE nullif(trim(i.CUSIP), '') IS NOT NULL
         GROUP BY i.ACCESSION_NUMBER, s.CIK, upper(trim(i.CUSIP)), nullif(upper(trim(i.PUTCALL)), '')",
        info = table("INFOTABLE.tsv"),
        sub = table("SUBMISSION.tsv"),
        cover = table("COVERPAGE.tsv"),
        units = table("units.tsv"),
    );
    let replaced = format!(
        "DELETE FROM holdings_13f WHERE accession IN (SELECT ACCESSION_NUMBER FROM {})",
        table("SUBMISSION.tsv")
    );
    let name = name.to_string();
    db::write_sync(
        root,
        db::Applying::default(),
        move |c| {
            c.execute(&replaced, []).map_err(|e| e.to_string())?;
            let lines = c.execute(&sql, []).map_err(|e| e.to_string())?;
            c.execute(
                "INSERT INTO holdings_13f_sets VALUES (?, CAST(? AS DATE), ?)",
                duckdb::params![name, window_end.to_string(), loaded_utc],
            )
            .map_err(|e| e.to_string())?;
            Ok(lines)
        },
        |_, lines| Ok(*lines),
    )
}

/// `filing`'s `report` (a 13F-HR or 13F-HR/A) into `holdings_13f`, in place
/// of any lines it held of the accession: one transaction, queued
/// ([`db::write`]). A report with no line writes none. The lines written are
/// logged once it lands.
///
/// # Errors
/// A filing or report that states no CIK, filing date or period, or the
/// write unqueued.
pub fn put(root: &Path, filing: &Filing, report: &Report) -> Result<(), String> {
    let cik: i64 = filing
        .cik
        .parse()
        .map_err(|_| format!("{}: CIK {}", filing.accession, filing.cik))?;
    let day = |text: Option<&str>| {
        text.and_then(|t| NaiveDate::parse_from_str(t, "%Y-%m-%d").ok())
            .map(|d| d.to_string())
    };
    let filed = day(Some(&filing.filed)).ok_or_else(|| format!("{}: filed", filing.accession))?;
    let quarter =
        day(report.period.as_deref()).ok_or_else(|| format!("{}: period", filing.accession))?;
    let accepted = report.accepted.as_deref().and_then(accepted_utc);
    let (accession, lines) = (filing.accession.clone(), report.lines.len());
    let (filing, report) = (filing.clone(), report.clone());
    db::write(
        root,
        db::Applying::default(),
        move |c| {
            c.execute(
                "DELETE FROM holdings_13f WHERE accession = ?",
                [&filing.accession],
            )
            .map_err(|e| e.to_string())?;
            let mut insert = c
                .prepare(
                    "INSERT INTO holdings_13f VALUES
                 (?, ?, ?, ?, ?, CAST(? AS DATE), CAST(? AS DATE), upper(?), ?, ?, ?, ?, ?, ?, ?, ?)",
                )
                .map_err(|e| e.to_string())?;
            for line in &report.lines {
                insert
                    .execute(duckdb::params![
                        filing.accession,
                        cik,
                        report.filer_name,
                        filing.form,
                        report.amendment,
                        quarter,
                        filed,
                        line.cusip,
                        line.issuer,
                        line.class_title,
                        line.put_call,
                        line.principal,
                        line.shares,
                        line.value,
                        report.ambiguous,
                        accepted,
                    ])
                    .map_err(|e| e.to_string())?;
            }
            Ok(())
        },
        |_, ()| Ok(()),
        move |written| match written {
            Ok(()) => log::info!("store: 13F {accession}: {lines} lines"),
            Err(why) => log::warn!("store: 13F {accession} not written: {why}"),
        },
    )
}

/// The 13F sets and the filings beside them as one store holds them.
pub struct Sets {
    store: Store,
}

impl Sets {
    pub(in crate::hub) fn of(store: &Store) -> Self {
        Self {
            store: store.clone(),
        }
    }

    /// `sql`'s rows through `row` on a store worker.
    fn query<T: Send + 'static>(
        &self,
        sql: String,
        row: fn(&duckdb::Row<'_>) -> duckdb::Result<T>,
    ) -> Result<Vec<T>, String> {
        db::read(&self.store.root, move |c| {
            let mut statement = c.prepare(&sql).map_err(|e| e.to_string())?;
            let rows = statement.query_map([], row).map_err(|e| e.to_string())?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())
        })
    }
}

impl vendor::Sets for Sets {
    fn held(&self) -> Result<Vec<HeldSet>, String> {
        held(&self.store.root)
    }

    fn load(
        &self,
        name: &str,
        window_end: NaiveDate,
        dir: &Path,
        loaded_utc: i64,
    ) -> Result<usize, String> {
        load(&self.store.root, name, window_end, dir, loaded_utc)
    }

    fn put(&self, filing: &Filing, report: &Report) -> Result<(), String> {
        put(&self.store.root, filing, report)
    }

    fn pull(&self, name: &str) -> Result<Box<dyn vendor::Pull>, String> {
        let pull = self.store.pull(&PullAsk {
            at_utc: taji_types::clock::now().as_second(),
            provider: "sec",
            product: "holdings_13f",
            dataset: &format!("holdings_13f:{name}"),
            ask: json!({ "name": name }),
            cost_usd: Decimal::ZERO,
        })?;
        Ok(Box::new(pull))
    }

    fn taken_in(&self, name: &str) {
        self.store.taken_in(&format!("holdings_13f:{name}"), None);
    }

    fn held_accessions(&self, accessions: &[String]) -> Result<Vec<String>, String> {
        if accessions.is_empty() {
            return Ok(Vec::new());
        }
        let listed: Vec<String> = accessions
            .iter()
            .map(|a| format!("'{}'", a.replace('\'', "''")))
            .collect();
        let sql = format!(
            "SELECT DISTINCT accession FROM holdings_13f WHERE accession IN ({})",
            listed.join(", ")
        );
        self.query(sql, |r| r.get::<_, String>(0))
    }

    fn latest_filed(
        &self,
        quarters: &[NaiveDate],
        at: i64,
        day: NaiveDate,
    ) -> Result<Vec<Option<String>>, String> {
        let quarters: Vec<String> = quarters.iter().map(|q| format!("DATE '{q}'")).collect();
        self.query(
            format!(
                "SELECT CAST(max(filed) AS VARCHAR) FROM holdings_13f
                 WHERE quarter IN ({}) AND ({})",
                quarters.join(", "),
                known(at, day)
            ),
            |r| r.get::<_, Option<String>>(0),
        )
    }

    fn accessions(
        &self,
        quarters: &[NaiveDate],
        at: i64,
        day: NaiveDate,
        cusips: &[String],
    ) -> Result<Vec<Chosen>, String> {
        let Some(listed) = listed_in(cusips) else {
            return Ok(Vec::new());
        };
        let cte = chosen(quarters, at, day, &holding(&listed));
        self.query(
            format!(
                "{cte} SELECT accession, filer_cik, filer_name, CAST(quarter AS VARCHAR), CAST(filed AS VARCHAR),
                          CAST(total AS VARCHAR), accepted_utc FROM chosen"
            ),
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, Option<i64>>(6)?,
                ))
            },
        )
    }

    fn lines(
        &self,
        quarters: &[NaiveDate],
        at: i64,
        day: NaiveDate,
        cusips: &[String],
    ) -> Result<Vec<SetLine>, String> {
        let Some(listed) = listed_in(cusips) else {
            return Ok(Vec::new());
        };
        let cte = chosen(quarters, at, day, &holding(&listed));
        self.query(
            format!(
                "{cte} SELECT h.accession, h.cusip, h.put_call, h.issuer, h.class_title, h.principal,
                          CAST(h.shares AS VARCHAR), CAST(h.value AS VARCHAR), h.value_unit_ambiguous
                   FROM holdings_13f h JOIN chosen USING (accession) WHERE h.cusip IN ({listed})"
            ),
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, bool>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, bool>(8)?,
                ))
            },
        )
    }

    fn funds(
        &self,
        quarter: NaiveDate,
        at: i64,
        day: NaiveDate,
        through: NaiveDate,
    ) -> Result<Vec<Fund>, String> {
        self.query(
            format!(
                "{cte}, top AS (
                SELECT filer_cik, max(filer_name) AS filer_name, sum(total) AS value FROM chosen
                GROUP BY filer_cik ORDER BY value DESC, filer_cik LIMIT 50)
             SELECT top.filer_cik, top.filer_name, CAST(top.value AS VARCHAR),
                    count(DISTINCT h.cusip || '|' || coalesce(h.put_call, ''))
             FROM top JOIN chosen c ON c.filer_cik = top.filer_cik JOIN holdings_13f h ON h.accession = c.accession
             GROUP BY top.filer_cik, top.filer_name, top.value ORDER BY top.value DESC, top.filer_cik",
                cte = chosen(&[quarter], at, day, &filed_through(through)),
            ),
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            },
        )
    }

    /// Bought is the change × value / shares where a line grew or is new,
    /// sold the |change| × the prior value / prior shares where it shrank or
    /// sold out. The issuer is the name most filers state: some file the
    /// CUSIP as it.
    fn flows(
        &self,
        prior: NaiveDate,
        quarter: NaiveDate,
        at: i64,
        day: NaiveDate,
        through: NaiveDate,
    ) -> Result<Vec<Flow>, String> {
        self.query(
            format!(
                "{cte},
             steady AS (SELECT filer_cik FROM chosen GROUP BY filer_cik HAVING count(DISTINCT quarter) = 2),
             pos AS (
                SELECT c.filer_cik, c.quarter, h.cusip, sum(h.shares) AS shares, sum(h.value) AS value,
                       mode(h.issuer) AS issuer
                FROM holdings_13f h JOIN chosen c USING (accession)
                WHERE h.put_call IS NULL AND c.filer_cik IN (SELECT filer_cik FROM steady)
                GROUP BY c.filer_cik, c.quarter, h.cusip),
             cur AS (SELECT * FROM pos WHERE quarter = DATE '{quarter}'),
             pri AS (SELECT * FROM pos WHERE quarter = DATE '{prior}'),
             flows AS (
                SELECT coalesce(cur.cusip, pri.cusip) AS cusip, coalesce(cur.issuer, pri.issuer) AS issuer,
                       CASE WHEN cur.shares > coalesce(pri.shares, 0)
                            THEN CAST(cur.shares - coalesce(pri.shares, 0) AS DOUBLE) * CAST(cur.value AS DOUBLE)
                                 / CAST(cur.shares AS DOUBLE)
                            ELSE 0 END AS bought,
                       CASE WHEN coalesce(cur.shares, 0) < pri.shares
                            THEN CAST(pri.shares - coalesce(cur.shares, 0) AS DOUBLE) * CAST(pri.value AS DOUBLE)
                                 / CAST(pri.shares AS DOUBLE)
                            ELSE 0 END AS sold
                FROM cur FULL OUTER JOIN pri ON cur.filer_cik = pri.filer_cik AND cur.cusip = pri.cusip)
             SELECT cusip, mode(issuer), sum(bought) - sum(sold) AS net, count_if(bought > 0), count_if(sold > 0)
             FROM flows GROUP BY cusip HAVING net <> 0",
                cte = chosen(&[prior, quarter], at, day, &filed_through(through)),
            ),
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, f64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            },
        )
    }
}

impl vendor::Pull for Pull {
    fn call(&mut self, entry: Value) {
        Pull::call(self, entry);
    }

    fn ended(self: Box<Self>, answer: Result<usize, &VendorError>) {
        match answer {
            Ok(rows) => self.answered(rows),
            Err(e) => self.refused(&e.clone().into()),
        }
    }
}

/// The CUSIPs among `cusips` as an SQL list, `None` without one.
fn listed_in(cusips: &[String]) -> Option<String> {
    let listed: Vec<String> = (cusips.iter())
        .filter(|c| is_cusip(c))
        .map(|c| format!("'{c}'"))
        .collect();
    (!listed.is_empty()).then(|| listed.join(", "))
}

/// The filers holding any of `listed` (an SQL list), a predicate on
/// `holdings_13f`.
fn holding(listed: &str) -> String {
    format!("filer_cik IN (SELECT filer_cik FROM holdings_13f WHERE cusip IN ({listed}))")
}

/// The sets' lines alone, filed through `through` (the newest set's window
/// end): a top-up is a symbol read's.
fn filed_through(through: NaiveDate) -> String {
    format!("filed <= DATE '{through}'")
}

/// Whether a `holdings_13f` line is knowable at `at`, its New York day `day`:
/// at its acceptance, else on the New York day after its filing date.
fn known(at: i64, day: NaiveDate) -> String {
    format!(
        "CASE WHEN accepted_utc IS NULL THEN filed < DATE '{day}' ELSE accepted_utc <= {at} END"
    )
}

/// `chosen`: the accessions of each (filer, quarter)'s report among
/// `quarters`, knowable at `at` and of filers `filers` (a predicate on
/// `holdings_13f`): the newest 13F-HR or restating 13F-HR/A, and each
/// additive one filed after it (every additive one where none is not). `acc`
/// carries each accession's total and acceptance.
fn chosen(quarters: &[NaiveDate], at: i64, day: NaiveDate, filers: &str) -> String {
    let quarters: Vec<String> = quarters.iter().map(|q| format!("DATE '{q}'")).collect();
    format!(
        "WITH acc AS (
            SELECT accession, filer_cik, quarter, max(filer_name) AS filer_name, max(filed) AS filed,
                   max(accepted_utc) AS accepted_utc, sum(value) AS total,
                   bool_or(form = '13F-HR/A' AND upper(coalesce(amendment, '')) = 'NEW HOLDINGS') AS additive
            FROM holdings_13f
            WHERE quarter IN ({quarters}) AND ({known}) AND form IN ('13F-HR', '13F-HR/A')
              AND ({filers})
            GROUP BY accession, filer_cik, quarter),
         lead AS (
            SELECT filer_cik, quarter, filed AS lead_filed, accession AS lead_accession FROM acc
            WHERE NOT additive
            QUALIFY row_number() OVER (PARTITION BY filer_cik, quarter ORDER BY filed DESC, accession DESC) = 1),
         chosen AS (
            SELECT acc.* FROM acc LEFT JOIN lead USING (filer_cik, quarter)
            WHERE lead.lead_accession IS NULL OR acc.accession = lead.lead_accession
               OR (acc.additive AND (acc.filed > lead.lead_filed
                   OR (acc.filed = lead.lead_filed AND acc.accession > lead.lead_accession))))",
        quarters = quarters.join(", "),
        known = known(at, day),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::store::Store;

    fn stage(dir: &Path, cik: &str) {
        std::fs::create_dir_all(dir).unwrap();
        let write = |file: &str, text: &str| std::fs::write(dir.join(file), text).unwrap();
        write(
            "SUBMISSION.tsv",
            &format!(
                "ACCESSION_NUMBER\tFILING_DATE\tSUBMISSIONTYPE\tCIK\nA\t14-AUG-2022\t13F-HR\t{cik}\n"
            ),
        );
        write(
            "COVERPAGE.tsv",
            "ACCESSION_NUMBER\tREPORTCALENDARORQUARTER\tAMENDMENTTYPE\tFILINGMANAGER_NAME\nA\t30-JUN-2022\t\tA \"Q\" Fund\n",
        );
        write(
            "INFOTABLE.tsv",
            "ACCESSION_NUMBER\tINFOTABLE_SK\tNAMEOFISSUER\tTITLEOFCLASS\tCUSIP\tVALUE\tSSHPRNAMT\tSSHPRNAMTTYPE\tPUTCALL\n\
             A\t1\tAPPLE INC\tCOM\t000000AA0\t150\t1000\tSH\t\n\
             A\t2\tApple\tCOM\t000000AA0\t15\t100\tSH\t\n\
             A\t3\tAPPLE INC\tCOM\t000000AA0\t5\t20\tSH\tPut\n\
             A\t4\tNO CUSIP\tCOM\t\t5\t20\tSH\t\n",
        );
        write(
            "units.tsv",
            "accession\tmultiplier\tambiguous\nA\t1000\tfalse\n",
        );
    }

    /// A set's lines sum per (accession, CUSIP, put/call) in dollars beside
    /// its sets row; a set whose load fails holds nothing of it.
    #[test]
    fn a_set_lands_whole_or_not_at_all() {
        let root = std::env::temp_dir().join(format!("taji-13f-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let store = Store::new(root.clone());
        let end = NaiveDate::from_ymd_opt(2022, 8, 31).unwrap();
        stage(&root.join("bad"), "x");
        assert!(load(&store.root, "bad", end, &root.join("bad"), 7).is_err());
        assert_eq!(held(&store.root).unwrap(), []);
        stage(&root.join("good"), "0000000003");
        assert_eq!(load(&store.root, "good", end, &root.join("good"), 7), Ok(2));
        assert_eq!(
            held(&store.root).unwrap(),
            [HeldSet {
                name: "good".into(),
                window_end: end,
                loaded_utc: 7
            }]
        );
        let lines = db::read(&store.root, |c| {
            let mut s = c
                .prepare(
                    "SELECT filer_cik, filer_name, form, amendment, CAST(quarter AS VARCHAR),
                            CAST(filed AS VARCHAR), issuer, put_call, CAST(shares AS BIGINT),
                            CAST(value AS BIGINT), value_unit_ambiguous
                     FROM holdings_13f ORDER BY put_call NULLS FIRST",
                )
                .map_err(|e| e.to_string())?;
            let rows = s
                .query_map([], |r| {
                    Ok(format!(
                        "{} {:?} {} {:?} {} {} {:?} {:?} {} {} {}",
                        r.get::<_, i64>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, Option<String>>(6)?,
                        r.get::<_, Option<String>>(7)?,
                        r.get::<_, i64>(8)?,
                        r.get::<_, i64>(9)?,
                        r.get::<_, bool>(10)?,
                    ))
                })
                .map_err(|e| e.to_string())?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())
        })
        .unwrap();
        assert_eq!(
            lines,
            [
                r#"3 Some("A \"Q\" Fund") 13F-HR None 2022-06-30 2022-08-14 Some("APPLE INC") None 1100 165000 false"#,
                r#"3 Some("A \"Q\" Fund") 13F-HR None 2022-06-30 2022-08-14 Some("APPLE INC") Some("PUT") 20 5000 false"#,
            ]
        );
        // Windows refuses to remove a file the store still holds open.
        drop(store);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A set of filer 3's lines in the store under `name`, at its root.
    fn loaded(name: &str) -> (std::path::PathBuf, Sets) {
        let root = std::env::temp_dir().join(format!("taji-13f-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let store = Store::new(root.clone());
        let end = NaiveDate::from_ymd_opt(2022, 8, 31).unwrap();
        stage(&root.join("set"), "0000000003");
        assert_eq!(load(&store.root, "set", end, &root.join("set"), 7), Ok(2));
        (root, Sets::of(&store))
    }

    /// A CUSIP that is not one (a quote, a parenthesis) reaches no statement:
    /// asked alone, it answers no filer and no line.
    #[test]
    fn a_cusip_that_is_not_one_answers_nothing() {
        let (root, sets) = loaded("cusip");
        let quarter = NaiveDate::from_ymd_opt(2022, 6, 30).unwrap();
        let day = NaiveDate::from_ymd_opt(2030, 1, 2).unwrap();
        let at = 1_893_600_000;
        let real = ["000000AA0".to_string()];
        assert_eq!(
            sets.accessions(&[quarter], at, day, &real).unwrap().len(),
            1
        );
        let forged = ["x') OR ('1'='1".to_string()];
        assert_eq!(
            sets.accessions(&[quarter], at, day, &forged),
            Ok(Vec::new())
        );
        assert_eq!(sets.lines(&[quarter], at, day, &forged), Ok(Vec::new()));
        drop(sets);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// No accession asked holds none.
    #[test]
    fn no_accession_asked_holds_none() {
        let (root, sets) = loaded("accessions");
        assert_eq!(sets.held_accessions(&[]), Ok(Vec::new()));
        assert_eq!(
            sets.held_accessions(&["A".to_string(), "B".to_string()]),
            Ok(vec!["A".to_string()])
        );
        drop(sets);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
