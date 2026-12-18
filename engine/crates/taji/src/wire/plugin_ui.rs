//! A plugin's framed window half: `GET /plugin/<id>/frame`, the document it
//! runs in, and `GET /plugin/<id>/ui/<file>`, the files of its package that
//! document loads: a packed bundle, or a transformed pane's modules
//! (`.pane/`) under `ui/<nonce>/<N>/`, which import Taji's frame runtime,
//! and its one sheet there;
//! `GET /plugin/<id>/mark`, the logo it declares,
//! `GET /plugin/<id>/shot/<n>`, a screenshot it declares, and its
//! chart layers' halves: `GET /plugin/<id>/layer/<name>`, the document a
//! custom builder runs in, and `GET /plugin/<id>/shader/<word>`, a layer's
//! shader module. No token: no answer holds a secret, and the policy each
//! document carries gives it an opaque origin, no token and no network. The
//! phone's door answers them under a live session's frame [`key`] alone,
//! and never a [`written`] plugin's.
//! Never under `/app/`, whose policy is the page's.

use crate::written::pane::{SHEET, nonce};
use std::path::Path;

use base64::Engine as _;
use sha2::{Digest, Sha256};

use super::Reply;
use crate::plugin::{PluginSource, Registry};

/// The frame protocol's number (`pk/frame/channel.ts`): the runtime a
/// module document imports is the bundle's `frame/runtime/<FRAME_API>/`.
pub const FRAME_API: u32 = 0;
/// A transformed pane's modules in its package, and its entry among them.
const MODULES: &str = ".pane";
const ENTRY: &str = "plugin.js";

/// `/app/frame/runtime/<FRAME_API>`, where the runtime a module imports is served.
fn runtime() -> String {
    format!("/app/frame/runtime/{FRAME_API}")
}

/// Each name the module document's import map takes,
/// [`taji_host::pane::RUNTIME_IMPORTS`], with the runtime's
/// `<last segment>.js` it maps to.
fn mapped() -> Vec<(&'static str, String)> {
    let r = runtime();
    (taji_host::pane::RUNTIME_IMPORTS.into_iter())
        .map(|name| {
            let file = name.rsplit('/').next().unwrap_or(name);
            (name, format!("{r}/{file}.js"))
        })
        .collect()
}

/// The module document's import map.
fn import_map() -> String {
    let imports: Vec<String> = mapped()
        .iter()
        .map(|(name, url)| format!(r#""{name}":"{url}""#))
        .collect();
    format!(r#"{{"imports":{{{}}}}}"#, imports.join(","))
}

/// The `modulepreload` links of a module document: the runtime's boot, each
/// mapped entry, the chunks they share (`shared.js`, what boot reaches,
/// `parts.js`, the rest, and the bundler's own `rolldown-runtime.js`) and the
/// pane's entry at `at`, which the browser would otherwise find one import
/// after another.
fn preloads(at: &str) -> String {
    let r = runtime();
    std::iter::once(format!("{r}/boot.js"))
        .chain(mapped().into_iter().map(|(_, url)| url))
        .chain(["shared", "parts", "rolldown-runtime"].map(|name| format!("{r}/{name}.js")))
        .chain(std::iter::once(format!("{at}{ENTRY}")))
        .map(|url| format!(r#"<link rel="modulepreload" href="{url}">"#))
        .collect()
}

/// `/plugin/<id>/ui/<nonce>/<N>/`, where the package `code`, the version
/// directory `<N>`, serves its transformed modules; `None` where it holds
/// no transformed entry.
fn modules_at(id: &str, code: &Path) -> Option<String> {
    let n = code.file_name()?.to_str()?;
    code.join(MODULES)
        .join(ENTRY)
        .is_file()
        .then(|| format!("/plugin/{id}/ui/{}/{n}/", nonce()))
}

/// The transformed module `asked` names, `ui/<nonce>/<N>/<name>.js` under
/// this start's nonce and `code`'s version, or its sheet [`SHEET`], the name
/// matched against the `.pane/` listing and never joined: its bytes, with
/// no policy and CORS, since the frame's opaque origin imports it.
fn module(asked: &str, code: &Path) -> Option<(Reply, String)> {
    let rest = asked
        .strip_prefix("ui/")?
        .strip_prefix(nonce())?
        .strip_prefix('/')?;
    let (n, name) = rest.split_once('/')?;
    let content_type = if name == SHEET {
        "text/css; charset=utf-8"
    } else if name.ends_with(".js") {
        "text/javascript; charset=utf-8"
    } else {
        return None;
    };
    if Some(std::ffi::OsStr::new(n)) != code.file_name() {
        return None;
    }
    let mut held = std::fs::read_dir(code.join(MODULES)).ok()?.flatten();
    let file = held.find(|e| e.file_name() == name)?;
    let reply = Reply {
        status: 200,
        content_type,
        body: std::fs::read(file.path()).ok()?,
        pending: None,
        served: Vec::new(),
        data_origin: Vec::new(),
    };
    let head = "Cache-Control: no-store\r\nAccess-Control-Allow-Origin: *\r\n";
    Some((reply, head.to_string()))
}

/// `GET /plugin/<rest>`: `<id>/frame` the document, the module document
/// where the package holds `.pane/plugin.js`; `<id>/ui/<file>` one of
/// index.js, index.css, a declared icon or a declared layer renderer, or
/// `ui/<nonce>/<N>/<name>.js` a transformed module and `.../pane.css` its sheet;
/// `<id>/layer/<name>` the document a layer renderer `ui/<name>.js` runs in;
/// `<id>/shader/<word>` that layer's shader module; 404 otherwise. Beside the
/// answer, the head fields it carries: `no-store`, on a 200 document or file
/// its policy (the layer's for a renderer and its document), and on the sheet
/// CORS, so the frame's opaque origin reads its rules. `origin` is the
/// door's and `own` the frame's (the door's, or its plugin's own host),
/// never read off the request's `Host`.
pub fn page(rest: &str, origin: &str, own: &str, plugins: &Registry) -> (Reply, String) {
    let no_store = "Cache-Control: no-store\r\n".to_string();
    let path = rest.split(['?', '#']).next().unwrap_or_default();
    let Some((id, asked)) = path.split_once('/') else {
        return (super::no_route(), no_store);
    };
    if asked == "mark" {
        return mark(id, plugins);
    }
    if let Some(n) = asked.strip_prefix("shot/") {
        return shot(id, n, plugins);
    }
    let Some((code, manifest)) = plugins.ui(id) else {
        return (super::no_route(), no_store);
    };
    if let Some(word) = asked.strip_prefix("shader/") {
        return (shader(id, word, &code, &manifest), no_store);
    }
    if let Some(served) = module(asked, &code) {
        return served;
    }
    let modules = modules_at(id, &code);
    let renderers = (manifest.ui.iter())
        .flat_map(|ui| &ui.layers)
        .map(|layer| layer.renderer.as_str());
    let held = key(rest);
    // The policy's script: a layer renderer's `ui/<name>.js`, else the frame's own.
    let (reply, layer) = if asked == "frame" {
        let reply = Reply {
            status: 200,
            content_type: "text/html; charset=utf-8",
            body: match &modules {
                Some(at) => module_document(at, code.join(MODULES).join(SHEET).is_file()),
                None => document(id, &code, held, None),
            }
            .into_bytes(),
            pending: None,
            served: Vec::new(),
            data_origin: Vec::new(),
        };
        (Some(reply), None)
    } else if let Some(name) = asked.strip_prefix("layer/") {
        // Matched, never joined: the path named is the manifest's own.
        let file = renderers.clone().find(|file| {
            (file.strip_prefix("ui/")).and_then(|file| file.strip_suffix(".js")) == Some(name)
        });
        let reply = file.map(|file| Reply {
            status: 200,
            content_type: "text/html; charset=utf-8",
            body: document(id, &code, held, Some(file)).into_bytes(),
            pending: None,
            served: Vec::new(),
            data_origin: Vec::new(),
        });
        (reply, file)
    } else {
        let icons = manifest.ui.iter().flat_map(taji_plugin::UiDecl::icons);
        let layer = renderers.clone().find(|file| *file == asked);
        // Matched, never joined: the path read is the manifest's own.
        let file = ["ui/index.js", "ui/index.css"]
            .into_iter()
            .chain(icons)
            .chain(layer)
            .find(|file| *file == asked);
        let reply = file.and_then(|file| {
            Some(Reply {
                status: 200,
                content_type: super::app::mime(Path::new(file)),
                body: std::fs::read(code.join(file)).ok()?,
                pending: None,
                served: Vec::new(),
                data_origin: Vec::new(),
            })
        });
        (reply, layer)
    };
    match reply {
        Some(reply) => {
            let policy = format!(
                "Content-Security-Policy: {}\r\n",
                csp(id, origin, own, layer, modules.as_deref())
            );
            let cors = if asked == "ui/index.css" {
                "Access-Control-Allow-Origin: *\r\n"
            } else {
                ""
            };
            (reply, no_store + &policy + cors)
        }
        None => (super::no_route(), no_store),
    }
}

/// The module of layer `<id>.<word>`, read and validated again from the
/// package: 422 the sentence where it no longer does (a dev plugin edited on
/// disk), 404 for a layer with no shader.
fn shader(id: &str, word: &str, code: &Path, manifest: &taji_plugin::Manifest) -> Reply {
    let layer = (manifest.ui.iter().flat_map(|ui| &ui.layers)).find(|layer| {
        (layer.id.strip_prefix(id)).and_then(|rest| rest.strip_prefix('.')) == Some(word)
    });
    match layer.and_then(|layer| crate::plugin::layer_shader(manifest, layer, code)) {
        None => super::no_route(),
        Some(Ok(module)) => Reply::of(200, &module),
        Some(Err(why)) => Reply {
            status: 422,
            content_type: "text/plain",
            body: why.into_bytes(),
            pending: None,
            served: Vec::new(),
            data_origin: Vec::new(),
        },
    }
}

/// `<id>`'s declared mark, enabled or not, as an image alone: its policy
/// lets an SVG run nothing.
fn mark(id: &str, plugins: &Registry) -> (Reply, String) {
    let no_store = "Cache-Control: no-store\r\n".to_string();
    let Some((bytes, decl)) = plugins.mark(id) else {
        return (super::no_route(), no_store);
    };
    let reply = Reply {
        status: 200,
        content_type: super::app::mime(Path::new(&decl.file)),
        body: bytes.into_owned(),
        pending: None,
        served: Vec::new(),
        data_origin: Vec::new(),
    };
    let policy =
        "Content-Security-Policy: sandbox; default-src 'none'; style-src 'unsafe-inline'\r\n";
    (reply, no_store + policy)
}

/// `<id>`'s `n`th declared shot, enabled or not, under the mark's policy:
/// `n` indexes its manifest's `shots`, so no path is the request's.
fn shot(id: &str, n: &str, plugins: &Registry) -> (Reply, String) {
    let no_store = "Cache-Control: no-store\r\n".to_string();
    // Digits alone: `parse` would take `+0`.
    let body = (n
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| n.parse().ok()))
    .flatten()
    .and_then(|n| plugins.shot(id, n))
    .and_then(|path| std::fs::read(path).ok());
    let Some(body) = body else {
        return (super::no_route(), no_store);
    };
    let reply = Reply {
        status: 200,
        content_type: "image/png",
        body,
        pending: None,
        served: Vec::new(),
        data_origin: Vec::new(),
    };
    (
        reply,
        no_store + "Content-Security-Policy: sandbox; default-src 'none'\r\n",
    )
}

/// Whether `rest`, the path past `/plugin/`, names a seated written plugin:
/// the phone's door frames none (P5), whose window draws its pane as a table.
pub fn written(rest: &str, plugins: &Registry) -> bool {
    let id = rest.split(['/', '?', '#']).next().unwrap_or_default();
    (plugins.seated().into_iter())
        .any(|(seated, _, source)| seated == id && source == PluginSource::Written)
}

/// `rest`'s `key` query word: named once, 64 lowercase hex, read raw.
pub(super) fn key(rest: &str) -> Option<&str> {
    let query = rest.split('#').next()?.split_once('?')?.1;
    let mut keys = query
        .split('&')
        .filter_map(|word| word.strip_prefix("key="));
    let key = keys.next()?;
    let hex = key.len() == 64 && key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    (hex && keys.next().is_none()).then_some(key)
}

/// The document `<id>`'s bundle runs in; its own sheet only where the package
/// holds one, each file under `key` where it has one. Its sheets load under
/// CORS (`crossorigin`). Of a layer renderer `layer` (`ui/<name>.js`), the
/// bare document its one script runs in.
fn document(id: &str, code: &Path, key: Option<&str>, layer: Option<&str>) -> String {
    let key = key.map_or(String::new(), |key| format!("?key={key}"));
    if let Some(file) = layer {
        return format!(
            r#"<!doctype html><html lang="en"><head><meta charset="utf-8"></head><body><script src="/plugin/{id}/{file}{key}"></script></body></html>"#
        );
    }
    let sheet = if code.join("ui/index.css").is_file() {
        format!(r#"<link rel="stylesheet" href="/plugin/{id}/ui/index.css{key}" crossorigin>"#)
    } else {
        String::new()
    };
    format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="color-scheme" content="dark"><link rel="stylesheet" href="/app/frame/kit.css" crossorigin>{sheet}</head><body><div id="root"></div><script src="/plugin/{id}/ui/index.js{key}"></script></body></html>"#
    )
}

/// The document a transformed pane runs in: Taji's frame sheet, the
/// runtime's and, where it `sheet`s, the version's after them; the import
/// map, and the runtime's boot, which imports the entry under `at` that `#root` names.
fn module_document(at: &str, sheet: bool) -> String {
    let r = runtime();
    let map = import_map();
    let preload = preloads(at);
    let own = if sheet {
        format!(r#"<link rel="stylesheet" href="{at}{SHEET}" crossorigin>"#)
    } else {
        String::new()
    };
    format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="color-scheme" content="dark"><link rel="stylesheet" href="/app/frame/kit.css" crossorigin><link rel="stylesheet" href="{r}/runtime.css" crossorigin>{own}<script type="importmap">{map}</script>{preload}</head><body><div id="root" data-module="{at}{ENTRY}"></div><script type="module" src="{r}/boot.js"></script></body></html>"#
    )
}

/// The frame's policy: sandboxed to an opaque origin with scripts, its own
/// script and sheets, its own mark and Taji's frame sheet, each at `f`, the
/// origin it is served on, Taji's logos, no connection, and framed only by
/// the page, at `o`, the door's origin; a path's source ignores the
/// query, so the key stays out of it. Chromium implements no `webrtc`
/// directive, so none is named; the window holds WebRTC, a phone's browser
/// does not. A layer renderer's (`layer`, its `ui/<name>.js`) is that script
/// alone. A module document's (its modules under `modules`) runs its import
/// map by its hash, the runtime and those modules, and reads the runtime's
/// sheet and the version's.
fn csp(id: &str, o: &str, f: &str, layer: Option<&str>, modules: Option<&str>) -> String {
    let tail =
        format!("connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors {o}");
    if let Some(file) = layer {
        return format!(
            "sandbox allow-scripts; default-src 'none'; script-src {f}/plugin/{id}/{file}; {tail}"
        );
    }
    let ui = format!("{f}/plugin/{id}/ui/");
    let logo = super::app::LOGO;
    let (script, runtime) = match modules {
        Some(at) => {
            let r = runtime();
            let map = base64::engine::general_purpose::STANDARD
                .encode(Sha256::digest(import_map().as_bytes()));
            (
                format!("'sha256-{map}' {f}{r}/ {f}{at}"),
                format!(" {f}{r}/ {f}{at}{SHEET}"),
            )
        }
        None => (format!("{ui}index.js"), String::new()),
    };
    format!(
        "sandbox allow-scripts; default-src 'none'; script-src {script}; style-src {f}/app/frame/kit.css{runtime} {ui}index.css 'unsafe-inline'; img-src {ui} {f}/plugin/{id}/mark {o}/app/{logo} data: blob:; font-src data:; {tail}"
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::plugin::tests::{of, package, windowed};

    const O: &str = "http://127.0.0.1:7790";

    /// `solo`, manifest-only, seated over its package: bundle, sheet, icon,
    /// and the source the bundle was packed from.
    fn solo(root: &Path) -> (Registry, std::path::PathBuf) {
        let manifest = windowed("solo", "");
        let files = [
            "ui/index.js",
            "ui/index.css",
            "ui/levels.svg",
            "ui/plugin.tsx",
        ];
        let code = package(root, "solo", &manifest, &files);
        let (wake, _) = crate::data::wake_lanes();
        let registry = Registry::new(&wake, None);
        (registry.seat(of(&manifest), None, Some(&code), Default::default())).expect("seated");
        (registry, code)
    }

    #[test]
    fn the_frame_and_its_files_are_served_under_the_policy_and_nothing_else_is() {
        let dir = tempfile::tempdir().unwrap();
        let (registry, _) = solo(dir.path());
        let addr = super::super::tests::wire_over(Arc::new(registry));
        let request = |path: &str| format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n");
        let head = |path: &str| super::super::tests::head(addr, &request(path));
        let http = |path: &str| super::super::tests::http(addr, &request(path));
        let o = format!("http://127.0.0.1:{}", addr.port());
        let csp = format!(
            "Content-Security-Policy: sandbox allow-scripts; default-src 'none'; script-src {o}/plugin/solo/ui/index.js; style-src {o}/app/frame/kit.css {o}/plugin/solo/ui/index.css 'unsafe-inline'; img-src {o}/plugin/solo/ui/ {o}/plugin/solo/mark {o}/app/logo/ data: blob:; font-src data:; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors {o}"
        );
        for path in ["/plugin/solo/frame", "/plugin/solo/frame?gl=1"] {
            let frame = head(path);
            assert_eq!(frame[0], "HTTP/1.1 200 OK", "{path}: {frame:?}");
            for field in [
                csp.as_str(),
                "Cache-Control: no-store",
                "X-Content-Type-Options: nosniff",
                "Content-Type: text/html; charset=utf-8",
            ] {
                assert!(frame.iter().any(|line| line == field), "{field}: {frame:?}");
            }
            assert_eq!(
                http(path),
                (
                    200,
                    r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="color-scheme" content="dark"><link rel="stylesheet" href="/app/frame/kit.css" crossorigin><link rel="stylesheet" href="/plugin/solo/ui/index.css" crossorigin></head><body><div id="root"></div><script src="/plugin/solo/ui/index.js"></script></body></html>"#
                        .to_string()
                )
            );
        }
        for (file, mime) in [
            ("ui/index.js", "text/javascript"),
            ("ui/index.css", "text/css"),
            ("ui/levels.svg", "image/svg+xml"),
        ] {
            let path = format!("/plugin/solo/{file}");
            let got = head(&path);
            assert_eq!(got[0], "HTTP/1.1 200 OK", "{file}");
            assert!(got.contains(&csp), "{file}: {got:?}");
            assert!(
                got.contains(&format!("Content-Type: {mime}")),
                "{file}: {got:?}"
            );
            assert_eq!(http(&path), (200, file.to_string()));
            // The frame's opaque origin reads its sheet's rules only under CORS.
            assert_eq!(
                got.contains(&"Access-Control-Allow-Origin: *".to_string()),
                file == "ui/index.css",
                "{file}: {got:?}"
            );
        }
        assert_eq!(
            super::super::app::framing("frame/kit.css"),
            "Access-Control-Allow-Origin: *\r\n"
        );
        assert!(!super::super::app::framing("index.html").contains("Access-Control"));
        for path in [
            "/plugin/solo/ui/../taji-plugin.toml",
            "/plugin/solo/ui/%2e%2e/taji-plugin.toml",
            "/plugin/solo/ui/plugin.tsx",
            "/plugin/solo/taji-plugin.toml",
            "/plugin/solo/ui/%69ndex.js",
            "/plugin/solo/ui/",
            "/plugin/solo/frame/",
            "/plugin/solo",
            "/plugin/nobody/frame",
            "/plugin/hello/frame",
        ] {
            let got = head(path);
            assert_eq!(got[0], "HTTP/1.1 404 Not Found", "{path}: {got:?}");
            assert!(
                got.contains(&"Cache-Control: no-store".to_string()),
                "{path}"
            );
            assert!(
                !got.iter()
                    .any(|line| line.starts_with("Content-Security-Policy")),
                "{path}"
            );
        }
    }

    /// The process boundary is the host: `solo.localhost` serves `solo`'s
    /// frame and the frame runtime, each source at its own origin and framed
    /// by the page, and refuses the page, `duo`'s frame and every wire route.
    #[test]
    fn a_plugins_own_host_serves_its_frames_and_nothing_else() {
        use super::super::tests::TOKEN;
        let ui = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(ui.path().join("frame/runtime/0")).unwrap();
        std::fs::write(ui.path().join("frame/kit.css"), ":root{}").unwrap();
        std::fs::write(ui.path().join("frame/runtime/0/boot.js"), "boot").unwrap();
        std::fs::write(ui.path().join("index.html"), "<!doctype html>page").unwrap();
        let mut env = super::super::app::Env::hold();
        env.set("TAJI_UI_DIR", ui.path());
        let dir = tempfile::tempdir().unwrap();
        let (registry, _) = solo(dir.path());
        let duo = windowed("duo", "");
        let code = package(dir.path(), "duo", &duo, &["ui/index.js", "ui/levels.svg"]);
        (registry.seat(of(&duo), None, Some(&code), Default::default())).expect("seated");
        let addr = super::super::tests::wire_over(Arc::new(registry));
        let port = addr.port();
        let on = |host: &str, request: &str| {
            let request = request.replacen("\r\n", &format!("\r\nHost: {host}:{port}\r\n"), 1);
            super::super::tests::http(addr, &request)
        };
        let get = |path: &str| on("solo.localhost", &format!("GET {path} HTTP/1.1\r\n\r\n"));
        let (o, f) = (
            format!("http://127.0.0.1:{port}"),
            format!("http://solo.localhost:{port}"),
        );
        let frame = super::super::tests::head(
            addr,
            &format!("GET /plugin/solo/frame HTTP/1.1\r\nHost: solo.localhost:{port}\r\n\r\n"),
        );
        let csp = format!(
            "Content-Security-Policy: sandbox allow-scripts; default-src 'none'; script-src {f}/plugin/solo/ui/index.js; style-src {f}/app/frame/kit.css {f}/plugin/solo/ui/index.css 'unsafe-inline'; img-src {f}/plugin/solo/ui/ {f}/plugin/solo/mark {o}/app/logo/ data: blob:; font-src data:; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors {o}"
        );
        assert!(frame.contains(&csp), "{frame:?}");
        assert_eq!(get("/plugin/solo/ui/index.js"), (200, "ui/index.js".into()));
        assert_eq!(get("/app/frame/kit.css"), (200, ":root{}".into()));
        assert_eq!(get("/app/frame/runtime/0/boot.js"), (200, "boot".into()));
        let alone = r#"{"error":"host","reason":"the Host is plugin solo's frames alone"}"#;
        for request in [
            "GET /app/ HTTP/1.1\r\n\r\n".to_string(),
            "GET /app/index.html HTTP/1.1\r\n\r\n".into(),
            "GET /app/%66rame/kit.css HTTP/1.1\r\n\r\n".into(),
            "GET /plugin/duo/frame HTTP/1.1\r\n\r\n".into(),
            "GET /plugin/duo/ui/index.js HTTP/1.1\r\n\r\n".into(),
            format!("GET /read/plugins HTTP/1.1\r\nx-taji-token: {TOKEN}\r\n\r\n"),
            "POST /app/token HTTP/1.1\r\nx-taji-nonce: n\r\nContent-Length: 0\r\n\r\n".into(),
            "GET /ws/live HTTP/1.1\r\nUpgrade: websocket\r\nSec-WebSocket-Key: a2V5\r\n\r\n".into(),
        ] {
            assert_eq!(
                on("solo.localhost", &request),
                (421, alone.to_string()),
                "{request:?}"
            );
        }
        let unheard = r#"{"error":"host","reason":"the Host is not loopback"}"#;
        assert_eq!(
            on(
                "nobody.localhost",
                "GET /plugin/nobody/frame HTTP/1.1\r\n\r\n"
            ),
            (421, unheard.to_string())
        );
        let twice = format!(
            "GET /plugin/solo/frame HTTP/1.1\r\nHost: solo.localhost:{port}\r\nHost: localhost:{port}\r\n\r\n"
        );
        assert_eq!(
            super::super::tests::http(addr, &twice),
            (421, unheard.to_string())
        );
    }

    /// A plugin id holding `_` (no CSP host character) is served on its
    /// escaped label, every frame source at that host, and not on the raw id.
    #[test]
    fn an_id_with_an_underscore_is_served_on_its_escaped_host() {
        let dir = tempfile::tempdir().unwrap();
        let (registry, _) = solo(dir.path());
        let two = windowed("two_part", "");
        let code = package(
            dir.path(),
            "two_part",
            &two,
            &["ui/index.js", "ui/levels.svg"],
        );
        (registry.seat(of(&two), None, Some(&code), Default::default())).expect("seated");
        let addr = super::super::tests::wire_over(Arc::new(registry));
        let port = addr.port();
        let frame = super::super::tests::head(
            addr,
            &format!(
                "GET /plugin/two_part/frame HTTP/1.1\r\nHost: two-0part.localhost:{port}\r\n\r\n"
            ),
        );
        assert!(frame[0].starts_with("HTTP/1.1 200"), "{frame:?}");
        assert!(
            frame.iter().any(|line| line.contains(&format!(
                "script-src http://two-0part.localhost:{port}/plugin/two_part/ui/index.js;"
            ))),
            "{frame:?}"
        );
        let raw = format!(
            "GET /plugin/two_part/frame HTTP/1.1\r\nHost: two_part.localhost:{port}\r\n\r\n"
        );
        assert_eq!(super::super::tests::http(addr, &raw).0, 421);
    }

    /// D2a: on `solo.localhost` a request whose `Origin` is a rebound page's,
    /// or the frame's own host, reaches no wire route and no socket, so the
    /// host lets no other origin past the Origin check; the frame runtime
    /// it serves answers as the loopback host's does.
    #[test]
    fn a_foreign_origin_on_a_plugin_host_is_refused() {
        use super::super::tests::TOKEN;
        let ui = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(ui.path().join("frame/runtime/0")).unwrap();
        std::fs::write(ui.path().join("frame/runtime/0/boot.js"), "boot").unwrap();
        let mut env = super::super::app::Env::hold();
        env.set("TAJI_UI_DIR", ui.path());
        let dir = tempfile::tempdir().unwrap();
        let (registry, _) = solo(dir.path());
        let addr = super::super::tests::wire_over(Arc::new(registry));
        let port = addr.port();
        let alone = r#"{"error":"host","reason":"the Host is plugin solo's frames alone"}"#;
        for origin in [
            "http://evil.example",
            "http://solo.localhost:1",
            &format!("http://solo.localhost:{port}"),
        ] {
            for request in [
                format!(
                    "GET /ws/live HTTP/1.1\r\nUpgrade: websocket\r\nSec-WebSocket-Key: a2V5\r\nOrigin: {origin}\r\n\r\n"
                ),
                format!(
                    "GET /read/plugins HTTP/1.1\r\nx-taji-token: {TOKEN}\r\nOrigin: {origin}\r\n\r\n"
                ),
                format!(
                    "POST /verb/desks/new HTTP/1.1\r\nx-taji-token: {TOKEN}\r\nOrigin: {origin}\r\nContent-Length: 2\r\n\r\n{{}}"
                ),
            ] {
                let request =
                    request.replacen("\r\n", &format!("\r\nHost: solo.localhost:{port}\r\n"), 1);
                assert_eq!(
                    super::super::tests::http(addr, &request),
                    (421, alone.to_string()),
                    "{request:?}"
                );
            }
            let runtime = |host: &str| {
                super::super::tests::head(
                    addr,
                    &format!(
                        "GET /app/frame/runtime/0/boot.js HTTP/1.1\r\nHost: {host}:{port}\r\nOrigin: {origin}\r\n\r\n"
                    ),
                )
            };
            let (own, loopback) = (runtime("solo.localhost"), runtime("127.0.0.1"));
            for head in [&own, &loopback] {
                assert!(
                    head[0].starts_with("HTTP/1.1 200")
                        && head
                            .iter()
                            .any(|line| line == "Access-Control-Allow-Origin: *"),
                    "{head:?}"
                );
            }
        }
    }

    /// `id` seated over a package made by hand holding a transformed pane,
    /// its entry and a sibling and their maps, and `files` beside it.
    fn transformed(root: &Path, id: &str, files: &[&str]) -> Registry {
        let manifest = windowed(id, "");
        let code = package(root, id, &manifest, files);
        std::fs::create_dir(code.join(".pane")).unwrap();
        for name in ["plugin.js", "plugin.js.map", "table.js", "table.js.map"] {
            std::fs::write(code.join(".pane").join(name), name).unwrap();
        }
        let (wake, _) = crate::data::wake_lanes();
        let registry = Registry::new(&wake, None);
        (registry.seat(of(&manifest), None, Some(&code), Default::default())).expect("seated");
        registry
    }

    #[test]
    fn a_transformed_pane_is_framed_by_the_module_document_and_serves_its_modules() {
        let dir = tempfile::tempdir().unwrap();
        // Beside a packed bundle, as only a package made by hand holds: the module form wins.
        let registry = transformed(dir.path(), "solo", &["ui/index.js", "ui/levels.svg"]);
        let addr = super::super::tests::wire_over(Arc::new(registry));
        let request = |path: &str| format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n");
        let head = |path: &str| super::super::tests::head(addr, &request(path));
        let http = |path: &str| super::super::tests::http(addr, &request(path));
        let o = format!("http://127.0.0.1:{}", addr.port());
        let n = nonce();
        assert_eq!(n.len(), 16);
        assert!(
            n.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        );
        let r = "/app/frame/runtime/0";
        let map = format!(
            r#"{{"imports":{{"react":"{r}/react.js","react/jsx-runtime":"{r}/jsx-runtime.js","react-dom":"{r}/react-dom.js","@taji/plugin":"{r}/plugin.js","@taji/plugin/chart":"{r}/chart.js","@taji/plugin/kit":"{r}/kit.js"}}}}"#
        );
        let hash = base64::engine::general_purpose::STANDARD.encode(Sha256::digest(map.as_bytes()));
        let at = format!("/plugin/solo/ui/{n}/solo/");
        let preload = [
            format!("{r}/boot.js"),
            format!("{r}/react.js"),
            format!("{r}/jsx-runtime.js"),
            format!("{r}/react-dom.js"),
            format!("{r}/plugin.js"),
            format!("{r}/chart.js"),
            format!("{r}/kit.js"),
            format!("{r}/shared.js"),
            format!("{r}/parts.js"),
            format!("{r}/rolldown-runtime.js"),
            format!("{at}plugin.js"),
        ]
        .map(|url| format!(r#"<link rel="modulepreload" href="{url}">"#))
        .concat();
        let csp = format!(
            "Content-Security-Policy: sandbox allow-scripts; default-src 'none'; script-src 'sha256-{hash}' {o}{r}/ {o}{at}; style-src {o}/app/frame/kit.css {o}{r}/ {o}{at}pane.css {o}/plugin/solo/ui/index.css 'unsafe-inline'; img-src {o}/plugin/solo/ui/ {o}/plugin/solo/mark {o}/app/logo/ data: blob:; font-src data:; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors {o}"
        );
        let frame = head("/plugin/solo/frame");
        assert_eq!(frame[0], "HTTP/1.1 200 OK", "{frame:?}");
        for field in [
            csp.as_str(),
            "Cache-Control: no-store",
            "Content-Type: text/html; charset=utf-8",
        ] {
            assert!(frame.iter().any(|line| line == field), "{field}: {frame:?}");
        }
        // Another origin reads not the document, which names the nonce.
        assert!(
            !frame.iter().any(|line| line.starts_with("Access-Control")),
            "{frame:?}"
        );
        assert_eq!(
            http("/plugin/solo/frame"),
            (
                200,
                format!(
                    r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="color-scheme" content="dark"><link rel="stylesheet" href="/app/frame/kit.css" crossorigin><link rel="stylesheet" href="{r}/runtime.css" crossorigin><script type="importmap">{map}</script>{preload}</head><body><div id="root" data-module="{at}plugin.js"></div><script type="module" src="{r}/boot.js"></script></body></html>"#
                )
            )
        );
        for name in ["plugin.js", "table.js"] {
            let path = format!("{at}{name}");
            let got = head(&path);
            assert_eq!(got[0], "HTTP/1.1 200 OK", "{path}: {got:?}");
            for field in [
                "Content-Type: text/javascript; charset=utf-8",
                "Access-Control-Allow-Origin: *",
                "Cache-Control: no-store",
            ] {
                assert!(got.iter().any(|line| line == field), "{field}: {got:?}");
            }
            assert_eq!(http(&path), (200, name.to_string()));
        }
        let other = "0".repeat(16);
        for path in [
            format!("/plugin/solo/ui/{other}/solo/plugin.js"),
            format!("/plugin/solo/ui/{n}/1/plugin.js"),
            format!("/plugin/solo/ui/{n}/plugin.js"),
            format!("{at}plugin.js.map"),
            format!("{at}pane.css"),
            format!("{at}../taji-plugin.toml"),
            format!("{at}ui/plugin.tsx"),
            at.clone(),
            "/plugin/solo/.pane/plugin.js".into(),
            "/plugin/solo/ui/.pane/plugin.js".into(),
            format!("/plugin/other/ui/{n}/solo/plugin.js"),
        ] {
            let got = head(&path);
            assert_eq!(got[0], "HTTP/1.1 404 Not Found", "{path}: {got:?}");
        }
        assert_eq!(
            super::super::app::framing("frame/runtime/0/boot.js"),
            "Access-Control-Allow-Origin: *\r\n"
        );
        assert_eq!(
            super::super::app::framing("frame/runtime/0/runtime.css"),
            "Access-Control-Allow-Origin: *\r\n"
        );
    }

    #[test]
    fn a_transformed_panes_sheet_is_linked_after_the_runtimes_and_served_as_css() {
        let dir = tempfile::tempdir().unwrap();
        let registry = transformed(dir.path(), "solo", &["ui/levels.svg"]);
        let sheet = ".ox { color: red; }\n";
        for name in ["pane.css", "table.css"] {
            std::fs::write(dir.path().join("solo/.pane").join(name), sheet).unwrap();
        }
        let at = format!("/plugin/solo/ui/{}/solo/", nonce());
        let (frame, _) = page("solo/frame", O, O, &registry);
        let frame = String::from_utf8(frame.body).unwrap();
        assert!(
            frame.contains(&format!(
                r#"<link rel="stylesheet" href="/app/frame/runtime/0/runtime.css" crossorigin><link rel="stylesheet" href="{at}pane.css" crossorigin><script"#
            )),
            "{frame}"
        );
        let rest = format!("{at}pane.css");
        let (reply, head) = page(rest.strip_prefix("/plugin/").unwrap(), O, O, &registry);
        assert_eq!(
            (reply.status, reply.content_type, reply.body.as_slice()),
            (200, "text/css; charset=utf-8", sheet.as_bytes())
        );
        assert_eq!(
            head,
            "Cache-Control: no-store\r\nAccess-Control-Allow-Origin: *\r\n"
        );
        for name in ["table.css", "pane.css.map", "plugin.js.map"] {
            let rest = format!("solo/ui/{}/solo/{name}", nonce());
            assert_eq!(page(&rest, O, O, &registry).0.status, 404, "{name}");
        }
    }

    #[test]
    fn a_transformed_pane_with_no_packed_bundle_seats_and_its_row_carries_ui() {
        let dir = tempfile::tempdir().unwrap();
        let registry = transformed(dir.path(), "solo", &["ui/levels.svg"]);
        let rows = crate::plugin::tests::rows_of(&registry);
        assert_eq!(rows[0]["ui"]["frame"], "/plugin/solo/frame", "{rows}");
        let (frame, _) = page("solo/frame", O, O, &registry);
        let frame = String::from_utf8(frame.body).unwrap();
        assert!(
            frame.contains(r#"data-module="/plugin/solo/ui/"#),
            "{frame}"
        );
        assert!(!frame.contains("index.js"), "{frame}");
        assert!(!frame.contains("pane.css"), "no sheet, no link: {frame}");
    }

    #[test]
    fn a_declared_mark_is_served_as_an_image_and_nothing_else_is() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = windowed("solo", "mark = { file = \"ui/mark.svg\", optical = 1.1 }\n");
        let code = package(
            dir.path(),
            "solo",
            &manifest,
            &["ui/index.js", "ui/levels.svg", "ui/mark.svg"],
        );
        let (wake, _) = crate::data::wake_lanes();
        let registry = Registry::new(&wake, None);
        (registry.seat(of(&manifest), None, Some(&code), Default::default())).expect("seated");
        let (reply, head) = page("solo/mark", O, O, &registry);
        assert_eq!(
            (reply.status, reply.content_type, reply.body.as_slice()),
            (200, "image/svg+xml", &b"ui/mark.svg"[..])
        );
        assert!(
            head.contains("Content-Security-Policy: sandbox; default-src 'none'"),
            "{head}"
        );
        let rows = crate::plugin::tests::rows_of(&registry);
        crate::wire::answers::conforms(
            "GET",
            "/read/plugins",
            "",
            200,
            "application/json",
            &rows.to_string(),
        )
        .unwrap_or_else(|fault| panic!("{fault}"));
        let row = &rows[0];
        assert!(row["ui"]["frame"].is_string());
        assert_eq!(
            row["mark"],
            serde_json::json!({"src": "/plugin/solo/mark", "optical": 1.1})
        );
        assert_eq!(
            (&row["name"], &row["free"], &row["kind"]),
            (
                &serde_json::json!("Framed"),
                &serde_json::json!(false),
                &serde_json::json!("data")
            )
        );
        for path in ["solo/mark/", "nobody/mark", "solo/ui/mark.svg"] {
            assert_eq!(page(path, O, O, &registry).0.status, 404, "{path}");
        }
        // Enabled or not, a seated plugin's mark is its own.
        registry.unseat("solo");
        assert_eq!(page("solo/mark", O, O, &registry).0.status, 404);
    }

    #[test]
    fn a_declared_shot_is_served_by_its_index_enabled_or_not() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = windowed(
            "solo",
            "[details]\ntext = \"One.\\n\\nTwo.\"\nshots = [{ file = \"ui/shot-a.png\", caption = \"A\" }]\n",
        );
        let files = ["ui/index.js", "ui/levels.svg", "ui/shot-a.png"];
        let code = package(dir.path(), "solo", &manifest, &files);
        // No `[ui]`: its package directory is kept for its `[details]` alone.
        let plain = "id = \"plain\"\nname = \"Plain\"\nversion = \"0.1.0\"\n\n[details]\ntext = \"T\"\nshots = [{ file = \"ui/big.png\", caption = \"B\" }, { file = \"ui/gone.png\", caption = \"G\" }]\n";
        let plain_code = package(dir.path(), "plain", plain, &[]);
        let over = vec![0; usize::try_from(taji_plugin::SHOT_BYTES).unwrap() + 1];
        std::fs::write(plain_code.join("ui/big.png"), over).unwrap();
        let (wake, _) = crate::data::wake_lanes();
        let registry = Registry::new(&wake, None);
        let plugin = of(&manifest);
        (registry.seat(plugin.clone(), None, Some(&code), Default::default())).expect("seated");
        (registry.seat(of(plain), None, Some(&plain_code), Default::default())).expect("seated");
        // Compiled in: no package directory, so its declared shot is not served.
        let inside = "id = \"inside\"\nname = \"Inside\"\nversion = \"0.1.0\"\n\n[details]\ntext = \"T\"\nshots = [{ file = \"ui/shot-a.png\", caption = \"A\" }]\n";
        (registry.seat(of(inside), None, None, Default::default())).expect("seated");
        let bare = "id = \"bare\"\nname = \"Bare\"\nversion = \"0.1.0\"\n";
        (registry.seat(of(bare), None, None, Default::default())).expect("seated");
        plugin.off(true);
        assert_eq!(page("solo/frame", O, O, &registry).0.status, 404);
        let (reply, head) = page("solo/shot/0", O, O, &registry);
        assert_eq!(
            (reply.status, reply.content_type, reply.body.as_slice()),
            (200, "image/png", &b"ui/shot-a.png"[..])
        );
        assert_eq!(
            head,
            "Cache-Control: no-store\r\nContent-Security-Policy: sandbox; default-src 'none'\r\n"
        );
        let rows = crate::plugin::tests::rows_of(&registry);
        crate::wire::answers::conforms(
            "GET",
            "/read/plugins",
            "",
            200,
            "application/json",
            &rows.to_string(),
        )
        .unwrap_or_else(|fault| panic!("{fault}"));
        let details = |id: &str| {
            let row = (rows.as_array().unwrap().iter()).find(|row| row["id"] == id);
            row.unwrap()["details"].clone()
        };
        assert_eq!(
            details("solo"),
            serde_json::json!({"text": "One.\n\nTwo.", "shots": [{"src": "/plugin/solo/shot/0", "caption": "A"}]})
        );
        assert_eq!(
            details("inside"),
            serde_json::json!({"text": "T", "shots": []})
        );
        assert_eq!(details("bare"), serde_json::Value::Null);
        for path in [
            "solo/shot/1",
            "solo/shot/x",
            "solo/shot/",
            "solo/shot/+0",
            "solo/shot/0/",
            "solo/shot/../taji-plugin.toml",
            "solo/ui/shot-a.png",
            "bare/shot/0",
            "inside/shot/0",
            "nobody/shot/0",
            // Over 1 MiB, and a declared file its package lacks.
            "plain/shot/0",
            "plain/shot/1",
            "plain/frame",
        ] {
            assert_eq!(page(path, O, O, &registry).0.status, 404, "{path}");
        }
        registry.unseat("solo");
        assert_eq!(page("solo/shot/0", O, O, &registry).0.status, 404);
    }

    #[test]
    fn a_written_plugin_is_named_by_its_source_alone() {
        let dir = tempfile::tempdir().unwrap();
        // `solo` is the build's.
        let (registry, _) = solo(dir.path());
        let installed = crate::plugin::Origin {
            source: PluginSource::Installed,
            ..Default::default()
        };
        let written_at_two = crate::plugin::tests::written_at_two();
        for (id, origin) in [("mine", written_at_two), ("bought", installed)] {
            let manifest = windowed(id, "");
            let code = package(dir.path(), id, &manifest, &["ui/index.js", "ui/levels.svg"]);
            (registry.seat(of(&manifest), None, Some(&code), origin)).expect("seated");
        }
        for rest in [
            "mine/frame",
            "mine/frame?key=0",
            "mine/mark",
            "mine/ui/levels.svg",
            "mine/ui/n/1/plugin.js",
            "mine?key=0",
        ] {
            assert!(written(rest, &registry), "{rest}");
        }
        for rest in [
            "solo/frame",
            "bought/frame",
            "nobody/frame",
            "mine2/frame",
            "min/frame",
            "",
        ] {
            assert!(!written(rest, &registry), "{rest}");
        }
    }

    #[test]
    fn a_keyed_frame_links_its_files_under_its_key_and_drops_an_odd_one() {
        let dir = tempfile::tempdir().unwrap();
        let (registry, _) = solo(dir.path());
        let k = "0a".repeat(32);
        let o = "https://taji.tail-test.ts.net";
        for rest in [
            format!("solo/frame?key={k}"),
            format!("solo/frame?gl=1&key={k}"),
        ] {
            let (reply, head) = page(&rest, o, o, &registry);
            let body = String::from_utf8(reply.body).unwrap();
            for link in [
                format!(r#"href="/plugin/solo/ui/index.css?key={k}""#),
                format!(r#"src="/plugin/solo/ui/index.js?key={k}""#),
            ] {
                assert!(body.contains(&link), "{rest}: {body}");
            }
            assert!(!head.contains(&k), "never in a header: {head}");
            assert!(
                head.contains(&format!("script-src {o}/plugin/solo/ui/index.js;"))
                    && head.contains(&format!("frame-ancestors {o}\r\n")),
                "{head}"
            );
        }
        let upper = k.to_uppercase();
        let short = &k[1..];
        let encoded = k.replacen('0', "%30", 1);
        for odd in [
            format!("key={upper}"),
            format!("key={short}"),
            format!("key={k}&key={k}"),
            format!("key={encoded}"),
            format!("keys={k}"),
            "key=".to_string(),
        ] {
            assert_eq!(key(&format!("solo/frame?{odd}")), None, "{odd}");
            let (reply, _) = page(&format!("solo/frame?{odd}"), o, o, &registry);
            let body = String::from_utf8(reply.body).unwrap();
            assert!(!body.contains("?key="), "{odd}: {body}");
        }
        assert_eq!(
            key(&format!("solo/ui/index.js?gl=1&key={k}")),
            Some(k.as_str())
        );
        assert_eq!(key(&format!("solo/frame#?key={k}")), None);
        assert_eq!(key(&format!("solo/frame?key={k}#x")), Some(k.as_str()));
    }

    /// Without its own sheet the document names none.
    #[test]
    fn a_package_without_a_sheet_frames_none() {
        let dir = tempfile::tempdir().unwrap();
        let (registry, code) = solo(dir.path());
        std::fs::remove_file(code.join("ui/index.css")).unwrap();
        let (frame, _) = page("solo/frame", O, O, &registry);
        assert_eq!(frame.status, 200);
        let frame = String::from_utf8(frame.body).unwrap();
        assert!(frame.contains("/plugin/solo/ui/index.js"), "{frame}");
        assert!(!frame.contains("index.css"), "{frame}");
        assert_eq!(page("solo/ui/index.css", O, O, &registry).0.status, 404);
    }

    #[test]
    fn a_frame_is_served_while_its_plugin_is_seated_and_its_process_is_up() {
        let dir = tempfile::tempdir().unwrap();
        let (registry, _) = solo(dir.path());
        assert_eq!(page("solo/frame", O, O, &registry).0.status, 200);
        assert_eq!(page("solo/ui/index.js", O, O, &registry).0.status, 200);
        assert!(
            registry.unseat("solo").is_none(),
            "manifest-only: no process"
        );
        assert_eq!(registry.line(), "0 plugins, 0 enabled, 0 verbs");
        assert_eq!(page("solo/frame", O, O, &registry).0.status, 404);
        assert_eq!(page("solo/ui/index.js", O, O, &registry).0.status, 404);
    }

    const WALLS: &str = "fn shade(in: ShadeIn) -> vec4f {\n  return in.base;\n}\n";

    /// `gexy` hosted over its package: layer `gexy.walls` (custom renderer,
    /// shader) and `gexy.plain` (stock, none), and a `ui/other.js` no layer
    /// declares.
    fn layered(plugins: &Path, state: &Path) -> (Registry, std::path::PathBuf) {
        let manifest = r#"id = "gexy"
name = "Gexy"
version = "0.1.0"
taji = ">=0.4, <0.5"
[process]
run = ["bin"]
[[products]]
name = "levels"
description = "Levels."
shape = "values"
columns = [{ name = "ts_utc", type = "int" }, { name = "net", type = "float" }]
[[ui.layers]]
id = "gexy.walls"
label = "Walls"
product = "gexy.levels"
renderer = "ui/walls.js"
shader = "ui/walls.wgsl"
style = [{ name = "opacity", type = "float", default = 0.8, min = 0, max = 1 }]
[[ui.layers]]
id = "gexy.plain"
label = "Plain"
product = "gexy.levels"
renderer = "taji.levels"
"#;
        let dir = package(
            plugins,
            "gexy",
            manifest,
            &["bin", "ui/walls.js", "ui/other.js"],
        );
        std::fs::write(dir.join("ui/walls.wgsl"), WALLS).unwrap();
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.host(
            plugins,
            state,
            &Err(String::new()),
            &wake,
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        (registry, dir)
    }

    #[test]
    fn a_layers_shader_module_is_served_validated_each_request_and_a_failing_one_is_a_422() {
        let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (registry, dir) = layered(plugins.path(), state.path());
        let addr = super::super::tests::wire_over(Arc::new(registry));
        let request = |path: &str| format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n");
        let head = |path: &str| super::super::tests::head(addr, &request(path));
        let http = |path: &str| super::super::tests::http(addr, &request(path));
        let walls = "/plugin/gexy/shader/walls";
        let got = head(walls);
        assert_eq!(got[0], "HTTP/1.1 200 OK", "{got:?}");
        for field in ["Cache-Control: no-store", "Content-Type: application/json"] {
            assert!(got.iter().any(|line| line == field), "{field}: {got:?}");
        }
        assert!(
            !got.iter()
                .any(|line| line.starts_with("Content-Security-Policy")),
            "{got:?}"
        );
        let (status, body) = http(walls);
        let module: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            (status, &module["row"], &module["style"]),
            (
                200,
                &serde_json::json!(["net"]),
                &serde_json::json!(["opacity"])
            )
        );
        assert!(
            module["wrapper"]
                .as_str()
                .unwrap()
                .starts_with("fn layer_shade(")
        );
        let text = module["module"].as_str().unwrap();
        assert!(
            text.contains("struct ShadeIn") && text.ends_with(WALLS),
            "{text}"
        );

        let looped = "fn shade(in: ShadeIn) -> vec4f {\n  var c = in.base;\n  for (var i = 0; i < 4; i++) { c *= 0.9; }\n  return c;\n}\n";
        std::fs::write(dir.join("ui/walls.wgsl"), looped).unwrap();
        let got = head(walls);
        assert_eq!(got[0], "HTTP/1.1 422 Unprocessable Content", "{got:?}");
        for field in ["Cache-Control: no-store", "Content-Type: text/plain"] {
            assert!(got.iter().any(|line| line == field), "{field}: {got:?}");
        }
        assert_eq!(
            http(walls),
            (
                422,
                "line 3: loops are not allowed: the cost of a layer shader must be static. Unroll it, or compute the value in the backend and serve it as a column.".to_string()
            )
        );
        std::fs::write(dir.join("ui/walls.wgsl"), WALLS).unwrap();
        assert_eq!(http(walls).0, 200);

        for path in [
            "/plugin/gexy/shader/plain",
            "/plugin/gexy/shader/nobody",
            "/plugin/gexy/shader/",
            "/plugin/gexy/shader/walls/",
            "/plugin/gexy/shader/gexy.walls",
            "/plugin/nobody/shader/walls",
        ] {
            let got = head(path);
            assert_eq!(got[0], "HTTP/1.1 404 Not Found", "{path}: {got:?}");
            assert!(
                got.contains(&"Cache-Control: no-store".to_string()),
                "{path}"
            );
        }
    }

    #[test]
    fn a_custom_layers_document_and_builder_file_are_served_under_the_layer_policy() {
        let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (registry, _) = layered(plugins.path(), state.path());
        let registry = Arc::new(registry);
        let addr = super::super::tests::wire_over(registry.clone());
        let request = |path: &str| format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n");
        let head = |path: &str| super::super::tests::head(addr, &request(path));
        let http = |path: &str| super::super::tests::http(addr, &request(path));
        let o = format!("http://127.0.0.1:{}", addr.port());
        let csp = format!(
            "Content-Security-Policy: sandbox allow-scripts; default-src 'none'; script-src {o}/plugin/gexy/ui/walls.js; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors {o}"
        );
        let document = r#"<!doctype html><html lang="en"><head><meta charset="utf-8"></head><body><script src="/plugin/gexy/ui/walls.js"></script></body></html>"#;
        for (path, mime, body) in [
            (
                "/plugin/gexy/layer/walls",
                "text/html; charset=utf-8",
                document,
            ),
            ("/plugin/gexy/ui/walls.js", "text/javascript", "ui/walls.js"),
        ] {
            let got = head(path);
            assert_eq!(got[0], "HTTP/1.1 200 OK", "{path}: {got:?}");
            for field in [
                csp.as_str(),
                "Cache-Control: no-store",
                "X-Content-Type-Options: nosniff",
                &format!("Content-Type: {mime}"),
            ] {
                assert!(got.iter().any(|line| line == field), "{field}: {got:?}");
            }
            assert_eq!(http(path), (200, body.to_string()), "{path}");
        }
        let k = "0a".repeat(32);
        let (reply, policy) = page(&format!("gexy/layer/walls?key={k}"), O, O, &registry);
        let body = String::from_utf8(reply.body).unwrap();
        assert!(
            body.contains(&format!(r#"src="/plugin/gexy/ui/walls.js?key={k}""#)),
            "{body}"
        );
        assert!(!policy.contains(&k), "never in a header: {policy}");

        for path in [
            "/plugin/gexy/layer/plain",
            "/plugin/gexy/layer/other",
            "/plugin/gexy/layer/index",
            "/plugin/gexy/layer/walls/",
            "/plugin/gexy/layer/ui/walls.js",
            "/plugin/gexy/layer/",
            "/plugin/gexy/ui/other.js",
            "/plugin/gexy/ui/index.js",
            "/plugin/gexy/ui/walls.wgsl",
            "/plugin/nobody/layer/walls",
        ] {
            let got = head(path);
            assert_eq!(got[0], "HTTP/1.1 404 Not Found", "{path}: {got:?}");
            assert!(
                !got.iter()
                    .any(|line| line.starts_with("Content-Security-Policy")),
                "{path}"
            );
        }

        // A plugin that is not enabled serves none of its layers' parts.
        tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(registry.stop());
        for path in ["gexy/layer/walls", "gexy/ui/walls.js", "gexy/shader/walls"] {
            assert_eq!(page(path, O, O, &registry).0.status, 404, "{path}");
        }
    }

    #[test]
    fn a_plugin_whose_process_is_off_frames_nothing() {
        let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let manifest = windowed("framed", "\n[process]\nrun = [\"bin\"]\n");
        package(
            plugins.path(),
            "framed",
            &manifest,
            &["bin", "ui/index.js", "ui/levels.svg"],
        );
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.host(
            plugins.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        assert_eq!(page("framed/frame", O, O, &registry).0.status, 200);
        tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(registry.stop());
        assert_eq!(
            crate::plugin::tests::rows_of(&registry)[0]["reason"],
            "stopped"
        );
        assert_eq!(page("framed/frame", O, O, &registry).0.status, 404);
        assert_eq!(page("framed/ui/index.js", O, O, &registry).0.status, 404);
    }
}

#[cfg(all(test, unix))]
mod heavy_tests {
    use crate::install::tests::Rig;
    use crate::written::File;
    use crate::written::tests::heavy_routes::typescript_checkers;

    const TOML: &str = "id = \"mine\"\nname = \"Mine\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[[ui.panes]]\nkind = \"mine.board\"\nlabel = \"Board\"\n";
    const ENTRY: &str = "import { definePlugin, type PaneProps } from \"@taji/plugin\";\n\nfunction Board(p: PaneProps) {\n  return <p>{p.place}</p>;\n}\n\nexport default definePlugin({ id: \"mine\", panes: [{ kind: \"mine.board\", label: \"Board\", Body: Board }] });\n";

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_pane_only_written_version_seats_and_serves_its_modules() {
        let rig = Rig::new();
        typescript_checkers(&rig.state());
        let files = [("taji-plugin.toml", TOML), ("ui/plugin.tsx", ENTRY)]
            .map(|(path, text)| File {
                path: path.into(),
                text: text.into(),
            })
            .to_vec();
        let written = (rig.rt)
            .block_on(rig.installed.write("mine", None, files, "a note", None))
            .map(crate::wire::to_wire)
            .unwrap_or_else(|r| panic!("{}", String::from_utf8_lossy(&r.body)));
        assert_eq!(
            (&written["name"], &written["seated"]),
            (&serde_json::json!("mine@1"), &serde_json::json!(1)),
            "{written}"
        );
        let row = rig.row("mine").unwrap();
        assert_eq!(
            (&row["enabled"], &row["ui"]["frame"]),
            (
                &serde_json::json!(true),
                &serde_json::json!("/plugin/mine/frame")
            ),
            "{row}"
        );
        let entry = format!("/plugin/mine/ui/{}/1/plugin.js", super::nonce());
        let o = "http://127.0.0.1:7790";
        let (frame, _) = super::page("mine/frame", o, o, &rig.registry);
        let frame = String::from_utf8(frame.body).unwrap();
        assert!(
            frame.contains(&format!(r#"data-module="{entry}""#)),
            "{frame}"
        );
        let rest = entry.strip_prefix("/plugin/").unwrap();
        let (module, head) = super::page(rest, o, o, &rig.registry);
        assert_eq!(module.status, 200, "{head}");
        let code = String::from_utf8(module.body).unwrap();
        assert!(code.contains("react/jsx-runtime"), "{code}");
    }
}
