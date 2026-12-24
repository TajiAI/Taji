//! Taji's forkable panes (M12): a core pane kind whose drawing the kernel
//! embeds as a written plugin's source, so `write {from: "<kind>"}` starts a
//! new id from it ([`files_for`]), the token `__ID__` in each file filled with
//! that id. Its version is content ([`version`]), so a fork's `from`
//! (`<kind>@<version>`) marks it diverged only when the embedded files moved.
//! A core kind with no embedded source is refused ([`refusal`]): one holding a
//! trade action never forks, so no copy can reopen the order path (O4). The
//! chain's fork is every mode of the option pane, from the files the window's
//! pane runs (they import only what a pane may) under a container of its own,
//! `fork.tsx`; its Bid and Ask stage in Taji's ticket, and it never sends: the
//! pane holds no trade action of its own, the person sends from Taji's ticket.

use crate::wire::{Code, Reply};

use super::{File, Files, MANIFEST};

/// One forkable pane: its core kind's word, its title, and its source as a
/// written plugin's files, `__ID__` standing for the fork's id.
pub struct Builtin {
    pub id: &'static str,
    pub title: &'static str,
    pub files: &'static [(&'static str, &'static str)],
}

/// The token a built-in's files hold where the fork's id goes; never a written id.
const ID: &str = "__ID__";

/// Every forkable pane.
pub const BUILTINS: [Builtin; 1] = [Builtin {
    id: "chain",
    title: "Option chain",
    files: &[
        (
            MANIFEST,
            include_str!("../../../../../plugins/options/ui/fork.toml"),
        ),
        (
            "ui/plugin.tsx",
            include_str!("../../../../../plugins/options/ui/fork.tsx"),
        ),
        (
            "ui/chain.tsx",
            include_str!("../../../../../plugins/options/ui/chain.tsx"),
        ),
        (
            "ui/model.ts",
            include_str!("../../../../../plugins/options/ui/model.ts"),
        ),
        (
            "ui/strip.tsx",
            include_str!("../../../../../plugins/options/ui/strip.tsx"),
        ),
        (
            "ui/chain.css",
            include_str!("../../../../../plugins/options/ui/chain.css"),
        ),
        (
            "ui/Builder.tsx",
            include_str!("../../../../../plugins/options/ui/Builder.tsx"),
        ),
        (
            "ui/BuilderChart.tsx",
            include_str!("../../../../../plugins/options/ui/BuilderChart.tsx"),
        ),
        (
            "ui/BuilderDialogs.tsx",
            include_str!("../../../../../plugins/options/ui/BuilderDialogs.tsx"),
        ),
        (
            "ui/BuilderEditor.tsx",
            include_str!("../../../../../plugins/options/ui/BuilderEditor.tsx"),
        ),
        (
            "ui/BuilderPresets.tsx",
            include_str!("../../../../../plugins/options/ui/BuilderPresets.tsx"),
        ),
        (
            "ui/door.ts",
            include_str!("../../../../../plugins/options/ui/door.ts"),
        ),
        (
            "ui/draft.ts",
            include_str!("../../../../../plugins/options/ui/draft.ts"),
        ),
        (
            "ui/legs.ts",
            include_str!("../../../../../plugins/options/ui/legs.ts"),
        ),
        (
            "ui/Filters.tsx",
            include_str!("../../../../../plugins/options/ui/Filters.tsx"),
        ),
        (
            "ui/FinderDetails.tsx",
            include_str!("../../../../../plugins/options/ui/FinderDetails.tsx"),
        ),
        (
            "ui/FinderInputs.tsx",
            include_str!("../../../../../plugins/options/ui/FinderInputs.tsx"),
        ),
        (
            "ui/FinderMode.tsx",
            include_str!("../../../../../plugins/options/ui/FinderMode.tsx"),
        ),
        (
            "ui/parts.tsx",
            include_str!("../../../../../plugins/options/ui/parts.tsx"),
        ),
        (
            "ui/surface.ts",
            include_str!("../../../../../plugins/options/ui/surface.ts"),
        ),
        (
            "ui/Volatility.tsx",
            include_str!("../../../../../plugins/options/ui/Volatility.tsx"),
        ),
        (
            "ui/Volume.tsx",
            include_str!("../../../../../plugins/options/ui/Volume.tsx"),
        ),
        (
            "ui/finder.css",
            include_str!("../../../../../plugins/options/ui/finder.css"),
        ),
        (
            "ui/options.css",
            include_str!("../../../../../plugins/options/ui/options.css"),
        ),
        (
            "ui/strategy.css",
            include_str!("../../../../../plugins/options/ui/strategy.css"),
        ),
        (
            "ui/surface.css",
            include_str!("../../../../../plugins/options/ui/surface.css"),
        ),
    ],
}];

/// The core pane kinds holding a trade action, as `kind` spells them.
const TRADES: [&str; 4] = ["ticket", "book", "ladder", "chart"];

/// The forkable pane `id` names; `None` for any other.
#[must_use]
pub fn builtin(id: &str) -> Option<&'static Builtin> {
    BUILTINS.iter().find(|b| b.id == id)
}

/// `b`'s version: the first 12 hex of [`Files::sha256`] over its files as
/// embedded, before an id fills them.
#[must_use]
pub fn version(b: &Builtin) -> String {
    let files = (b.files.iter())
        .map(|(path, text)| ((*path).to_string(), (*text).to_string()))
        .collect();
    Files(files).sha256()[..12].to_string()
}

/// `b`'s files for a fork to `id`: each `__ID__` filled with `id`.
#[must_use]
pub fn files_for(b: &Builtin, id: &str) -> Vec<File> {
    (b.files.iter())
        .map(|(path, text)| File {
            path: (*path).to_string(),
            text: text.replace(ID, id),
        })
        .collect()
}

/// 403 `not_forkable` for a core pane kind with no embedded source; `None`
/// for any other word.
#[must_use]
pub fn refusal(kind: &str) -> Option<Reply> {
    let core = (crate::catalog::CORE_PANES.iter()).any(|k| crate::stock_panes::word(k) == kind);
    if !core || builtin(kind).is_some() {
        return None;
    }
    let why = if TRADES.contains(&kind) {
        let extend = if kind == "chart" {
            " Extend the chart with an indicator or a layer."
        } else {
            ""
        };
        format!(
            "`{kind}` holds trade actions: such a pane is never forked, so no copy can reopen the order path.{extend}"
        )
    } else {
        let forkable: Vec<String> = BUILTINS.iter().map(|b| format!("`{}`", b.id)).collect();
        format!(
            "`{kind}` cannot be forked yet. Forkable: {}.",
            forkable.join(", ")
        )
    };
    Some(Reply::refusal(Code::NotForkable, why))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::written::{MAX_BYTES, MAX_FILES};

    fn chain() -> &'static Builtin {
        builtin("chain").expect("the chain forks")
    }

    #[test]
    fn the_trade_kinds_and_the_forkable_ids_are_core_pane_kinds_and_disjoint() {
        let core: BTreeSet<String> = (crate::catalog::CORE_PANES.iter())
            .map(crate::stock_panes::word)
            .collect();
        for kind in TRADES.iter().copied().chain(BUILTINS.iter().map(|b| b.id)) {
            assert!(core.contains(kind), "{kind} is a core pane kind");
        }
        for b in &BUILTINS {
            assert!(!TRADES.contains(&b.id), "{} holds no trade action", b.id);
            let kind = (crate::catalog::CORE_PANES.iter())
                .find(|k| crate::stock_panes::word(k) == b.id)
                .unwrap();
            assert_eq!(b.title, crate::catalog::core_pane(kind).unwrap().title);
        }
    }

    #[test]
    fn a_fork_of_a_trade_kind_or_another_core_kind_is_403_not_forkable() {
        let said = |kind: &str| {
            let reply = refusal(kind).expect("refused");
            assert_eq!(reply.status, 403, "{kind}");
            let body: serde_json::Value = serde_json::from_slice(&reply.body).unwrap();
            assert_eq!(body["error"], "not_forkable", "{kind}");
            reply.reason()
        };
        for kind in ["ticket", "book", "ladder"] {
            assert_eq!(
                said(kind),
                format!(
                    "`{kind}` holds trade actions: such a pane is never forked, so no copy can reopen the order path."
                )
            );
        }
        assert_eq!(
            said("chart"),
            "`chart` holds trade actions: such a pane is never forked, so no copy can reopen the order path. Extend the chart with an indicator or a layer."
        );
        assert_eq!(
            said("watchlist"),
            "`watchlist` cannot be forked yet. Forkable: `chain`."
        );
        assert!(refusal("chain").is_none());
        assert!(refusal("mine").is_none());
    }

    /// A built-in's files are its embedded ones with the id filled in: filled
    /// with the token they digest to its version, 12 hex, and with an id they
    /// name it alone and leave half a write's bounds for edits.
    #[test]
    fn a_built_ins_files_are_its_version_filled_with_the_id_and_leave_room_for_edits() {
        let v = version(chain());
        assert_eq!(v.len(), 12);
        assert!(v.bytes().all(|b| b.is_ascii_hexdigit()), "{v}");
        let mut files: Vec<File> = files_for(chain(), ID);
        assert_eq!(
            Files::parse(files.clone()).unwrap().sha256()[..12],
            v,
            "filled with the token, the files are as embedded"
        );
        files[0].text.push(' ');
        assert_ne!(Files::parse(files).unwrap().sha256()[..12], v);

        let files = files_for(chain(), "mine");
        let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
        let mut expected = vec![MANIFEST.to_string(), "ui/plugin.tsx".to_string()];
        expected.extend(
            [
                "chain.tsx",
                "model.ts",
                "strip.tsx",
                "chain.css",
                "Builder.tsx",
                "BuilderChart.tsx",
                "BuilderDialogs.tsx",
                "BuilderEditor.tsx",
                "BuilderPresets.tsx",
                "door.ts",
                "draft.ts",
                "legs.ts",
                "Filters.tsx",
                "FinderDetails.tsx",
                "FinderInputs.tsx",
                "FinderMode.tsx",
                "parts.tsx",
                "surface.ts",
                "Volatility.tsx",
                "Volume.tsx",
                "finder.css",
                "options.css",
                "strategy.css",
                "surface.css",
            ]
            .map(|name| format!("ui/{name}")),
        );
        assert_eq!(paths, expected);
        assert!(files.iter().all(|f| !f.text.contains(ID)));
        assert!(files[0].text.contains("id = \"mine\""), "{}", files[0].text);
        assert!(files[0].text.contains("kind = \"mine.chain\""));
        assert!(files[1].text.contains("const ID = \"mine\";"));
        assert!(
            files[0].text.contains("trades = true"),
            "the fork's panes stage in the ticket"
        );
        let bytes: usize = chain().files.iter().map(|(_, t)| t.len()).sum();
        assert!(chain().files.len() <= MAX_FILES / 2, "files");
        assert!(bytes <= MAX_BYTES / 2, "{bytes} bytes");
    }

    /// Each specifier a statement opening a line with `import` names: `from "<x>"`, or `import "<x>"`.
    fn imports(text: &str) -> Vec<String> {
        let starts = (text.match_indices("\nimport ").map(|(at, _)| at + 1))
            .chain(text.starts_with("import ").then_some(0));
        starts
            .map(|at| {
                let statement = &text[at..at + text[at..].find(';').expect("a statement ends")];
                let quoted = statement
                    .rfind(" from ")
                    .map_or(statement, |f| &statement[f..]);
                let tail = &quoted[quoted.find('"').expect("a specifier") + 1..];
                tail[..tail.find('"').unwrap()].to_string()
            })
            .collect()
    }

    #[test]
    fn every_embedded_source_imports_only_what_a_written_pane_may_and_its_own_files() {
        for b in &BUILTINS {
            let own: Vec<String> = (b.files.iter())
                .filter_map(|(path, _)| {
                    let name = path.strip_prefix("ui/")?;
                    let stem = name.strip_suffix(".tsx").or(name.strip_suffix(".ts"));
                    Some(stem.map_or_else(|| format!("./{name}"), |stem| format!("./{stem}")))
                })
                .collect();
            for (path, text) in b
                .files
                .iter()
                .filter(|(p, _)| p.ends_with(".ts") || p.ends_with(".tsx"))
            {
                let named = imports(text);
                assert!(!named.is_empty(), "{path} imports something");
                for import in named {
                    assert!(
                        !import.ends_with(".css") || own.contains(&import),
                        "{path} imports {import}, a sheet the fork does not carry"
                    );
                    assert!(
                        taji_host::pane::PANE_IMPORTS.contains(&import.as_str())
                            || own.contains(&import),
                        "{path} imports {import}"
                    );
                }
            }
        }
    }
}
