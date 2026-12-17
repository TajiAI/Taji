//! What plugins push into the kernel's reads ([`taji_plugin::Frame`]'s
//! `Field`, `Search`, `Busy` and `Cleared`), by the registry slot that pushed
//! it: kept until the plugin clears it or its slot is vacated, a Desk's until
//! the Desk is deleted. The registry checks each push before it lands here.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

/// Every plugin's pushed state, behind the registry's one lock.
#[derive(Default)]
pub(super) struct Said {
    by: BTreeMap<usize, Pushed>,
    /// Each (slot, refusal) already logged, so a plugin repeating a dropped
    /// push logs it once.
    logged: BTreeSet<(usize, &'static str)>,
    /// Whether a vacated slot took busy items with it since the loop last
    /// asked ([`Said::vacated_busy`]).
    vacated_busy: bool,
}

/// What one plugin pushed.
#[derive(Default)]
struct Pushed {
    /// By node, then key.
    fields: BTreeMap<String, BTreeMap<String, Value>>,
    /// By Desk id: its texts, and what its ranked row shows.
    search: BTreeMap<String, (Vec<String>, Option<String>)>,
    busy: Vec<String>,
}

impl Said {
    /// `plugin`'s `key` on `node` set to `value`, `Value::Null` removing it.
    pub(super) fn field(&mut self, plugin: usize, node: &str, key: &str, value: Value) {
        let fields = &mut self.by.entry(plugin).or_default().fields;
        if !value.is_null() {
            (fields.entry(node.to_string()).or_default()).insert(key.to_string(), value);
        } else if let Some(keys) = fields.get_mut(node) {
            keys.remove(key);
            if keys.is_empty() {
                fields.remove(node);
            }
        }
    }

    /// `plugin`'s search of `desk` replaced; no texts and no `found` remove it.
    pub(super) fn search(
        &mut self,
        plugin: usize,
        desk: &str,
        texts: Vec<String>,
        found: Option<String>,
    ) {
        let search = &mut self.by.entry(plugin).or_default().search;
        if texts.is_empty() && found.is_none() {
            search.remove(desk);
        } else {
            search.insert(desk.to_string(), (texts, found));
        }
    }

    /// `plugin`'s busy items replaced. Whether they moved.
    pub(super) fn busy(&mut self, plugin: usize, items: Vec<String>) -> bool {
        let busy = &mut self.by.entry(plugin).or_default().busy;
        let moved = *busy != items;
        *busy = items;
        moved
    }

    /// Everything `plugin` pushed, dropped. Whether busy items were.
    pub(super) fn clear(&mut self, plugin: usize) -> bool {
        (self.by.remove(&plugin)).is_some_and(|pushed| !pushed.busy.is_empty())
    }

    /// `plugin`'s slot vacated: what it pushed and what it logged, dropped.
    pub(super) fn vacate(&mut self, plugin: usize) {
        self.logged.retain(|(slot, _)| *slot != plugin);
        self.vacated_busy |= self.clear(plugin);
    }

    /// Whether a slot vacated since the last ask took busy items with it.
    pub(super) fn vacated_busy(&mut self) -> bool {
        std::mem::take(&mut self.vacated_busy)
    }

    /// Every plugin's fields on, and search of, the deleted Desk `desk`, dropped.
    pub(super) fn deleted(&mut self, desk: &str) {
        let node = format!("desk/{desk}");
        let under = format!("{node}/");
        for pushed in self.by.values_mut() {
            pushed.search.remove(desk);
            (pushed.fields).retain(|at, _| *at != node && !at.starts_with(&under));
        }
    }

    /// `plugin`'s `key` on `node`.
    pub(super) fn value(&self, plugin: usize, node: &str, key: &str) -> Option<&Value> {
        self.by.get(&plugin)?.fields.get(node)?.get(key)
    }

    /// Each plugin's search of `desk`, in slot order.
    pub(super) fn searched<'s>(
        &'s self,
        desk: &'s str,
    ) -> impl Iterator<Item = (usize, &'s [String], Option<&'s str>)> + 's {
        (self.by.iter()).filter_map(move |(plugin, pushed)| {
            let (texts, found) = pushed.search.get(desk)?;
            Some((*plugin, texts.as_slice(), found.as_deref()))
        })
    }

    /// Each plugin's busy items, in slot order.
    pub(super) fn busy_items(&self) -> impl Iterator<Item = (usize, &[String])> {
        (self.by.iter()).map(|(plugin, pushed)| (*plugin, pushed.busy.as_slice()))
    }

    /// Whether `plugin`'s refusal `what` is new, then noted.
    pub(super) fn first(&mut self, plugin: usize, what: &'static str) -> bool {
        self.logged.insert((plugin, what))
    }
}
