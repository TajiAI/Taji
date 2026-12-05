//! Tier 2: a plugin that is a process. A directory holding a
//! `taji-plugin.toml` with a `[process]` table ([`discover`]) becomes a
//! [`Hosted`], a `taji_plugin::Plugin` like any compiled-in one, so the
//! kernel's registry lists it, dispatches its verbs and derives its tools on
//! the one path: each verb is a call to its [`Process`] (`process`), each
//! node a read of what the process last `set`, each `[[kernel.indicators]]`
//! row's script read off its directory for the kernel to run ([`scripts`]),
//! each `skill` path's text read off it too ([`skills`]),
//! each `[[sources]]` row a hub source answered by `read` calls (`source`)
//! and streamed by one
//! `subscribe` set (`stream`), each `get` ask the kernel's [`Get`] and each
//! `stream` ask a feed on its [`Stream`] (`feed`) when its manifest reads the
//! product (`Manifest::reads`), and its `enabled()` the
//! process's status. A `[sign_in]` row's process is greeted with its login's
//! markers and reaches its hosts through its relay (`relay`). A `[process] python` row's script runs on Taji's own
//! interpreter (`python`). Confinement is `sandbox`'s; this crate names no
//! other `taji` crate but the seam.

mod feed;
pub mod process;
pub mod proxy;
pub mod python;
pub mod relay;
mod rows;
pub mod sandbox;
mod source;
mod stream;

use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
pub use feed::{FED_DEPTH, Fed, Stream, kind};
pub use process::{Asked, Process, Spec, reap};
pub use python::Runtime;
pub use rows::{Decoded, Kind, decode, stamp};
pub use sandbox::{Backend, Gate, Policy};
use serde_json::{Value, json};
pub use source::SERVED;
use taji_plugin::vendor::brokerage::{DataProduct, ProviderId};
use taji_plugin::vendor::{Facts, Span};
use taji_plugin::{Answers, Build, Call, Cx, Emit, Manifest, Plugin, Refusal, Verb, async_trait};

/// A process plugin as the registry holds it: its manifest, its process and
/// the last value it `set` on each declared node.
pub struct Hosted {
    manifest: Manifest,
    process: Process,
    nodes: Arc<Mutex<Nodes>>,
    /// Each `[[sources]]` row's facts and provider, in manifest order.
    sources: Vec<(&'static Facts, ProviderId)>,
    /// Its live reads' subs, where any row reads `live`.
    streams: Option<Arc<stream::Streams>>,
    /// Its `[sign_in]` login.
    signed: Option<Arc<source::Signed>>,
    /// Its `[[products]]`, as the kernel stamps and records them.
    owns: Arc<source::Owns>,
    asks: Asks,
    /// Each script indicator's name, source and test ([`scripts`]).
    scripts: Vec<(String, String, Option<String>)>,
    /// Each `skill` path and its text ([`skills`]).
    skill: Vec<(String, String)>,
    /// The bytes of its `mark` file ([`mark`]).
    mark: Option<Vec<u8>>,
}

/// The kernel's `GET /get/<product>?<query>` as a process may ask it: `(status, content_type, body)`.
pub type Get = Arc<
    dyn Fn(String, String) -> Pin<Box<dyn Future<Output = (u16, String, Vec<u8>)> + Send>>
        + Send
        + Sync,
>;

/// Last `set` value per declared node, and nodes with a [`Moved`] event
/// pending delivery to [`Plugin::on_event`].
#[derive(Default)]
struct Nodes {
    values: HashMap<String, Value>,
    pending: HashSet<String>,
}

/// What a process's asks reach in the kernel: its reads and its subscriptions.
#[derive(Clone)]
pub struct Asks {
    pub get: Get,
    pub stream: Stream,
}

/// A node the process set, framed `changed <path>` from the kernel's thread.
struct Moved(String);

struct Forward {
    process: Process,
    route: String,
    /// `answers = "changes"`: answered 202 at once, naming this node.
    changes: Option<Value>,
}

#[async_trait]
impl Verb for Forward {
    async fn call(&self, call: Call, _: &Cx) -> Result<Value, Refusal> {
        let body = json!({ "route": self.route, "bindings": call.bindings, "args": call.args });
        let Some(node) = &self.changes else {
            return self.process.call("verb", body).await;
        };
        let (process, route) = (self.process.clone(), self.route.clone());
        tokio::spawn(async move {
            if let Err(r) = process.call("verb", body).await {
                log::warn!("{route}: {} {}: {}", r.status, r.error, r.reason);
            }
        });
        Ok(json!({ "node": node }))
    }
}

impl Hosted {
    /// The process, for the kernel to stop at quit.
    #[must_use]
    pub fn process(&self) -> &Process {
        &self.process
    }

    /// `forget` forgets its `[sign_in]` login in the kernel's table once its
    /// token url refuses a refresh; set once, before its first seat.
    pub fn forget_with(&self, forget: impl Fn() + Send + Sync + 'static) {
        if let Some(signed) = &self.signed {
            let _ = signed.forget.set(Box::new(forget));
        }
    }
}

impl Plugin for Hosted {
    fn manifest(&self) -> Manifest {
        self.manifest.clone()
    }

    fn build(&self, b: &mut Build) {
        let first = self.manifest.nodes.first().map(|n| json!(n.path));
        for v in &self.manifest.verbs {
            let changes =
                (v.answers == Answers::Changes).then(|| first.clone().unwrap_or_default());
            b.verb(
                &v.route,
                Forward {
                    process: self.process.clone(),
                    route: v.route.clone(),
                    changes,
                },
            );
        }
        for n in &self.manifest.nodes {
            let (nodes, path) = (self.nodes.clone(), n.path.clone());
            b.node(&n.path, move |_| {
                let nodes = nodes.lock().unwrap_or_else(|e| e.into_inner());
                Some(Ok(nodes.values.get(&path).cloned().unwrap_or(Value::Null)))
            });
        }
        for (name, source, test) in &self.scripts {
            b.script(name, source.clone(), test.clone().map(Into::into));
        }
        for (path, text) in &self.skill {
            b.skill(path, text.clone());
        }
        if let Some(bytes) = &self.mark {
            b.mark(bytes.clone());
        }
        let declared: HashSet<String> =
            self.manifest.nodes.iter().map(|n| n.path.clone()).collect();
        let (nodes, post, id) = (self.nodes.clone(), b.post.clone(), self.manifest.id.clone());
        let warned = Mutex::new(HashSet::new());
        self.process.on_message(move |kind, msg| {
            if matches!(kind, "push" | "end" | "shut") {
                return;
            }
            let node = msg["node"].as_str().unwrap_or_default().to_string();
            if kind != "set" || !declared.contains(&node) {
                let said = format!("{kind} {node}");
                if warned
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(said.clone())
                {
                    log::warn!("plugin {id}: dropped `{said}`: not a `set` of a declared node");
                }
                return;
            }
            let post_moved = {
                let mut nodes = nodes.lock().unwrap_or_else(|e| e.into_inner());
                nodes.values.insert(node.clone(), msg["value"].clone());
                nodes.pending.insert(node.clone())
            };
            if post_moved {
                post.post(Moved(node));
            }
        });
        let (manifest, get, owns) = (
            self.manifest.clone(),
            self.asks.get.clone(),
            self.owns.clone(),
        );
        self.process
            .on_ask(move |kind, body| asked(&manifest, &get, &owns, &kind, &body));
        let (manifest, stream) = (self.manifest.clone(), self.asks.stream.clone());
        self.process.on_stream(move |product, query, every| {
            granted(&manifest, product, query)?;
            stream(product.into(), query.into(), every)
        });
        for (&(facts, provider), decl) in self.sources.iter().zip(&self.manifest.sources) {
            let (process, streams) = (self.process.clone(), self.streams.clone());
            let (signed, owns) = (self.signed.clone(), self.owns.clone());
            let live = (facts.reads.iter())
                .any(|&(_, product, span)| (product, span) == (DataProduct::Bars, Span::Live));
            let bars = (facts.reads.iter())
                .any(|&(_, product, _)| product == DataProduct::Bars)
                .then(|| {
                    let (intervals, adjustment) =
                        source::bars_table(&decl.id, decl).expect("facts() held the bars table");
                    Arc::new(source::Bars {
                        process: process.clone(),
                        provider,
                        intervals,
                        adjustment,
                        streams: streams.clone().filter(|_| live),
                    })
                });
            b.source(move || source::Remote {
                process: process.clone(),
                facts,
                provider,
                streams: streams.clone(),
                sign_in: signed.clone(),
                bars: bars.clone(),
                owns: owns.clone(),
            });
        }
    }

    fn enabled(&self) -> Result<(), String> {
        self.process.status()
    }

    fn on_event(&self, event: &dyn Any, emit: &mut Emit) {
        if let Some(Moved(path)) = event.downcast_ref() {
            // Clear pending before emitting so a concurrent `set` posts a fresh `Moved`.
            self.nodes
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .pending
                .remove(path);
            emit.changed(path.clone());
        }
    }
}

const ARROW: &str = "application/vnd.apache.arrow.stream";

/// A `get` ask within `manifest`'s reads, pinning no other source and forcing
/// no vendor fetch (`refresh`, `wait`, `first`), answered with the kernel's reply:
/// 2xx `{status, content_type, body_b64}` (or `{rows, knowable_utc, spot?, scope?}`
/// with `rows: true`), else the reply's own refusal. A 2xx is consumed by
/// each `read` call open ([`source::Owns::consumed`]).
fn asked(
    manifest: &Manifest,
    get: &Get,
    owns: &Arc<source::Owns>,
    kind: &str,
    body: &Value,
) -> Asked {
    let refused = |r: Refusal| -> Asked { Box::pin(std::future::ready(Err(r))) };
    if kind != "get" {
        return refused(process::unknown_ask(kind));
    }
    let (Some(product), Some(query)) = (body["product"].as_str(), body["query"].as_str()) else {
        return refused(Refusal::new(
            400,
            "bad_ask",
            "a get is {product, query}, two strings",
        ));
    };
    let want_rows = match body.get("rows") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => {
            return refused(Refusal::new(
                400,
                "bad_ask",
                "get's `rows` must be a boolean",
            ));
        }
    };
    if let Err(r) = granted(manifest, product, query) {
        return refused(r);
    }
    let at = match rows::at(query) {
        Ok(at) => at,
        Err(why) => return refused(Refusal::new(400, "bad_ask", why)),
    };
    let (product_name, owns) = (product.to_owned(), owns.clone());
    let reply = get(product.into(), query.into());
    Box::pin(async move {
        let (status, content_type, body) = reply.await;
        if (200..300).contains(&status) {
            let knowable_utc = rows::knowable(at, source::now_s());
            let inputs = rows::inputs(&product_name, &content_type, &body);
            if want_rows {
                let media = content_type.split(';').next().map_or("", str::trim);
                if media != ARROW {
                    return Err(Refusal::new(
                        400,
                        "bad_ask",
                        format!(
                            "`{product_name}` answers `{media}`, not Arrow: drop `rows` to read it"
                        ),
                    ));
                }
                let decoded =
                    rows::decode(&body).map_err(|why| Refusal::new(502, "bad_reply", why))?;
                let mut ok = json!({ "rows": decoded.rows, "knowable_utc": knowable_utc });
                if let Some(spot) = decoded.spot {
                    ok["spot"] = Value::String(spot);
                }
                if let Some(scope) = decoded.scope {
                    ok["scope"] = scope;
                }
                if !process::fits(&ok, 0) {
                    return Err(process::too_large());
                }
                owns.consumed(knowable_utc, inputs.as_deref());
                return Ok(ok);
            }
            let mut ok = json!({ "status": status, "content_type": content_type, "body_b64": "" });
            // Its line's length is known before the body is encoded: 4 per 3 bytes, padded.
            if !process::fits(&ok, body.len().div_ceil(3) * 4) {
                return Err(process::too_large());
            }
            ok["body_b64"] = base64::engine::general_purpose::STANDARD
                .encode(body)
                .into();
            owns.consumed(knowable_utc, inputs.as_deref());
            return Ok(ok);
        }
        let said = serde_json::from_slice::<Value>(&body).unwrap_or_default();
        match (said["error"].as_str(), said["reason"].as_str()) {
            (Some(error), Some(reason)) if (400..600).contains(&status) => {
                Err(Refusal::new(status, error, reason))
            }
            _ => Err(Refusal::new(
                502,
                "bad_reply",
                format!("the read answered {status} with no refusal body"),
            )),
        }
    })
}

/// `403 not_granted` unless `manifest` reads `product` and `query` pins no
/// source but its own and forces no vendor fetch.
fn granted(manifest: &Manifest, product: &str, query: &str) -> Result<(), Refusal> {
    if !manifest.reads(product) {
        return Err(Refusal::new(
            403,
            "not_granted",
            format!(
                "{}'s manifest does not grant reads of `{product}`: add it to [grants] reads",
                manifest.id
            ),
        ));
    }
    let own = |id: &str| manifest.sources.iter().any(|source| source.id == id);
    // Keys as the kernel's `Words` reads them: split at the first `=`, never unescaped.
    for (key, value) in query.split('&').filter_map(|pair| pair.split_once('=')) {
        let reason = match key {
            "provider" if !value.is_empty() && !own(value) => {
                format!("{} may pin only its own source", manifest.id)
            }
            "refresh" | "wait" | "first" => format!(
                "{} may not ask {key}: the kernel paces its vendors",
                manifest.id
            ),
            _ => continue,
        };
        return Err(Refusal::new(403, "not_granted", reason));
    }
    Ok(())
}

/// What [`discover`] found in one directory: a plugin to admit, or the
/// sentence its row is refused with (`None`: no manifest parsed, so no row).
pub type Found = Result<Hosted, (Option<Box<Manifest>>, String)>;

/// Every `<dir>/*/taji-plugin.toml`, by sorted path. `gate` runs once, and
/// only once a `[process]` manifest is found; its `Err` refuses each. A
/// `[process] python` row runs on `python`, whose `Err` refuses it. `asks`
/// answers each admitted process's asks.
pub fn discover(
    dir: &Path,
    state_dir: &Path,
    python: &Result<Runtime, String>,
    gate: impl FnOnce() -> Gate,
    asks: Asks,
) -> Vec<Found> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.join("taji-plugin.toml").is_file())
        .collect();
    dirs.sort();
    let (mut run, mut ran) = (Some(gate), None);
    dirs.iter()
        .map(|code| {
            load(code, state_dir, python, &asks, false, || {
                ran.get_or_insert_with(|| run.take().expect("the gate runs once")())
                    .clone()
            })
        })
        .collect()
}

/// The process plugin whose package is `code`, made as [`discover`] makes
/// each, idle: `gate` runs once its manifest is a `[process]` one with
/// nothing else refused. An `installed` one's hosts are held to
/// [`proxy::Hosts::installed`], and its proxy to [`sandbox::installed_proxied`].
pub fn load(
    code: &Path,
    state_dir: &Path,
    python: &Result<Runtime, String>,
    asks: &Asks,
    installed: bool,
    gate: impl FnOnce() -> Gate,
) -> Found {
    let path = code.join("taji-plugin.toml");
    let manifest = std::fs::read_to_string(&path)
        .map_err(|e| e.to_string())
        .and_then(|text| Manifest::try_parse(&text))
        .map_err(|e| (None, format!("{}: {e}", path.display())))?;
    let Some(decl) = manifest.process.clone() else {
        return Err((
            Some(Box::new(manifest)),
            "its taji-plugin.toml has no [process] table: under TAJI_PLUGINS a plugin runs as a process".into(),
        ));
    };
    let sources: Vec<_> = match (manifest.sources.iter())
        .map(|decl| source::facts(&manifest, decl))
        .collect()
    {
        Ok(sources) => sources,
        Err(why) => return Err((Some(Box::new(manifest)), why)),
    };
    let resolved = program(code, &decl.run[0]).and_then(|program| {
        let code = process::real(code).map_err(|e| format!("{}: {e}", code.display()))?;
        let Some(declared) = &decl.python else {
            let argv = std::iter::once(program.to_string_lossy().into_owned());
            return Ok((
                argv.chain(decl.run[1..].iter().cloned()).collect(),
                code,
                None,
            ));
        };
        let rt = python.clone()?;
        let lock = (declared.lock.as_deref())
            .map(|lock| inside(&code, lock, "[process] `python.lock`"))
            .transpose()?;
        let argv = rt.argv(&program.to_string_lossy());
        let python = Some((rt, lock));
        Ok((
            argv.into_iter()
                .chain(decl.run[1..].iter().cloned())
                .collect(),
            code,
            python,
        ))
    });
    let (argv, code, python) = match resolved {
        Ok(resolved) => resolved,
        Err(why) => return Err((Some(Box::new(manifest)), why)),
    };
    let hosts = &manifest.grants.net.hosts;
    let parsed = if installed {
        proxy::Hosts::installed(hosts)
    } else {
        proxy::Hosts::parse(hosts)
    };
    if let Err(why) = parsed {
        return Err((Some(Box::new(manifest)), why));
    }
    let (scripts, skill, mark) = match scripts(&code, &manifest)
        .and_then(|s| Ok((s, skills(&code, &manifest)?, mark(&code, &manifest)?)))
    {
        Ok(read) => read,
        Err(why) => return Err((Some(Box::new(manifest)), why)),
    };
    let signed = manifest
        .sign_in
        .as_ref()
        .map(|decl| Arc::new(source::Signed::new(decl)));
    let relay = match (&manifest.sign_in, &signed) {
        (Some(decl), Some(signed)) => match relay(decl, signed, installed) {
            Ok(relay) => Some(Arc::new(relay)),
            Err(why) => return Err((Some(Box::new(manifest)), why)),
        },
        _ => None,
    };
    let proxied = installed && (!hosts.is_empty() || manifest.sign_in.is_some());
    let gate = gate().and_then(|backend| {
        if proxied {
            sandbox::installed_proxied(backend)
        } else {
            Ok(backend)
        }
    });
    if let Err(why) = &gate {
        return Err((Some(Box::new(manifest)), why.clone()));
    }
    let spec = Spec {
        id: manifest.id.clone(),
        argv,
        code,
        home: state_dir.join("plugins").join(&manifest.id),
        call_timeout: Duration::from_secs(decl.call_timeout_s),
        hosts: manifest.grants.net.hosts.clone(),
        installed,
        relay,
        read: Vec::new(),
        env: Vec::new(),
        python,
    };
    let process = Process::new(spec, &gate);
    if let Some(signed) = signed.clone() {
        let _ = signed.process.set(process.clone());
        process.greet(move || signed.hello());
    }
    let live = |(facts, _): &(&Facts, ProviderId)| {
        (facts.reads.iter()).any(|&(_, _, span)| span == Span::Live)
    };
    let owns = Arc::new(source::Owns::new(&manifest));
    Ok(Hosted {
        streams: sources
            .iter()
            .any(live)
            .then(|| stream::Streams::new(process.clone(), &manifest.id, owns.clone())),
        process,
        manifest,
        nodes: Arc::default(),
        sources,
        signed,
        owns,
        asks: asks.clone(),
        scripts,
        skill,
        mark,
    })
}

/// The relay `decl` lets its process send through, on `signed`'s login.
fn relay(
    decl: &taji_plugin::SignInDecl,
    signed: &Arc<source::Signed>,
    installed: bool,
) -> Result<relay::Relay, String> {
    let (held, refused) = (signed.clone(), signed.clone());
    Ok(relay::Relay {
        login: Arc::new(move || held.login()),
        hosts: if installed {
            proxy::Hosts::installed_sign_in(&decl.hosts)?
        } else {
            proxy::Hosts::sign_in(&decl.hosts)?
        },
        seal: (decl.seal.iter())
            .map(|s| (s.url.clone(), s.fields.clone()))
            .collect(),
        posts: decl.posts.clone(),
        token: decl.token.clone(),
        refused: Arc::new(move |id, why| {
            log::warn!("plugin login {id}: {why}");
            refused.refused(id, &why);
        }),
        ping: relay::PING,
    })
}

/// `run[0]` inside `code`, resolved ([`inside`]). On Windows a `run[0]` not
/// ending `.exe` is `<run[0]>.exe` when that file is there, as
/// `CreateProcessW` finds it, so one manifest serves every OS.
fn program(code: &Path, run0: &str) -> Result<PathBuf, String> {
    #[cfg(windows)]
    {
        let exe = format!("{run0}.exe");
        let real = process::real(code).map_err(|e| format!("{}: {e}", code.display()))?;
        // A `run[0]` that climbs or is absolute is refused as the manifest wrote it.
        if relative(run0).is_ok()
            && !run0.to_ascii_lowercase().ends_with(".exe")
            && real.join(&exe).is_file()
        {
            return inside(code, &exe, "[process] `run[0]`");
        }
    }
    inside(code, run0, "[process] `run[0]`")
}

/// `raw` as a relative path that never climbs: the rule for every file a
/// package names, and for every entry its artifact unpacks.
///
/// # Errors
/// `raw` absolute, holding `..`, or naming no file.
pub fn relative(raw: &str) -> Result<PathBuf, String> {
    let mut out = PathBuf::new();
    for c in Path::new(raw).components() {
        match c {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            Component::ParentDir => return Err(format!("`{raw}` climbs out with `..`")),
            Component::RootDir | Component::Prefix(_) => {
                return Err(format!("`{raw}` is absolute"));
            }
        }
    }
    if out.as_os_str().is_empty() {
        return Err(format!("`{raw}` names no file"));
    }
    Ok(out)
}

/// `rel` inside `code`, resolved: [`relative`], and never a link out.
fn inside(code: &Path, rel: &str, named: &str) -> Result<PathBuf, String> {
    let outside = || format!("{named} `{rel}` is outside its directory");
    let path = relative(rel).map_err(|_| outside())?;
    let code = process::real(code).map_err(|e| format!("{}: {e}", code.display()))?;
    let real = process::real(&code.join(path)).map_err(|e| format!("{named} `{rel}`: {e}"))?;
    if real.starts_with(&code) {
        Ok(real)
    } else {
        Err(outside())
    }
}

/// `m`'s `[[products]]` registered, as seating its sources does.
///
/// # Errors
/// [`DataProduct::register`]'s.
pub fn register_products(m: &Manifest) -> Result<(), String> {
    (m.products.iter()).try_for_each(|decl| source::product(m, decl).map(drop))
}

/// Each `[[kernel.indicators]]` row with `source`: its name, and its
/// script's and test's text, read inside `code`.
///
/// # Errors
/// A file outside `code` or not read.
pub fn scripts(code: &Path, m: &Manifest) -> Result<Vec<(String, String, Option<String>)>, String> {
    let rows = (m.indicators.iter()).filter_map(|i| Some((i, i.source.as_deref()?)));
    rows.map(|(i, source)| {
        let read = |rel: &str, key: &str| {
            let named = format!("[[kernel.indicators]] {} `{key}`", i.name);
            let path = inside(code, rel, &named)?;
            std::fs::read_to_string(path).map_err(|e| format!("{named} `{rel}`: {e}"))
        };
        let test = (i.test.as_deref()).map(|t| read(t, "test")).transpose()?;
        Ok((i.name.clone(), read(source, "source")?, test))
    })
    .collect()
}

/// The bytes of `m`'s `mark` file, read inside `code`.
///
/// # Errors
/// A file outside `code` or not read.
pub fn mark(code: &Path, m: &Manifest) -> Result<Option<Vec<u8>>, String> {
    (m.mark.as_ref())
        .map(|decl| {
            let path = inside(code, &decl.file, "`mark`")?;
            std::fs::read(path).map_err(|e| format!("`mark` `{}`: {e}", decl.file))
        })
        .transpose()
}

/// Each `skill` path of `m` and its text, read inside `code`.
///
/// # Errors
/// A file outside `code` or not read.
pub fn skills(code: &Path, m: &Manifest) -> Result<Vec<(String, String)>, String> {
    (m.skill.iter())
        .map(|rel| {
            let path = inside(code, rel, "`skill`")?;
            let text =
                std::fs::read_to_string(path).map_err(|e| format!("`skill` `{rel}`: {e}"))?;
            Ok((rel.clone(), text))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use taji_plugin::MAX_LINE;

    use super::*;

    /// A granted `get` answered 200 with a body of `len` bytes.
    fn replied(len: usize) -> Result<Value, Refusal> {
        let manifest = Manifest::parse(
            "id = \"p\"\nname = \"P\"\nversion = \"0.1.0\"\n\n[grants]\nreads = [\"bars\"]\n",
        );
        let get: Get = Arc::new(move |_, _| {
            Box::pin(async move {
                (
                    200,
                    "application/vnd.apache.arrow.stream".into(),
                    vec![0; len],
                )
            })
        });
        let body = json!({ "product": "bars", "query": "" });
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(asked(&manifest, &get, &Arc::default(), "get", &body))
    }

    /// `query` asked by plugin `p`, which serves the source `p` and grants `bars`
    /// (`sourceless`: no source), and whether the kernel's door was reached.
    fn pinned(query: &str, sourceless: bool) -> Result<(), String> {
        let source = "\n[process]\nrun = [\"p\"]\n\n[[sources]]\nid = \"p\"\nreads = [{ class = \"index\", product = \"quotes\", span = \"live\", delay_s = 0 }]\n";
        let manifest = Manifest::parse(&format!(
            "id = \"p\"\nname = \"P\"\nversion = \"0.1.0\"\n{}\n[grants]\nreads = [\"bars\"]\n",
            if sourceless { "" } else { source }
        ));
        let reached = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let seen = reached.clone();
        let get: Get = Arc::new(move |_, _| {
            seen.store(true, std::sync::atomic::Ordering::Relaxed);
            Box::pin(async { (200, "text/plain".into(), Vec::new()) })
        });
        let body = json!({ "product": "bars", "query": query });
        let answer = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(asked(&manifest, &get, &Arc::default(), "get", &body));
        let reached = reached.load(std::sync::atomic::Ordering::Relaxed);
        match answer {
            Ok(_) => {
                assert!(reached, "{query}");
                Ok(())
            }
            Err(r) => {
                assert!(!reached, "{query}: the door is never called");
                assert_eq!((r.status, r.error.as_str()), (403, "not_granted"));
                Err(r.reason)
            }
        }
    }

    #[test]
    fn a_process_pins_only_its_own_source() {
        for query in [
            "symbols=equity:AAPL",
            "symbols=equity:AAPL&provider=p",
            "symbols=equity:AAPL&provider=",
            "provider",
        ] {
            assert_eq!(pinned(query, false), Ok(()), "{query}");
        }
        for query in [
            "symbols=equity:AAPL&provider=q",
            "provider=p-other",
            "provider=p&provider=q",
            "provider=q&symbols=equity:AAPL",
            "provider=p%2Dother",
        ] {
            assert_eq!(
                pinned(query, false),
                Err("p may pin only its own source".into()),
                "{query}"
            );
        }
        assert_eq!(
            pinned("provider=p", true),
            Err("p may pin only its own source".into()),
            "a plugin with no source has none to pin"
        );
        assert_eq!(pinned("symbols=equity:AAPL", true), Ok(()));
    }

    #[test]
    fn a_process_forces_no_vendor_fetch() {
        for key in ["refresh", "wait", "first"] {
            for query in [
                format!("symbols=equity:AAPL&{key}=1"),
                format!("{key}=true&provider=p"),
                format!("{key}=0"),
            ] {
                assert_eq!(
                    pinned(&query, false),
                    Err(format!("p may not ask {key}: the kernel paces its vendors")),
                    "{query}"
                );
            }
        }
        assert_eq!(pinned("symbols=equity:AAPL&refreshed=1", false), Ok(()));
    }

    #[test]
    fn a_reply_over_the_line_is_refused_from_its_length() {
        let r = replied(MAX_LINE / 4 * 3).unwrap_err();
        assert_eq!(
            (r.status, r.error.as_str()),
            (413, "too_large"),
            "{}",
            r.reason
        );
        let ok = replied(MAX_LINE / 4 * 3 - 300).unwrap();
        let line = json!({ "ask": u64::MAX, "ok": ok }).to_string();
        assert!(line.len() <= MAX_LINE, "{}", line.len());
    }
}
