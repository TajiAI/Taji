//! A Desk's agent-written indicators over the wire: `indicators/check`,
//! `write` and `test` on the shared V8 lane, the boot load of every
//! version a Desk holds on disk, and a deleted Desk's release. The kernel and the wire tests' app call these
//! same functions. Each runs on the app thread, bounded by the lane's budgets.

use crate::wire::Code;
use std::path::Path;

use serde_json::{Value, json};
use taji_indicators::manifest::Manifest;
use taji_indicators_host::customs::{Customs, Version};
use taji_script::{Diagnostic, Lane, Report, TestResult};
use taji_types::DeskId;

use crate::desks_dir::{self, LoadedDesk};
use crate::wire::Reply;

/// `source` compiled and checked at its manifest's defaults; defaults the
/// manifest itself refuses, or a `data.product` entry its product or words
/// refuse at them, are a diagnostic with no position. The definition is the
/// check's alone and goes with it.
fn checked(
    name: &str,
    source: &str,
    test: Option<&str>,
) -> Result<(Manifest, Report), Vec<Diagnostic>> {
    let lane = Lane::shared();
    let compiled = lane.scratch(&format!("{name}.ts"), source)?;
    let report = compiled
        .manifest
        .params(&Value::Null)
        .map_err(|e| format!("params: {e}"))
        .and_then(|params| {
            // Computed `data` that throws is the check's fault to report.
            let columns = if compiled.manifest.computed {
                lane.bound(compiled.def, &params)
                    .ok()
                    .map_or(Ok(Value::Null), |bound| {
                        crate::indicators::product_columns(&bound)
                    })
            } else {
                crate::indicators::product_columns(&compiled.manifest)
            };
            columns.map(|columns| lane.check(compiled.def, &params, &columns, test))
        });
    lane.drop_def(compiled.def);
    let report = report.map_err(|message| {
        vec![Diagnostic {
            line: 0,
            column: 0,
            message,
        }]
    })?;
    Ok((compiled.manifest, report))
}

/// Why `report` refuses a write: its fault, else its first failed invariant or test.
fn failed(report: &Report) -> Option<String> {
    if let Some(fault) = &report.fault {
        return Some(fault.clone());
    }
    let invariant = report.invariants.iter().find(|i| !i.ok).map(|i| {
        format!(
            "invariant {}: {}",
            i.name,
            i.detail.as_deref().unwrap_or_default()
        )
    });
    invariant.or_else(|| {
        report.tests.iter().find(|t| !t.ok).map(|t| {
            format!(
                "test {}: {}",
                t.name,
                t.message.as_deref().unwrap_or_default()
            )
        })
    })
}

fn compile_refusal(errors: Vec<Diagnostic>) -> Reply {
    Reply::refusal_with(
        Code::Compile,
        "the source does not compile",
        json!({ "errors": errors }),
    )
}

/// What `indicators/check` found; nothing is stored.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct IndicatorChecked {
    /// Why the source does not compile; empty when it does.
    pub errors: Vec<Diagnostic>,
    /// The check's report; `null` when `errors` is not empty.
    pub report: Option<Report>,
}

/// A version of a Desk's indicator, stored or already held.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct IndicatorWritten {
    /// `<name>@<N>`.
    pub definition: String,
    /// The check the source passed.
    pub report: Report,
}

/// A version's tests, run.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct IndicatorTested {
    /// `<name>@<N>`.
    pub definition: String,
    /// One result per test the `test` module declares.
    pub tests: Vec<TestResult>,
}

/// `indicators/check`: what a write would answer, nothing stored.
#[must_use]
pub fn check(source: &str, test: Option<&str>) -> IndicatorChecked {
    match checked("check", source, test) {
        Ok((_, report)) => IndicatorChecked {
            errors: Vec::new(),
            report: Some(report),
        },
        Err(errors) => IndicatorChecked {
            errors,
            report: None,
        },
    }
}

/// `indicators/write` into the Desk at `dir`: disk first, then `customs`, so
/// memory is never ahead of disk. The answer, and whether a version was stored.
///
/// # Errors
/// 422 `compile` or `check`, 500 `io`.
pub fn write(
    customs: &Customs,
    desk: DeskId,
    dir: &Path,
    name: &str,
    source: &str,
    test: Option<&str>,
) -> Result<(IndicatorWritten, bool), Reply> {
    let (manifest, report) = checked(name, source, test).map_err(compile_refusal)?;
    if let Some(why) = failed(&report) {
        return Err(Reply::refusal_with(
            Code::Check,
            why,
            json!({ "report": report }),
        ));
    }
    let latest = customs.latest(Some(desk), name);
    if let Some(held) = latest
        .as_ref()
        .filter(|v| &*v.source == source && v.test.as_deref() == test)
    {
        return Ok((
            IndicatorWritten {
                definition: held.definition(),
                report,
            },
            false,
        ));
    }
    let n = desks_dir::write_indicator(dir, name, latest.map_or(0, |v| v.n), source, test)
        .map_err(|e| Reply::refusal(Code::Io, e))?;
    let version = customs.insert(
        Some(desk),
        Version {
            name: name.to_string(),
            n,
            source: source.into(),
            test: test.map(Into::into),
            manifest,
        },
    );
    Ok((
        IndicatorWritten {
            definition: version.definition(),
            report,
        },
        true,
    ))
}

/// `indicators/test`: `test`, else the version's own, against `definition`.
///
/// # Errors
/// 404 `definition`, 400 `test`, 422 `compile` or `check`.
pub fn test(
    customs: &Customs,
    desk: DeskId,
    definition: &str,
    test: Option<&str>,
) -> Result<IndicatorTested, Reply> {
    let version = customs.resolve(Some(desk), definition).ok_or_else(|| {
        Reply::refusal(
            Code::Definition,
            format!("no definition {definition} on this desk"),
        )
    })?;
    let test = test
        .or(version.test.as_deref())
        .ok_or_else(|| Reply::refusal(Code::BadAsk, "test is neither given nor stored"))?;
    let definition = version.definition();
    let (_, report) = checked(&definition, &version.source, Some(test)).map_err(compile_refusal)?;
    if let Some(fault) = &report.fault {
        return Err(Reply::refusal_with(
            Code::Check,
            fault,
            json!({ "report": report }),
        ));
    }
    Ok(IndicatorTested {
        definition,
        tests: report.tests,
    })
}

/// A deleted `desk`'s versions out of `customs`, and off the lane each
/// definition no other Desk holds.
pub fn forget(customs: &Customs, desk: DeskId) {
    for version in customs.remove(Some(desk)) {
        if !customs.holds(&version.source) {
            Lane::shared().release(&version.source);
        }
    }
}

/// Every version each Desk holds on disk into `customs`, which a restored
/// binding resolves against; the lane starts only for a Desk holding one. A
/// version that no longer compiles is logged and skipped.
pub fn load(customs: &Customs, desks: &[LoadedDesk]) {
    for (path, meta, ..) in desks {
        for stored in desks_dir::indicators(path) {
            let definition = format!("{}@{}", stored.name, stored.n);
            match Lane::shared().compile(&format!("{definition}.ts"), &stored.source) {
                Ok(compiled) => {
                    customs.insert(
                        Some(meta.id),
                        Version {
                            name: stored.name,
                            n: stored.n,
                            source: stored.source.into(),
                            test: stored.test.map(Into::into),
                            manifest: compiled.manifest,
                        },
                    );
                }
                Err(d) => log::warn!(
                    "indicators: {definition} on desk {} no longer compiles ({})",
                    meta.id,
                    d.first().map_or("", |d| d.message.as_str())
                ),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RSI: &str = include_str!("../../taji-script/examples/rsi.ts");

    #[test]
    fn a_deleted_desks_definitions_leave_the_lane_unless_another_desk_holds_them() {
        let (lane, customs) = (Lane::shared(), Customs::default());
        let (gone, kept) = (DeskId::new(), DeskId::new());
        let own = format!("{RSI}// only the deleted desk's\n");
        let shared = format!("{RSI}// both desks'\n");
        let mut defs = Vec::new();
        for (desk, name, source) in [
            (gone, "own", &own),
            (gone, "a", &shared),
            (kept, "b", &shared),
        ] {
            let compiled = lane.compile("x.ts", source).unwrap();
            defs.push(compiled.def);
            customs.insert(
                Some(desk),
                Version {
                    name: name.into(),
                    n: 1,
                    source: source.as_str().into(),
                    test: None,
                    manifest: compiled.manifest,
                },
            );
        }
        forget(&customs, gone);
        assert_ne!(lane.compile("x.ts", &own).unwrap().def, defs[0]);
        assert_eq!(lane.compile("x.ts", &shared).unwrap().def, defs[1]);
        assert!(customs.latest_all(Some(gone)).is_empty());
    }
}
