//! A Desk's custom indicator definitions: versioned `name@N`, immutable once
//! held. A bare `name` follows the latest version, `name@N` pins. Held under
//! `Some(desk)`; `None` holds the scripts plugins register, one version each.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use taji_chart_objects::DeskId;
use taji_indicators::manifest::Manifest;

#[derive(Debug, Clone)]
pub struct Version {
    pub name: String,
    pub n: u32,
    pub source: Arc<str>,
    pub test: Option<Arc<str>>,
    pub manifest: Manifest,
}

impl Version {
    #[must_use]
    pub fn definition(&self) -> String {
        format!("{}@{}", self.name, self.n)
    }

    /// Its name as a binding keys it: a Desk custom's `name@N`, a plugin's
    /// script's (`desk` `None`) its bare `name`.
    #[must_use]
    pub fn named(&self, desk: Option<DeskId>) -> String {
        match desk {
            Some(_) => self.definition(),
            None => self.name.clone(),
        }
    }
}

/// Each desk's custom indicator versions, by name; `None` the plugins'.
type ByDesk = HashMap<Option<DeskId>, HashMap<String, Vec<Arc<Version>>>>;

#[derive(Debug, Default)]
pub struct Customs(RwLock<ByDesk>);

impl Customs {
    /// `name` is the latest version; `name@N` exactly N, `@+1` and
    /// non-numeric `None`.
    #[must_use]
    pub fn resolve(&self, desk: Option<DeskId>, definition: &str) -> Option<Arc<Version>> {
        let Some((name, n)) = definition.split_once('@') else {
            return self.latest(desk, definition);
        };
        let n = (!n.starts_with('+'))
            .then(|| n.parse::<u32>().ok())
            .flatten()?;
        let held = self.read();
        let versions = held.get(&desk)?.get(name)?;
        versions
            .binary_search_by_key(&n, |v| v.n)
            .ok()
            .map(|i| versions[i].clone())
    }

    #[must_use]
    pub fn latest(&self, desk: Option<DeskId>, name: &str) -> Option<Arc<Version>> {
        self.read().get(&desk)?.get(name)?.last().cloned()
    }

    /// Every name the Desk holds at its latest version, sorted by name.
    #[must_use]
    pub fn latest_all(&self, desk: Option<DeskId>) -> Vec<Arc<Version>> {
        let mut latest: Vec<_> = self
            .read()
            .get(&desk)
            .into_iter()
            .flat_map(|names| {
                names
                    .values()
                    .filter_map(|versions| versions.last().cloned())
            })
            .collect();
        latest.sort_by(|a, b| a.name.cmp(&b.name));
        latest
    }

    /// Kept sorted by `n`; an `n` already held answers the held version.
    pub fn insert(&self, desk: Option<DeskId>, version: Version) -> Arc<Version> {
        let mut held = self
            .0
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let versions = held
            .entry(desk)
            .or_default()
            .entry(version.name.clone())
            .or_default();
        match versions.binary_search_by_key(&version.n, |v| v.n) {
            Ok(i) => versions[i].clone(),
            Err(i) => {
                let version = Arc::new(version);
                versions.insert(i, version.clone());
                version
            }
        }
    }

    /// Every version `desk` held, which it holds no more.
    pub fn remove(&self, desk: Option<DeskId>) -> Vec<Arc<Version>> {
        self.0
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&desk)
            .into_iter()
            .flat_map(HashMap::into_values)
            .flatten()
            .collect()
    }

    /// Some Desk holds a version of `source`.
    #[must_use]
    pub fn holds(&self, source: &str) -> bool {
        self.read()
            .values()
            .flat_map(HashMap::values)
            .flatten()
            .any(|v| &*v.source == source)
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, ByDesk> {
        self.0
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(name: &str, n: u32, source: &str) -> Version {
        Version {
            name: name.into(),
            n,
            source: source.into(),
            test: None,
            manifest: serde_json::from_str(
                r#"{"name":"X","pane":"own","inputs":[],"plots":[["v",{"kind":"line"}]]}"#,
            )
            .unwrap(),
        }
    }

    #[test]
    fn a_bare_name_is_the_latest_and_at_n_pins() {
        let (c, d) = (Customs::default(), Some(DeskId::new()));
        c.insert(d, version("foo", 2, "two"));
        c.insert(d, version("foo", 1, "one"));
        c.insert(d, version("foo", 3, "three"));
        assert_eq!(&*c.resolve(d, "foo").unwrap().source, "three");
        assert_eq!(&*c.latest(d, "foo").unwrap().source, "three");
        assert_eq!(&*c.resolve(d, "foo@1").unwrap().source, "one");
        assert_eq!(c.resolve(d, "foo@2").unwrap().definition(), "foo@2");
        for none in [
            "foo@4", "foo@0", "foo@+1", "foo@x", "foo@", "foo@1@1", "bar", "@1", "",
        ] {
            assert!(c.resolve(d, none).is_none(), "{none}");
        }
    }

    #[test]
    fn a_removed_desk_holds_nothing_and_another_keeps_its_sources() {
        let (c, d, e) = (Customs::default(), Some(DeskId::new()), Some(DeskId::new()));
        c.insert(d, version("foo", 1, "shared"));
        c.insert(d, version("bar", 1, "own"));
        c.insert(e, version("baz", 1, "shared"));
        let mut gone: Vec<_> = c.remove(d).iter().map(|v| v.definition()).collect();
        gone.sort();
        assert_eq!(gone, ["bar@1", "foo@1"]);
        assert!(c.latest_all(d).is_empty() && c.remove(d).is_empty());
        assert!(c.holds("shared") && !c.holds("own"));
    }

    #[test]
    fn inserts_out_of_order_stay_sorted() {
        let (c, d) = (Customs::default(), Some(DeskId::new()));
        for n in [3, 1, 2] {
            c.insert(d, version("foo", n, "s"));
        }
        let held = c.read();
        let ns: Vec<_> = held[&d]["foo"].iter().map(|v| v.n).collect();
        assert_eq!(ns, [1, 2, 3]);
    }

    #[test]
    fn a_duplicate_n_answers_the_held_version() {
        let (c, d) = (Customs::default(), Some(DeskId::new()));
        let first = c.insert(d, version("foo", 1, "first"));
        let again = c.insert(d, version("foo", 1, "second"));
        assert!(Arc::ptr_eq(&first, &again));
        assert_eq!(&*c.resolve(d, "foo@1").unwrap().source, "first");
    }

    #[test]
    fn latest_all_is_each_names_latest_sorted_by_name() {
        let (c, d) = (Customs::default(), Some(DeskId::new()));
        for (name, n) in [("zed", 1), ("foo", 2), ("foo", 1), ("bar", 1)] {
            c.insert(d, version(name, n, "s"));
        }
        c.insert(Some(DeskId::new()), version("other", 1, "s"));
        let held: Vec<_> = c.latest_all(d).iter().map(|v| v.definition()).collect();
        assert_eq!(held, ["bar@1", "foo@2", "zed@1"]);
        assert!(c.latest_all(Some(DeskId::new())).is_empty());
    }

    #[test]
    fn desks_are_isolated() {
        let c = Customs::default();
        let (a, b) = (Some(DeskId::new()), Some(DeskId::new()));
        c.insert(a, version("foo", 1, "a"));
        c.insert(b, version("foo", 1, "b"));
        assert_eq!(&*c.resolve(a, "foo@1").unwrap().source, "a");
        assert_eq!(&*c.resolve(b, "foo").unwrap().source, "b");
        assert!(c.resolve(Some(DeskId::new()), "foo").is_none());
    }
}
