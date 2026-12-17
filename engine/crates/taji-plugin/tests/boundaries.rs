//! The seam: a compiled-in plugin crate builds on `taji-plugin` alone (the
//! vocabulary its `vendor` contract names reached through it), and a Rust
//! process plugin (one whose `taji-plugin.toml` has `[process]`) on `taji-sdk`
//! alone, never on the kernel or another plugin (the kernel's type behind
//! `Build::native` is named only by a compiled-in plugin built on the `taji` crate, never a
//! `plugins/*` crate); a compiled-in plugin's tests may drive the
//! hub (`taji-trading[test-support]`), run its Python with no kernel
//! (`taji-python[direct]`), name the plugin itself for its test features, its
//! live suite run on `taji-live`, and a reconcile pass over its adapter on
//! `stadium`. A library, a `plugins/*` crate with no `taji-plugin.toml`, is
//! held to the same tables, and a plugin may name it. A crate with its own
//! `[workspace]` is built outside the tree against `schema/taji.json` alone,
//! so it names no taji crate and no path but `taji-sdk`. A plugin's source
//! starts no program but through a `[[sidecars]]` row and
//! `taji_plugin::launch`, iMessage's `osascript` aside, and depends on no
//! crate made to start programs (P1).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use syn::punctuated::Punctuated;
use syn::visit::Visit;

/// The taji crates a plugin may name, per table.
const ALLOWED: &[(&str, &[&str])] = &[
    ("dependencies", &["taji-plugin"]),
    (
        "dev-dependencies",
        &[
            "taji-plugin",
            "taji-brokerage",
            "taji-types",
            "taji-trading",
            "taji-python",
            "taji-live",
            "stadium",
        ],
    ),
    ("build-dependencies", &[]),
];

/// The libraries a plugin may name in `[dependencies]` and `[dev-dependencies]`.
const LIBRARIES: &[&str] = &["taji-robinhood-reads"];

fn plugins_dir() -> PathBuf {
    Path::new(env!("TAJI_CHECKOUT")).join("plugins")
}

#[test]
fn a_library_is_a_plugins_package_with_no_plugin_manifest() {
    for library in LIBRARIES {
        let dir = std::fs::read_dir(plugins_dir())
            .expect("plugins")
            .flatten()
            .map(|dir| dir.path())
            .find(|dir| {
                let text = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap_or_default();
                let manifest: toml::Table = text.parse().unwrap_or_default();
                manifest
                    .get("package")
                    .and_then(|p| p.get("name"))
                    .and_then(toml::Value::as_str)
                    == Some(library)
            })
            .unwrap_or_else(|| panic!("{library} is no plugins/* package"));
        assert!(
            !dir.join("taji-plugin.toml").exists(),
            "{} is a plugin",
            dir.display()
        );
    }
}

#[test]
fn plugin_crates_depend_on_the_sdk_and_never_the_kernel_or_another_plugin() {
    let manifests: Vec<(PathBuf, toml::Table)> = std::fs::read_dir(plugins_dir())
        .expect("plugins")
        .flatten()
        .filter_map(|dir| {
            let text = std::fs::read_to_string(dir.path().join("Cargo.toml")).ok()?;
            Some((dir.path(), text.parse().expect("Cargo.toml")))
        })
        .collect();
    let plugins: Vec<&str> = manifests
        .iter()
        .map(|(_, m)| m["package"]["name"].as_str().expect("name"))
        .collect();
    assert!(!plugins.is_empty());
    for (dir, manifest) in &manifests {
        let outside = manifest.contains_key("workspace");
        let process = !outside
            && std::fs::read_to_string(dir.join("taji-plugin.toml"))
                .ok()
                .and_then(|t| t.parse::<toml::Table>().ok())
                .is_some_and(|m| m.contains_key("process"));
        let own = manifest["package"]["name"].as_str().expect("name");
        let deps = manifest["dependencies"].as_table().expect("dependencies");
        assert_eq!(
            deps.contains_key("taji-plugin"),
            !outside && !process,
            "{}",
            dir.display()
        );
        if !outside {
            assert_eq!(deps.contains_key("taji-sdk"), process, "{}", dir.display());
        }
        for (table, allowed) in ALLOWED {
            let allowed: &[&str] = if outside || process {
                &["taji-sdk"]
            } else {
                allowed
            };
            for (name, spec) in manifest
                .get(*table)
                .and_then(toml::Value::as_table)
                .into_iter()
                .flatten()
            {
                let taji = name.starts_with("taji") || plugins.contains(&name.as_str());
                let path = spec.get("path").is_some();
                let library = *table != "build-dependencies" && LIBRARIES.contains(&name.as_str());
                let itself = *table == "dev-dependencies" && name == own;
                assert!(
                    allowed.contains(&name.as_str()) || library || itself || !(taji || path),
                    "{} depends on {name}",
                    dir.display()
                );
            }
        }
        let starters = process_crates(manifest);
        assert!(
            starters.is_empty(),
            "{} depends on {starters:?}",
            dir.display()
        );
    }
}

/// The crates whose purpose is starting programs: none is a plugin's dependency (P1).
const PROCESS_CRATES: &[&str] = &[
    "async-process",
    "command-group",
    "duct",
    "open",
    "opener",
    "process-wrap",
    "subprocess",
    "webbrowser",
];

/// Each package of `manifest`'s `[dependencies]`, its `target.*` ones too,
/// that is one of [`PROCESS_CRATES`], a renamed one by the package it names.
fn process_crates(manifest: &toml::Table) -> Vec<String> {
    let targets = (manifest.get("target").and_then(toml::Value::as_table))
        .into_iter()
        .flatten()
        .filter_map(|(_, target)| target.get("dependencies"));
    (manifest.get("dependencies").into_iter().chain(targets))
        .filter_map(toml::Value::as_table)
        .flatten()
        .map(|(name, spec)| {
            let package = spec.get("package").and_then(toml::Value::as_str);
            package.unwrap_or(name).to_owned()
        })
        .filter(|package| PROCESS_CRATES.contains(&package.as_str()))
        .collect()
}

#[test]
fn the_audit_names_a_process_crate_however_it_is_declared() {
    let manifest: toml::Table = "[dependencies]\nserde = \"1\"\nrun = { package = \"duct\", version = \"1\" }\n\n[target.'cfg(unix)'.dependencies]\nsubprocess = \"0.2\"\n\n[dev-dependencies]\nopen = \"5\"\n"
        .parse()
        .expect("a manifest");
    assert_eq!(process_crates(&manifest), ["duct", "subprocess"]);
}

/// The paths a plugin starts a program by in place, each once per time it is
/// named: iMessage's `osascript` needs Taji's own Messages permission (P1).
const STARTED_IN_PLACE: &[(&str, &str)] = &[
    ("imessage/src/lib.rs", "std::process::Command"),
    ("imessage/src/lib.rs", "std::process::Command::new"),
    ("imessage/src/lib.rs", "std::process::Stdio"),
    ("imessage/src/lib.rs", "std::process::Stdio::null"),
    ("imessage/src/lib.rs", "std::process::Stdio::piped"),
    ("imessage/src/lib.rs", "std::process::Stdio::piped"),
];

/// Whether `path`, resolved, starts a program: `std::process` but its `id`,
/// an OS's `process` extension, `tokio::process`, `taji_bun`, `nix::spawn`,
/// or `libc`'s and `nix::unistd`'s [`starter`]s; else, by its name alone,
/// whether it is a `Command::new`.
fn starts(path: &[String]) -> Option<bool> {
    let at = |i: usize| path.get(i).map(String::as_str);
    let rooted = match (at(0), at(1), at(2), at(3)) {
        (Some("std"), Some("process"), Some("id"), None) => false,
        (Some("std" | "tokio"), Some("process"), ..)
        | (Some("std"), Some("os"), Some(_), Some("process"))
        | (Some("taji_bun"), ..)
        | (Some("taji_plugin"), Some("bun"), ..)
        | (Some("nix"), Some("spawn"), ..) => true,
        (Some("libc"), Some(f), ..) | (Some("nix"), Some("unistd"), Some(f), _) => starter(f),
        _ => {
            return path
                .ends_with(&["Command".to_owned(), "new".to_owned()])
                .then_some(false);
        }
    };
    rooted.then_some(true)
}

/// A C function that starts a program, or forks to.
fn starter(name: &str) -> bool {
    name.starts_with("exec")
        || name.starts_with("posix_spawn")
        || matches!(
            name,
            "fexecve" | "fork" | "vfork" | "clone" | "clone3" | "system" | "popen" | "syscall"
        )
}

/// What one crate's names stand for: each name a `use`, a `type` or an
/// `extern crate` binds, with its paths, and each glob's path.
#[derive(Default)]
struct Names {
    of: BTreeMap<String, Vec<Vec<String>>>,
    globs: Vec<Vec<String>>,
}

impl Names {
    /// Each path `path` may stand for: itself, through the names it starts
    /// with, and under each glob.
    fn resolve(&self, path: &[String]) -> Vec<Vec<String>> {
        let mut out = Vec::new();
        self.reach(path, 0, &mut out);
        for glob in &self.globs {
            self.reach(&[glob.as_slice(), path].concat(), 1, &mut out);
        }
        out
    }

    fn reach(&self, path: &[String], depth: usize, out: &mut Vec<Vec<String>>) {
        let path = relative(path);
        if path.is_empty() || depth > 8 || out.iter().any(|seen| seen == path) {
            return;
        }
        out.push(path.to_vec());
        for target in self.of.get(&path[0]).into_iter().flatten() {
            self.reach(&[target.as_slice(), &path[1..]].concat(), depth + 1, out);
        }
    }
}

/// `path` past its leading `crate`, `self`, `super` and `$crate`.
fn relative(path: &[String]) -> &[String] {
    let skip = (path.iter())
        .take_while(|s| matches!(s.as_str(), "crate" | "self" | "super" | "$crate"))
        .count();
    &path[skip..]
}

/// One binding of a `use` tree: the name it binds (`None` for `_` and a
/// glob), its path, and whether it is a glob.
type Used = (Option<String>, Vec<String>, bool);

/// Each binding of `tree` under `prefix`.
fn used(prefix: &[String], tree: &syn::UseTree, out: &mut Vec<Used>) {
    let with = |ident: &syn::Ident| [prefix, &[ident.to_string()]].concat();
    match tree {
        syn::UseTree::Path(p) => used(&with(&p.ident), &p.tree, out),
        syn::UseTree::Name(n) if n.ident == "self" => {
            out.push((prefix.last().cloned(), prefix.to_vec(), false));
        }
        syn::UseTree::Name(n) => out.push((Some(n.ident.to_string()), with(&n.ident), false)),
        syn::UseTree::Rename(r) => {
            let path = if r.ident == "self" {
                prefix.to_vec()
            } else {
                with(&r.ident)
            };
            out.push(((r.rename != "_").then(|| r.rename.to_string()), path, false));
        }
        syn::UseTree::Glob(_) => out.push((None, prefix.to_vec(), true)),
        syn::UseTree::Group(g) => g.items.iter().for_each(|tree| used(prefix, tree, out)),
    }
}

fn segments(path: &syn::Path) -> Vec<String> {
    path.segments.iter().map(|s| s.ident.to_string()).collect()
}

/// Visits `mac`'s body as items, statements or comma-separated
/// expressions, whichever it parses as; `false` where none does.
fn parsed<V: for<'x> Visit<'x>>(visit: &mut V, mac: &syn::Macro) -> bool {
    type Exprs = Punctuated<syn::Expr, syn::Token![,]>;
    if let Ok(file) = mac.parse_body::<syn::File>() {
        visit.visit_file(&file);
    } else if let Ok(stmts) = mac.parse_body_with(syn::Block::parse_within) {
        stmts.iter().for_each(|stmt| visit.visit_stmt(stmt));
    } else if let Ok(exprs) = mac.parse_body_with(Exprs::parse_terminated) {
        exprs.iter().for_each(|expr| visit.visit_expr(expr));
    } else {
        return false;
    }
    true
}

/// The paths a token stream names, read as tokens: each run of identifiers
/// joined by `::`, but a field or method after `.` and a `$` variable.
fn token_paths(tokens: proc_macro2::TokenStream) -> Vec<Vec<String>> {
    use proc_macro2::{Spacing, TokenTree};
    let tokens: Vec<TokenTree> = tokens.into_iter().collect();
    let mut paths = Vec::new();
    let mut i = 0;
    while let Some(token) = tokens.get(i) {
        i += 1;
        let ident = match token {
            TokenTree::Group(group) => {
                paths.extend(token_paths(group.stream()));
                continue;
            }
            TokenTree::Ident(ident) => ident,
            TokenTree::Punct(_) | TokenTree::Literal(_) => continue,
        };
        let before = (i.checked_sub(2).map(|at| &tokens[at])).and_then(|t| match t {
            TokenTree::Punct(p) => Some(p.as_char()),
            _ => None,
        });
        let mut path = vec![ident.to_string()];
        while let (
            Some(TokenTree::Punct(a)),
            Some(TokenTree::Punct(b)),
            Some(TokenTree::Ident(next)),
        ) = (tokens.get(i), tokens.get(i + 1), tokens.get(i + 2))
        {
            if !(a.as_char() == ':' && a.spacing() == Spacing::Joint && b.as_char() == ':') {
                break;
            }
            path.push(next.to_string());
            i += 3;
        }
        if !matches!(before, Some('.' | '$')) {
            paths.push(path);
        }
    }
    paths
}

/// Learns a crate's [`Names`], macro bodies included where they parse.
#[derive(Default)]
struct Learn(Names);

impl<'ast> Visit<'ast> for Learn {
    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        let mut binds = Vec::new();
        used(&[], &item.tree, &mut binds);
        for (name, path, glob) in binds {
            if glob {
                self.0.globs.push(path);
            } else if let Some(name) = name {
                self.0.of.entry(name).or_default().push(path);
            }
        }
    }

    fn visit_item_type(&mut self, item: &'ast syn::ItemType) {
        if let syn::Type::Path(ty) = &*item.ty {
            let of = self.0.of.entry(item.ident.to_string()).or_default();
            of.push(segments(&ty.path));
        }
        syn::visit::visit_item_type(self, item);
    }

    fn visit_item_extern_crate(&mut self, item: &'ast syn::ItemExternCrate) {
        if let Some((_, rename)) = &item.rename {
            let of = self.0.of.entry(rename.to_string()).or_default();
            of.push(vec![item.ident.to_string()]);
        }
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        parsed(self, mac);
    }
}

/// Finds each path of a crate's file that [`starts`] a program, resolved
/// through its [`Names`], and each `include!` and `extern` declaration of a
/// [`starter`].
struct Find<'n> {
    names: &'n Names,
    found: Vec<String>,
}

impl Find<'_> {
    /// Finds `path` where a path it resolves to [`starts`] a program, named
    /// as the first that does by its root, else the first by its name.
    fn check(&mut self, path: &[String]) {
        let resolved = self.names.resolve(path);
        let by = |rooted: bool| resolved.iter().find(|p| starts(p) == Some(rooted));
        if let Some(hit) = by(true).or_else(|| by(false)) {
            self.found.push(hit.join("::"));
        }
    }
}

impl<'ast> Visit<'ast> for Find<'_> {
    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        let mut binds = Vec::new();
        used(&[], &item.tree, &mut binds);
        for (_, path, _) in binds {
            self.check(&path);
        }
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        self.check(&segments(path));
        syn::visit::visit_path(self, path);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        // An included file is source this scan cannot see.
        if mac
            .path
            .segments
            .last()
            .is_some_and(|s| s.ident == "include")
        {
            self.found.push("include!".into());
        }
        syn::visit::visit_macro(self, mac);
        if !parsed(self, mac) {
            for path in token_paths(mac.tokens.clone()) {
                self.check(&path);
            }
        }
    }

    fn visit_foreign_item_fn(&mut self, item: &'ast syn::ForeignItemFn) {
        let linked = item
            .attrs
            .iter()
            .find_map(|attr| str_value(attr, "link_name"));
        let name = linked.unwrap_or_else(|| item.sig.ident.to_string());
        if starter(&name) {
            self.found.push(format!("extern fn {name}"));
        }
        syn::visit::visit_foreign_item_fn(self, item);
    }
}

/// `attr`'s string where it is `#[<name> = "…"]`.
fn str_value(attr: &syn::Attribute, name: &str) -> Option<String> {
    let syn::Meta::NameValue(meta) = &attr.meta else {
        return None;
    };
    match &meta.value {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Str(text),
            ..
        }) if meta.path.is_ident(name) => Some(text.value()),
        _ => None,
    }
}

/// Whether `attrs` hold `#[cfg(test)]`, or a `cfg(all(…))` one of whose
/// terms is test-only.
fn test_only(attrs: &[syn::Attribute]) -> bool {
    fn only(meta: &syn::Meta) -> bool {
        match meta {
            syn::Meta::Path(path) => path.is_ident("test"),
            syn::Meta::List(list) if list.path.is_ident("all") => list
                .parse_args_with(Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated)
                .is_ok_and(|terms| terms.iter().any(only)),
            _ => false,
        }
    }
    (attrs.iter()).any(|attr| {
        attr.path().is_ident("cfg") && attr.parse_args::<syn::Meta>().is_ok_and(|m| only(&m))
    })
}

fn item_attrs(item: &syn::Item) -> &[syn::Attribute] {
    use syn::Item as I;
    match item {
        I::Const(i) => &i.attrs,
        I::Enum(i) => &i.attrs,
        I::ExternCrate(i) => &i.attrs,
        I::Fn(i) => &i.attrs,
        I::ForeignMod(i) => &i.attrs,
        I::Impl(i) => &i.attrs,
        I::Macro(i) => &i.attrs,
        I::Mod(i) => &i.attrs,
        I::Static(i) => &i.attrs,
        I::Struct(i) => &i.attrs,
        I::Trait(i) => &i.attrs,
        I::TraitAlias(i) => &i.attrs,
        I::Type(i) => &i.attrs,
        I::Union(i) => &i.attrs,
        I::Use(i) => &i.attrs,
        _ => &[],
    }
}

fn impl_item_attrs(item: &syn::ImplItem) -> &[syn::Attribute] {
    match item {
        syn::ImplItem::Const(i) => &i.attrs,
        syn::ImplItem::Fn(i) => &i.attrs,
        syn::ImplItem::Type(i) => &i.attrs,
        syn::ImplItem::Macro(i) => &i.attrs,
        _ => &[],
    }
}

/// A source file to read: its path, and the directory its `mod x;` files lie in.
type Pending = (PathBuf, PathBuf);

/// Drops each test-only item of `items` and of the modules and impls among
/// them, and queues the file of each `mod x;` left: `<child>/x.rs` or
/// `<child>/x/mod.rs`, or its `#[path]` under `base`, the directory of the
/// file the items are in. A module whose file is not found is a finding.
fn strip(
    items: &mut Vec<syn::Item>,
    (child, base): (&Path, &Path),
    label: &str,
    pending: &mut Vec<Pending>,
    found: &mut Vec<(String, String)>,
) {
    items.retain(|item| !test_only(item_attrs(item)));
    for item in items {
        match item {
            syn::Item::Mod(m) => {
                let pathed = m.attrs.iter().find_map(|attr| str_value(attr, "path"));
                let name = m.ident.to_string();
                if let Some((_, inner)) = &mut m.content {
                    let dir = child.join(pathed.unwrap_or(name));
                    strip(inner, (&dir, &dir), label, pending, found);
                    continue;
                }
                let (file, dir) = match pathed {
                    // A file `#[path]` names lays out its own modules as a `mod.rs` does.
                    Some(path) => {
                        let file = base.join(path);
                        let dir = file.parent().expect("a file's directory").to_path_buf();
                        (file, dir)
                    }
                    None => {
                        let (own, flat) = (child.join(&name), child.join(format!("{name}.rs")));
                        match flat.is_file() {
                            true => (flat, own),
                            false => (own.join("mod.rs"), own),
                        }
                    }
                };
                match file.is_file() {
                    true => pending.push((file, dir)),
                    false => found.push((label.to_owned(), format!("mod {name}"))),
                }
            }
            syn::Item::Impl(block) => {
                block.items.retain(|item| !test_only(impl_item_attrs(item)));
            }
            _ => {}
        }
    }
}

/// `path` under `dir` as `/`-joined parts, or whole where it is outside.
fn label(dir: &Path, path: &Path) -> String {
    let parts = path.strip_prefix(dir).unwrap_or(path).iter();
    parts
        .map(|part| part.to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// Each source file of the crate at `krate` under `dir`, as `(its label,
/// its syntax)`, test-only items dropped: `src/lib.rs`, `src/main.rs`,
/// `src/bin/`, its manifest's `[lib]` and `[[bin]]` paths, and the file of
/// each `mod x;` they hold ([`strip`]). A file under `tests/` is code like
/// any other, unless a test-only `mod` declares it.
fn sources(
    dir: &Path,
    krate: &Path,
    found: &mut Vec<(String, String)>,
) -> Vec<(String, syn::File)> {
    let src = krate.join("src");
    let mut roots = vec![src.join("lib.rs"), src.join("main.rs")];
    for bin in std::fs::read_dir(src.join("bin"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let bin = bin.path();
        roots.push(if bin.is_dir() {
            bin.join("main.rs")
        } else {
            bin
        });
    }
    let manifest: toml::Table = std::fs::read_to_string(krate.join("Cargo.toml"))
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or_default();
    let bins = manifest
        .get("bin")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten();
    let targets = manifest.get("lib").into_iter().chain(bins);
    roots.extend(
        targets
            .filter_map(|t| t.get("path")?.as_str())
            .map(|p| krate.join(p)),
    );
    let mut pending: Vec<Pending> = (roots.into_iter())
        .filter(|root| root.is_file() && root.extension().is_some_and(|e| e == "rs"))
        .map(|root| {
            let dir = root.parent().expect("a file's directory").to_path_buf();
            (root, dir)
        })
        .collect();
    let (mut seen, mut read) = (BTreeSet::new(), Vec::new());
    while let Some((file, child)) = pending.pop() {
        let file = file.canonicalize().expect("a source file");
        if !seen.insert(file.clone()) {
            continue;
        }
        let name = label(dir, &file);
        let text = std::fs::read_to_string(&file).expect("source");
        let mut syntax = syn::parse_file(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
        let base = file.parent().expect("a file's directory");
        strip(
            &mut syntax.items,
            (&child, base),
            &name,
            &mut pending,
            found,
        );
        read.push((name, syntax));
    }
    read
}

/// Each path in the source of a crate under `dir` that starts a program
/// ([`starts`]), as `(<crate>/<file>, the path resolved)`, once per time it
/// is named; a `mod` whose file is not found and each `include!` too. Each
/// crate's code is read from its roots through its modules, as rustc reads
/// it, test-only items and modules dropped ([`sources`]), each path resolved
/// through the names its `use`, `type` and `extern crate` items bind and
/// its globs ([`Names`]); a macro's body is read as syntax where it parses,
/// else as tokens ([`token_paths`]).
fn spawns(dir: &Path) -> Vec<(String, String)> {
    let dir = dir.canonicalize().expect("plugins");
    let mut found = Vec::new();
    for krate in std::fs::read_dir(&dir).expect("plugins").flatten() {
        let sources = sources(&dir, &krate.path(), &mut found);
        let mut learn = Learn::default();
        for (_, file) in &sources {
            learn.visit_file(file);
        }
        for (name, file) in &sources {
            let mut find = Find {
                names: &learn.0,
                found: Vec::new(),
            };
            find.visit_file(file);
            found.extend(find.found.into_iter().map(|path| (name.clone(), path)));
        }
    }
    found.sort();
    found
}

#[test]
fn the_scan_finds_a_planted_spawn() {
    let dir = tempfile::tempdir().expect("temp dir");
    let plant = |file: &str, text: &str| {
        let path = dir.path().join(file);
        std::fs::create_dir_all(path.parent().expect("a directory")).expect(file);
        std::fs::write(path, text).expect(file);
    };
    let spawn = "pub fn go() -> bool {\n    std::process::Command::new(\"/bin/true\").status().is_ok()\n}\n";
    plant(
        "indented/src/lib.rs",
        "mod inner {\n    #[cfg(test)]\n    fn f() {}\n    use std::process::Command;\n    pub fn me() -> u32 {\n        std::process::id()\n    }\n}\n",
    );
    plant(
        "governed/src/lib.rs",
        "#[cfg(test)]\nmod x_tests;\n#[cfg(test)]\nfn helper() {}\n#[cfg(test)]\n#[allow(dead_code)]\npub(crate) fn login(\n    a: u8,\n) -> u8 {\n    a\n}\n#[cfg(test)]\nmod tests {\n    use std::process::Command;\n}\n#[cfg(all(test, unix))]\nuse std::process::Stdio;\npub struct S;\nimpl S {\n    #[cfg(test)]\n    fn t() -> std::process::Child {\n        todo!()\n    }\n}\nuse std::process::Command;\n",
    );
    plant(
        "braced/src/lib.rs",
        "use std::{fs, process::Command as Cmd};\nuse tokio::{\n    io,\n    process::Command as C,\n};\nuse crate::process::Run;\npub(crate) use ::std::{process as p};\n",
    );
    plant(
        "commented/src/lib.rs",
        &format!(
            "#[cfg(test)]\nmod tests {{\n    #[test]\n    fn t() {{}}\n}} // tests\n\n{spawn}"
        ),
    );
    plant(
        "oneline/src/lib.rs",
        &format!("#[cfg(test)]\nfn t() -> u8 {{ 1 }} // x\n\n{spawn}"),
    );
    plant(
        "block/src/lib.rs",
        &format!("#[cfg(test)]\n/* a test helper */\nfn helper() {{}}\n\n{spawn}"),
    );
    plant(
        "aliased/src/lib.rs",
        "use std as s;\n\ntype Cmd = s::process::Command;\n\npub fn go() -> bool {\n    Cmd::new(\"/bin/true\").status().is_ok()\n}\n",
    );
    plant("named/src/lib.rs", "mod tests;\n");
    plant("named/src/tests/mod.rs", spawn);
    plant(
        "pathed/src/lib.rs",
        "#[path = \"../spawn.rs\"]\nmod spawn;\n",
    );
    plant("pathed/spawn.rs", spawn);
    plant(
        "hidden/src/lib.rs",
        "mod gone;\ninclude!(\"../spawn.rs\");\n",
    );
    plant("hidden/spawn.rs", spawn);
    plant(
        "native/src/lib.rs",
        "use libc as c;\n\npub fn go() -> i32 {\n    unsafe { c::system(std::ptr::null()) }\n}\n\npub fn split() -> nix::Result<nix::unistd::ForkResult> {\n    unsafe { nix::unistd::fork() }\n}\n\nunsafe extern \"C\" {\n    #[link_name = \"execv\"]\n    fn run(path: *const u8, argv: *const *const u8) -> i32;\n}\n",
    );
    plant(
        "spread/src/lib.rs",
        "use std::*;\n\npub fn go() -> Vec<process::Stdio> {\n    use std as t;\n    vec![process::Stdio::null(), t::process::Stdio::piped()]\n}\n\nmacro_rules! go {\n    ($x:expr) => {\n        std::process::Command::new($x)\n    };\n}\n",
    );
    plant(
        "quiet/src/lib.rs",
        "pub fn me() -> u32 {\n    std::process::id()\n}\n\n// std::process::Command::new(\"sh\")\npub const SAID: &str = \"std::process::Command\";\n",
    );
    let at = |file: &str, path: &str| (file.to_owned(), path.to_owned());
    let mut want = vec![
        at("indented/src/lib.rs", "std::process::Command"),
        at("governed/src/lib.rs", "std::process::Command"),
        at("braced/src/lib.rs", "std::process::Command"),
        at("braced/src/lib.rs", "tokio::process::Command"),
        at("braced/src/lib.rs", "std::process"),
        at("commented/src/lib.rs", "std::process::Command::new"),
        at("oneline/src/lib.rs", "std::process::Command::new"),
        at("block/src/lib.rs", "std::process::Command::new"),
        at("aliased/src/lib.rs", "std::process::Command"),
        at("aliased/src/lib.rs", "std::process::Command::new"),
        at("named/src/tests/mod.rs", "std::process::Command::new"),
        at("pathed/spawn.rs", "std::process::Command::new"),
        at("hidden/src/lib.rs", "include!"),
        at("hidden/src/lib.rs", "mod gone"),
        at("native/src/lib.rs", "libc::system"),
        at("native/src/lib.rs", "nix::unistd::fork"),
        at("native/src/lib.rs", "extern fn execv"),
        at("spread/src/lib.rs", "std::process::Stdio"),
        at("spread/src/lib.rs", "std::process::Stdio::null"),
        at("spread/src/lib.rs", "std::process::Stdio::piped"),
        at("spread/src/lib.rs", "std::process::Command::new"),
    ];
    want.sort();
    assert_eq!(spawns(dir.path()), want);
}

#[test]
fn no_compiled_in_plugin_starts_a_program_but_through_launch() {
    let started: Vec<(String, String)> = STARTED_IN_PLACE
        .iter()
        .map(|(file, path)| ((*file).to_owned(), (*path).to_owned()))
        .collect();
    assert_eq!(spawns(&plugins_dir()), started);
}

fn seam_string_leak(text: &str) -> Option<(usize, &'static str)> {
    const BANNED: &[&str] = &["read: &str", "write: &str", "tool: &str"];
    text.lines().enumerate().find_map(|(idx, line)| {
        BANNED
            .iter()
            .copied()
            .find(|pat| line.contains(pat))
            .map(|pat| (idx + 1, pat))
    })
}

#[test]
fn the_seam_names_no_read_by_string() {
    assert_eq!(
        seam_string_leak("fn venue_read(&self, read: &str) -> Result"),
        Some((1, "read: &str"))
    );
    assert_eq!(
        seam_string_leak("fn venue_write(&self, write: &str) -> Result"),
        Some((1, "write: &str"))
    );
    assert_eq!(
        seam_string_leak("fn call(&self, tool: &str) -> Result"),
        Some((1, "tool: &str"))
    );

    let manifest_dir = Path::new(concat!(env!("TAJI_CHECKOUT"), "/engine/crates/taji-plugin"));
    for rel in ["src/vendor/mod.rs", "src/vendor/venue.rs"] {
        let path = manifest_dir.join(rel);
        let text =
            std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        if let Some((line, pat)) = seam_string_leak(&text) {
            panic!("{}:{line}: seam names `{pat}`", path.display());
        }
    }
}

/// `historical_data.rs` is exempt: its `Raw` is the stored vendor answer its own parser reads.
#[test]
fn no_venue_trait_carries_untyped_json() {
    let traits = Path::new(env!("TAJI_CHECKOUT")).join("substrate/taji-brokerage/src/traits");
    let mut leaks = Vec::new();
    for entry in std::fs::read_dir(&traits).expect("traits").flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "rs") || path.ends_with("historical_data.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("trait file");
        let mut method = "";
        for (idx, line) in text.lines().enumerate() {
            if let Some(name) = line.trim_start().strip_prefix("fn ") {
                method = name.split(['(', '<']).next().unwrap_or_default();
            }
            if line.contains("serde_json::Value") {
                leaks.push(format!("{}:{} `{method}`", path.display(), idx + 1));
            }
        }
    }
    assert!(
        leaks.is_empty(),
        "a venue trait method names serde_json::Value: {leaks:#?}"
    );
}
