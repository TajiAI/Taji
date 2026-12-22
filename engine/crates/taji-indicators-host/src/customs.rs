//! A Desk's custom indicator definitions: versioned `name@N`, immutable once
//! held. A bare `name` follows the seated version (the latest unless moved),
//! `name@N` pins. Held under `Some(desk)`; `None` holds the scripts plugins
//! register, one version each.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use taji_chart_objects::DeskId;
use taji_indicators::manifest::Manifest;

#[derive(Debug, Clone)]
pub struct Version {
    pub name: String,
    pub n: u32,
    pub source: Arc<str>,
    /// `None`: a stored version held uncompiled: one that no longer
    /// compiles, so each use faults `compile` at its line, or one in `held`.
    pub manifest: Option<Manifest>,
    /// The `compile` sentence of a version held without compiling: an
    /// AssemblyScript one, which no use compiles.
    pub held: Option<String>,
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

#[derive(Debug, Default)]
struct Held {
    versions: Vec<Arc<Version>>,
    seated: Option<u32>,
}

impl Held {
    fn latest(&self) -> Option<Arc<Version>> {
        self.versions.last().cloned()
    }

    fn at(&self, n: u32) -> Option<Arc<Version>> {
        self.versions
            .binary_search_by_key(&n, |v| v.n)
            .ok()
            .map(|i| self.versions[i].clone())
    }

    fn current(&self) -> Option<Arc<Version>> {
        self.seated
            .and_then(|n| self.at(n))
            .or_else(|| self.latest())
    }
}

/// Each desk's custom indicator versions, by name; `None` the plugins'.
type ByDesk = HashMap<Option<DeskId>, HashMap<String, Held>>;

#[derive(Debug, Default)]
pub struct Customs(RwLock<ByDesk>);

impl Customs {
    /// `name` is the current (seated, else latest) version; `name@N` exactly N
    /// as [`Version::definition`] writes it: `@01`, `@+1` and non-numeric `None`.
    #[must_use]
    pub fn resolve(&self, desk: Option<DeskId>, definition: &str) -> Option<Arc<Version>> {
        let Some((name, n)) = definition.split_once('@') else {
            return self.current(desk, definition);
        };
        let at = n.parse::<u32>().ok().filter(|at| at.to_string() == n)?;
        self.read().get(&desk)?.get(name)?.at(at)
    }

    /// The versions of `name` the Desk holds, oldest first; none where it
    /// holds no such name.
    #[must_use]
    pub fn versions(&self, desk: Option<DeskId>, name: &str) -> Vec<u32> {
        (self.read().get(&desk))
            .and_then(|names| names.get(name))
            .map(|held| held.versions.iter().map(|v| v.n).collect())
            .unwrap_or_default()
    }

    #[must_use]
    pub fn latest(&self, desk: Option<DeskId>, name: &str) -> Option<Arc<Version>> {
        self.read().get(&desk)?.get(name)?.latest()
    }

    /// The seated version, else the latest.
    #[must_use]
    pub fn current(&self, desk: Option<DeskId>, name: &str) -> Option<Arc<Version>> {
        self.read().get(&desk)?.get(name)?.current()
    }

    /// Every name the Desk holds at its current version, sorted by name.
    #[must_use]
    pub fn current_all(&self, desk: Option<DeskId>) -> Vec<Arc<Version>> {
        let mut current: Vec<_> = self
            .read()
            .get(&desk)
            .into_iter()
            .flat_map(|names| names.values().filter_map(Held::current))
            .collect();
        current.sort_by(|a, b| a.name.cmp(&b.name));
        current
    }

    /// Move `name`'s seated pointer to `n`, or clear it (`None`).
    /// False if `name` is not held or `n` is not a held version.
    pub fn seat(&self, desk: Option<DeskId>, name: &str, n: Option<u32>) -> bool {
        let mut held = self
            .0
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(entry) = held.get_mut(&desk).and_then(|names| names.get_mut(name)) else {
            return false;
        };
        if let Some(n) = n
            && entry.versions.binary_search_by_key(&n, |v| v.n).is_err()
        {
            return false;
        }
        entry.seated = n;
        true
    }

    /// Kept sorted by `n`; an `n` already held answers the held version.
    pub fn insert(&self, desk: Option<DeskId>, version: Version) -> Arc<Version> {
        let mut held = self
            .0
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let versions = &mut held
            .entry(desk)
            .or_default()
            .entry(version.name.clone())
            .or_default()
            .versions;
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
            .flat_map(|h| h.versions)
            .collect()
    }

    /// Some Desk holds a version of `source`.
    #[must_use]
    pub fn holds(&self, source: &str) -> bool {
        self.read()
            .values()
            .flat_map(HashMap::values)
            .flat_map(|h| h.versions.iter())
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
            manifest: Some(
                serde_json::from_str(
                    r#"{"name":"X","pane":"own","inputs":[],"plots":[["v",{"kind":"line"}]]}"#,
                )
                .unwrap(),
            ),
            held: None,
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
            "foo@4", "foo@0", "foo@01", "foo@+1", "foo@x", "foo@", "foo@1@1", "bar", "@1", "",
        ] {
            assert!(c.resolve(d, none).is_none(), "{none}");
        }
    }

    #[test]
    fn a_removed_desk_holds_nothing_and_another_keeps_its_sources() {
        let (c, d, e) = (Customs::default(), Some(DeskId::new()), Some(DeskId::new()));
        c.insert(d, version("foo", 1, "shared"));
        c.insert(d, version("foo", 2, "shared"));
        assert!(c.seat(d, "foo", Some(1)));
        c.insert(d, version("bar", 1, "own"));
        c.insert(e, version("baz", 1, "shared"));
        let mut gone: Vec<_> = c.remove(d).iter().map(|v| v.definition()).collect();
        gone.sort();
        assert_eq!(gone, ["bar@1", "foo@1", "foo@2"]);
        assert!(c.current_all(d).is_empty() && c.remove(d).is_empty());
        assert!(c.holds("shared") && !c.holds("own"));
        c.insert(d, version("foo", 1, "shared"));
        c.insert(d, version("foo", 2, "shared"));
        assert_eq!(c.current(d, "foo").unwrap().n, 2);
    }

    #[test]
    fn inserts_out_of_order_stay_sorted() {
        let (c, d) = (Customs::default(), Some(DeskId::new()));
        for n in [3, 1, 2] {
            c.insert(d, version("foo", n, "s"));
        }
        let held = c.read();
        let ns: Vec<_> = held[&d]["foo"].versions.iter().map(|v| v.n).collect();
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
    fn current_all_is_each_names_current_sorted_by_name() {
        let (c, d) = (Customs::default(), Some(DeskId::new()));
        for (name, n) in [("zed", 1), ("foo", 2), ("foo", 1), ("bar", 1)] {
            c.insert(d, version(name, n, "s"));
        }
        c.insert(Some(DeskId::new()), version("other", 1, "s"));
        let held: Vec<_> = c.current_all(d).iter().map(|v| v.definition()).collect();
        assert_eq!(held, ["bar@1", "foo@2", "zed@1"]);
        assert!(c.seat(d, "foo", Some(1)));
        let held: Vec<_> = c.current_all(d).iter().map(|v| v.definition()).collect();
        assert_eq!(held, ["bar@1", "foo@1", "zed@1"]);
        assert!(c.current_all(Some(DeskId::new())).is_empty());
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

    #[test]
    fn a_bare_name_resolves_to_the_seated_version_and_name_at_n_still_pins() {
        let (c, d) = (Customs::default(), Some(DeskId::new()));
        c.insert(d, version("foo", 1, "one"));
        c.insert(d, version("foo", 2, "two"));
        c.insert(d, version("foo", 3, "three"));
        assert_eq!(c.current(d, "foo").unwrap().n, 3);
        assert!(c.seat(d, "foo", Some(1)));
        assert_eq!(&*c.resolve(d, "foo").unwrap().source, "one");
        assert_eq!(&*c.current(d, "foo").unwrap().source, "one");
        assert_eq!(&*c.latest(d, "foo").unwrap().source, "three");
        assert_eq!(&*c.resolve(d, "foo@2").unwrap().source, "two");
        assert_eq!(&*c.resolve(d, "foo@3").unwrap().source, "three");
        let all: Vec<_> = c.current_all(d).iter().map(|v| v.definition()).collect();
        assert_eq!(all, ["foo@1"]);
        assert!(c.seat(d, "foo", None));
        assert_eq!(&*c.resolve(d, "foo").unwrap().source, "three");
        assert_eq!(&*c.current(d, "foo").unwrap().source, "three");
    }

    #[test]
    fn seat_refuses_a_version_not_held() {
        let (c, d) = (Customs::default(), Some(DeskId::new()));
        c.insert(d, version("foo", 1, "one"));
        c.insert(d, version("foo", 2, "two"));
        assert!(!c.seat(d, "foo", Some(3)));
        assert!(!c.seat(d, "foo", Some(0)));
        assert!(!c.seat(d, "bar", Some(1)));
        assert!(!c.seat(d, "bar", None));
        assert!(!c.seat(Some(DeskId::new()), "foo", Some(1)));
        assert!(c.seat(d, "foo", Some(1)));
        assert!(!c.seat(d, "foo", Some(99)));
        assert_eq!(c.current(d, "foo").unwrap().n, 1);
    }
}
