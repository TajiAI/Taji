//! `desk/<id>/series`: the bodies of `add` and `remove`, and the refusals a
//! bind answers with. The rows themselves read at `desk/<id>/series`, and each
//! one draws as an indicator on its pane.

use taji_chart_objects::ObjectId;
use uuid::Uuid;

use super::data::bad_ask;
use super::{Reply, answers};
use crate::series::Refusal;
use taji_trading::hub::store;

/// A registered `series:<name>` column bound to a chart pane as an indicator.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SeriesAddition {
    /// The chart pane's numeric id.
    pub pane_id: u32,
    /// The registered series dataset, `series:<name>`.
    pub dataset: String,
    /// The table's column to draw; may be left out only where the table carries one.
    #[serde(default)]
    pub column: Option<String>,
}

/// A bound series row to remove from a Desk.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SeriesRemoval {
    /// The bound row's own UUID.
    pub id: String,
}

/// The `series:` prefix is required: a ticker is not a dataset, and guessing
/// which one was meant is how the wrong series gets drawn.
pub fn adding(body: &[u8]) -> Result<(u32, String, Option<String>), Reply> {
    let SeriesAddition {
        pane_id,
        dataset,
        column,
    } = answers::ask(body)?;
    let dataset = dataset.trim();
    if dataset.is_empty() {
        return Err(bad_ask("dataset is missing or malformed"));
    }
    let dataset = dataset.to_lowercase();
    if !dataset.starts_with(store::CUSTOM) {
        return Err(bad_ask(format!("dataset is {}<name>", store::CUSTOM)));
    }
    let column = column
        .as_deref()
        .map(str::trim)
        .filter(|column| !column.is_empty())
        .map(str::to_string);
    Ok((pane_id, dataset, column))
}

/// A bound series row's id, parsed as a UUID.
pub fn removing(body: &[u8]) -> Result<ObjectId, Reply> {
    let SeriesRemoval { id } = answers::ask(body)?;
    Uuid::parse_str(&id)
        .map(ObjectId)
        .map_err(|_| bad_ask("id is missing or malformed"))
}

/// A bind's refusal as the answer: the status and the code word it named.
#[must_use]
pub fn refused(r: &Refusal) -> Reply {
    Reply::refusal(r.code, &r.words)
}
