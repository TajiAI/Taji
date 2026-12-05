//! A plugin's framed window half: `GET /plugin/<id>/frame`, the document it
//! runs in, and `GET /plugin/<id>/ui/<file>`, the files of its package that
//! document loads, `GET /plugin/<id>/mark`, the logo it declares, and its
//! chart layers' halves: `GET /plugin/<id>/layer/<name>`, the document a
//! custom builder runs in, and `GET /plugin/<id>/shader/<word>`, a layer's
//! shader module. No token: no answer holds a secret, and the policy each
//! document carries gives it an opaque origin, no token and no network. The
//! phone's door answers them under a live session's frame [`key`] alone.
//! Never under `/app/`, whose policy is the page's.

use std::path::Path;

use super::Reply;
use crate::plugin::Registry;

/// `GET /plugin/<rest>`: `<id>/frame` the document, `<id>/ui/<file>` one of
/// index.js, index.css, a declared icon or a declared layer renderer;
/// `<id>/layer/<name>` the document a layer renderer `ui/<name>.js` runs in;
/// `<id>/shader/<word>` that layer's shader module; 404 otherwise. Beside the
/// answer, the head fields it carries: `no-store`, on a 200 document or file
/// its policy (the layer's for a renderer and its document), and on the sheet
/// CORS, so the frame's opaque origin reads its rules. `origin` is the
/// door's, never the request's `Host`.
pub fn page(rest: &str, origin: &str, plugins: &Registry) -> (Reply, String) {
    let no_store = "Cache-Control: no-store\r\n".to_string();
    let path = rest.split(['?', '#']).next().unwrap_or_default();
    let Some((id, asked)) = path.split_once('/') else {
        return (super::no_route(), no_store);
    };
    if asked == "mark" {
        return mark(id, plugins);
    }
    let Some((code, manifest)) = plugins.ui(id) else {
        return (super::no_route(), no_store);
    };
    if let Some(word) = asked.strip_prefix("shader/") {
        return (shader(id, word, &code, &manifest), no_store);
    }
    let renderers = (manifest.ui.iter())
        .flat_map(|ui| &ui.layers)
        .map(|layer| layer.renderer.as_str());
    let held = key(rest);
    // The policy's script: a layer renderer's `ui/<name>.js`, else the frame's own.
    let (reply, layer) = if asked == "frame" {
        let reply = Reply {
            status: 200,
            content_type: "text/html; charset=utf-8",
            body: document(id, &code, held, None).into_bytes(),
            pending: None,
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
            })
        });
        (reply, layer)
    };
    match reply {
        Some(reply) => {
            let policy = format!("Content-Security-Policy: {}\r\n", csp(id, origin, layer));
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
    };
    let policy =
        "Content-Security-Policy: sandbox; default-src 'none'; style-src 'unsafe-inline'\r\n";
    (reply, no_store + policy)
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

/// The frame's policy: sandboxed to an opaque origin with scripts, its own
/// script and sheets, its own mark, Taji's frame sheet and logos, no connection, and framed
/// only by the page, at `o`, the door's origin; a path's source ignores the
/// query, so the key stays out of it. Chromium implements no `webrtc`
/// directive, so none is named; the window holds WebRTC, a phone's browser
/// does not. A layer renderer's (`layer`, its `ui/<name>.js`) is that script
/// alone.
fn csp(id: &str, o: &str, layer: Option<&str>) -> String {
    let tail =
        format!("connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors {o}");
    if let Some(file) = layer {
        return format!(
            "sandbox allow-scripts; default-src 'none'; script-src {o}/plugin/{id}/{file}; {tail}"
        );
    }
    let ui = format!("{o}/plugin/{id}/ui/");
    let logo = super::app::LOGO;
    format!(
        "sandbox allow-scripts; default-src 'none'; script-src {ui}index.js; style-src {o}/app/frame/kit.css {ui}index.css 'unsafe-inline'; img-src {ui} {o}/plugin/{id}/mark {o}/app/{logo} data: blob:; font-src data:; {tail}"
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
        let registry = Registry::new(&wake);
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
        let registry = Registry::new(&wake);
        (registry.seat(of(&manifest), None, Some(&code), Default::default())).expect("seated");
        let (reply, head) = page("solo/mark", O, &registry);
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
            assert_eq!(page(path, O, &registry).0.status, 404, "{path}");
        }
        // Enabled or not, a seated plugin's mark is its own.
        registry.unseat("solo");
        assert_eq!(page("solo/mark", O, &registry).0.status, 404);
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
            let (reply, head) = page(&rest, o, &registry);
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
            let (reply, _) = page(&format!("solo/frame?{odd}"), o, &registry);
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
        let (frame, _) = page("solo/frame", O, &registry);
        assert_eq!(frame.status, 200);
        let frame = String::from_utf8(frame.body).unwrap();
        assert!(frame.contains("/plugin/solo/ui/index.js"), "{frame}");
        assert!(!frame.contains("index.css"), "{frame}");
        assert_eq!(page("solo/ui/index.css", O, &registry).0.status, 404);
    }

    #[test]
    fn a_frame_is_served_while_its_plugin_is_seated_and_its_process_is_up() {
        let dir = tempfile::tempdir().unwrap();
        let (registry, _) = solo(dir.path());
        assert_eq!(page("solo/frame", O, &registry).0.status, 200);
        assert_eq!(page("solo/ui/index.js", O, &registry).0.status, 200);
        assert!(
            registry.unseat("solo").is_none(),
            "manifest-only: no process"
        );
        assert_eq!(registry.line(), "0 plugins, 0 enabled, 0 verbs");
        assert_eq!(page("solo/frame", O, &registry).0.status, 404);
        assert_eq!(page("solo/ui/index.js", O, &registry).0.status, 404);
    }

    const WALLS: &str = "fn shade(in: ShadeIn) -> vec4f {\n  return in.base;\n}\n";

    /// `gexy` hosted over its package: layer `gexy.walls` (custom renderer,
    /// shader) and `gexy.plain` (stock, none), and a `ui/other.js` no layer
    /// declares.
    #[cfg(debug_assertions)]
    fn layered(plugins: &Path, state: &Path) -> (Registry, std::path::PathBuf) {
        let manifest = r#"id = "gexy"
name = "Gexy"
version = "0.1.0"
taji = ">=0.1, <0.2"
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
            || Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default()),
        );
        (registry, dir)
    }

    #[test]
    #[cfg(debug_assertions)]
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
    #[cfg(debug_assertions)]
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
        let (reply, policy) = page(&format!("gexy/layer/walls?key={k}"), O, &registry);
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
            assert_eq!(page(path, O, &registry).0.status, 404, "{path}");
        }
    }

    #[test]
    #[cfg(debug_assertions)]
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
            || Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default()),
        );
        assert_eq!(page("framed/frame", O, &registry).0.status, 200);
        tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(registry.stop());
        assert_eq!(
            crate::plugin::tests::rows_of(&registry)[0]["reason"],
            "stopped"
        );
        assert_eq!(page("framed/frame", O, &registry).0.status, 404);
        assert_eq!(page("framed/ui/index.js", O, &registry).0.status, 404);
    }
}
