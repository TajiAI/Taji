//! The part of `taji-plugin.toml` [`serve`](crate::serve) holds a plugin's
//! registrations to; every other key is ignored.

use serde::Deserialize;

#[derive(Deserialize)]
pub(crate) struct Manifest {
    pub id: String,
    pub version: String,
    #[serde(default)]
    kernel: Kernel,
    #[serde(default)]
    sources: Vec<Source>,
    #[serde(default)]
    pub products: Vec<ProductRow>,
}

#[derive(Default, Deserialize)]
struct Kernel {
    #[serde(default)]
    verbs: Vec<Verb>,
    #[serde(default)]
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
struct Verb {
    route: String,
}

#[derive(Deserialize)]
struct Node {
    path: String,
}

#[derive(Deserialize)]
struct Source {
    #[serde(default)]
    reads: Vec<Read>,
}

#[derive(Deserialize)]
struct Read {
    /// A product or a list of them: the kernel expands a list to a read each.
    product: OneOrMany,
    span: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum OneOrMany {
    One(String),
    Many(Vec<String>),
}

impl OneOrMany {
    fn iter(&self) -> impl Iterator<Item = &String> {
        match self {
            Self::One(one) => std::slice::from_ref(one).iter(),
            Self::Many(many) => many.iter(),
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct ProductRow {
    pub name: String,
    pub shape: Option<String>,
    #[serde(default)]
    pub columns: Vec<Column>,
    #[serde(default)]
    pub words: Vec<Word>,
}

#[derive(Deserialize)]
pub(crate) struct Column {
    pub name: String,
    pub r#type: ColumnType,
    #[serde(default)]
    pub nullable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ColumnType {
    String,
    Int,
    Float,
    Decimal,
    Bool,
    Date,
    #[serde(rename = "list<float>")]
    ListFloat,
    #[serde(rename = "list<decimal>")]
    ListDecimal,
    #[serde(rename = "list<int>")]
    ListInt,
}

#[derive(Deserialize)]
pub(crate) struct Word {
    pub name: String,
    pub r#type: WordType,
    pub default: serde_json::Value,
    pub min: Option<serde_json::Number>,
    pub max: Option<serde_json::Number>,
    pub values: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum WordType {
    Int,
    Float,
    Bool,
    String,
}

/// What a plugin registered on its `Plugin`.
pub(crate) struct Registered<'a> {
    pub verbs: Vec<&'a str>,
    pub nodes: Vec<&'a str>,
    pub pulls: Vec<&'a str>,
    /// Each product's name, and whether it has `history` and `live`.
    pub products: Vec<(&'a str, bool, bool)>,
}

impl Manifest {
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        toml::from_str(text).map_err(|e| format!("taji-plugin.toml does not parse: {e}"))
    }

    /// `Err` names the first disagreement between `r` and the manifest, and its fix.
    pub(crate) fn agrees(&self, r: &Registered) -> Result<(), String> {
        for route in &r.verbs {
            if !self.kernel.verbs.iter().any(|v| v.route == *route) {
                return Err(format!(
                    "verb `{route}` is registered but no [[kernel.verbs]] row declares it: add the row or drop the verb"
                ));
            }
        }
        for v in &self.kernel.verbs {
            if !r.verbs.contains(&v.route.as_str()) {
                return Err(format!(
                    "[[kernel.verbs]] declares `{}` but no verb is registered for it: register it with `verb` or drop the row",
                    v.route
                ));
            }
        }
        for path in &r.nodes {
            if path.contains('{') {
                return Err(format!(
                    "node `{path}` holds `{{`, so each read is pulled: register it with `pull`"
                ));
            }
            if !self.kernel.nodes.iter().any(|n| n.path == *path) {
                return Err(format!(
                    "node `{path}` is registered but no [[kernel.nodes]] row declares it: add the row or drop the node"
                ));
            }
        }
        for path in &r.pulls {
            if !path.contains('{') {
                return Err(format!(
                    "pull `{path}` holds no `{{`, so the kernel never pulls it: register it with `node`"
                ));
            }
            if !self.kernel.nodes.iter().any(|n| n.path == *path) {
                return Err(format!(
                    "pull `{path}` is registered but no [[kernel.nodes]] row declares it: add the row or drop the pull"
                ));
            }
        }
        for n in &self.kernel.nodes {
            let path = n.path.as_str();
            if path.contains('{') && !r.pulls.contains(&path) {
                return Err(format!(
                    "[[kernel.nodes]] declares `{path}`, a path holding `{{`, but no pull is registered for it: register it with `pull` or drop the row"
                ));
            }
            if !path.contains('{') && !r.nodes.contains(&path) {
                return Err(format!(
                    "[[kernel.nodes]] declares `{path}` but no node is registered for it: register it with `node` or drop the row"
                ));
            }
        }
        for span in ["history", "live"] {
            for (name, history, live) in &r.products {
                let has = if span == "history" { *history } else { *live };
                if has && !self.reads(name, span) {
                    return Err(format!(
                        "product `{name}` has `{span}` but no [[sources]] read of `{}.{name}` at `{span}`: add the read or drop `{span}`",
                        self.id
                    ));
                }
            }
            for read in self.sources.iter().flat_map(|s| &s.reads) {
                for product in read.product.iter() {
                    let Some(name) = product
                        .strip_prefix(&self.id)
                        .and_then(|p| p.strip_prefix('.'))
                    else {
                        continue;
                    };
                    let has = r.products.iter().any(|(n, history, live)| {
                        *n == name && if span == "history" { *history } else { *live }
                    });
                    if read.span == span && !has {
                        return Err(format!(
                            "a [[sources]] read of `{product}` at `{span}` has no `{span}` registered: register it on `product` or drop the read",
                        ));
                    }
                }
            }
        }
        for p in &self.products {
            if p.shape.is_some() && !r.products.iter().any(|(n, ..)| *n == p.name) {
                return Err(format!(
                    "[[products]] `{}` has a `shape` but is never registered: register it with `product` or drop the row",
                    p.name
                ));
            }
        }
        Ok(())
    }

    fn reads(&self, name: &str, span: &str) -> bool {
        let product = format!("{}.{name}", self.id);
        self.sources
            .iter()
            .flat_map(|s| &s.reads)
            .any(|r| r.span == span && r.product.iter().any(|p| *p == product))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_row_may_list_its_products() {
        let m = Manifest::parse(
            r#"
id = "toy"
version = "0.1.0"
[[sources]]
id = "toy"
reads = [{ class = ["equity", "crypto"], product = ["toy.a", "toy.b"], span = "live", delay_s = 0 }]
"#,
        )
        .unwrap();
        let registered = |names: &[&'static str]| Registered {
            verbs: vec![],
            nodes: vec![],
            pulls: vec![],
            products: names.iter().map(|n| (*n, false, true)).collect(),
        };
        assert_eq!(m.agrees(&registered(&["a", "b"])), Ok(()));
        assert!(
            m.agrees(&registered(&["a", "b", "c"]))
                .unwrap_err()
                .contains("`c` has `live`")
        );
        assert!(
            m.agrees(&registered(&["a"]))
                .unwrap_err()
                .contains("`toy.b` at `live`")
        );
    }
}
