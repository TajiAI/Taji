//! `desk/<id>/watches`: the bodies of `pause`, `remove`, `clone` and `read`
//! (`add` and `edit` take [`crate::watches::AlertSpec`]).
//! Whether the trigger is already watched, which watch an id names, and what
//! the spot is, are the app's own answers.

use schemars::JsonSchema;
use serde::Deserialize;
use uuid::Uuid;

use super::answers::ask;
use super::{Reply, bad_ask};

/// One watch.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WatchId {
    /// The watch's id, a UUID.
    #[schemars(with = "String")]
    id: Uuid,
}

/// The watches to copy.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WatchIds {
    /// The watches' ids, at least one: a new `active` watch per id, with its source's trigger and options and no fires, whatever the source's state.
    #[schemars(with = "Vec<String>")]
    ids: Vec<Uuid>,
}

/// The fires to mark read.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WatchFires {
    /// The watches whose fires are read; absent, every watch's.
    #[serde(default)]
    #[schemars(with = "Option<Vec<String>>")]
    ids: Option<Vec<Uuid>>,
    /// With exactly one id, only that watch's fire at this UTC second (a log row clicked).
    #[serde(default)]
    at_utc: Option<i64>,
}

/// `{id}`, the watch's own.
pub fn removing(body: &[u8]) -> Result<Uuid, Reply> {
    ask::<WatchId>(body).map(|watch| watch.id)
}

/// `{ids}`, the watches to clone, at least one.
pub fn cloning(body: &[u8]) -> Result<Vec<Uuid>, Reply> {
    let WatchIds { ids } = ask(body)?;
    if ids.is_empty() {
        return Err(bad_ask("ids is a list of watch ids"));
    }
    Ok(ids)
}

/// `{ids?, at_utc?}`: the watches whose fires are read, every one when absent;
/// `at_utc` the one fire's second, of one id.
pub fn reading(body: &[u8]) -> Result<(Option<Vec<Uuid>>, Option<i64>), Reply> {
    let WatchFires { ids, at_utc } = ask(body)?;
    if at_utc.is_some() && ids.as_ref().is_none_or(|ids| ids.len() != 1) {
        return Err(bad_ask("at_utc names a fire of one id"));
    }
    Ok((ids, at_utc))
}
