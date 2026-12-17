//! [`Worker::direct`](crate::Worker::direct): the worker as an unconfined
//! child, its stdio the protocol. Its stderr is the caller's; dropping the
//! last handle kills it.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::{BoxFuture, LOCK, Run, boot, env_name};

const PROTOCOL: &str = "taji-plugin/1";

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>>;

pub(crate) struct Direct {
    child: Mutex<Child>,
    stdin: Mutex<ChildStdin>,
    pending: Pending,
    next: AtomicU64,
    data: PathBuf,
}

impl Direct {
    pub(crate) fn start(
        home: &Path,
        env: &[(String, String)],
        data: &Path,
    ) -> Result<Self, String> {
        crate::check(home)?;
        std::fs::create_dir_all(data).map_err(|e| format!("{}: {e}", data.display()))?;
        let argv = boot(home, "--worker");
        let site = home.join("envs").join(env_name(LOCK.as_bytes()));
        let mut child = Command::new(&argv[0])
            .args(&argv[1..])
            .env("HOME", data)
            .env("TAJI_PLUGIN", "direct")
            .env("TAJI_SITE", site)
            .envs(env.iter().map(|(k, v)| (k, v)))
            .current_dir(data)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("{}: {e}", argv[0]))?;
        let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err("no stdio pipe".into());
        };
        let mut lines = BufReader::new(stdout).lines();
        let hello = lines.next().and_then(Result::ok).unwrap_or_default();
        if serde_json::from_str::<Value>(&hello)
            .ok()
            .is_none_or(|h| h["hello"] != PROTOCOL)
        {
            let _ = child.kill();
            return Err(format!("its first line is not its hello: {hello}"));
        }
        writeln!(stdin, "{}", json!({ "hello": PROTOCOL })).map_err(|e| e.to_string())?;
        let pending = Pending::default();
        let answers = pending.clone();
        // At its end every sender left drops, answering its caller that it exited.
        std::thread::spawn(move || {
            for line in lines.map_while(Result::ok) {
                let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                let sender = msg["id"].as_u64().and_then(|id| lock(&answers).remove(&id));
                if let Some(tx) = sender {
                    let _ = tx.send(msg);
                }
            }
            lock(&answers).clear();
        });
        Ok(Self {
            child: Mutex::new(child),
            stdin: Mutex::new(stdin),
            pending,
            next: AtomicU64::new(1),
            data: data.to_path_buf(),
        })
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Run for Direct {
    fn send(
        &self,
        kind: &'static str,
        body: Value,
    ) -> BoxFuture<'_, Result<Value, (u16, String, String)>> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        lock(&self.pending).insert(id, tx);
        let written = writeln!(lock(&self.stdin), "{}", json!({ "id": id, kind: body }));
        Box::pin(async move {
            let exited = |why: String| (502, "plugin_exited".to_string(), why);
            written.map_err(|e| exited(e.to_string()))?;
            let mut msg = rx.await.map_err(|_| exited("the worker exited".into()))?;
            if let Some(ok) = msg.get_mut("ok") {
                return Ok(ok.take());
            }
            let r = &msg["refusal"];
            let text = |key: &str| r[key].as_str().unwrap_or_default().to_string();
            let status = r["status"].as_u64().and_then(|s| u16::try_from(s).ok());
            Err((status.unwrap_or(502), text("error"), text("reason")))
        })
    }

    fn data(&self) -> PathBuf {
        self.data.clone()
    }
}

impl Drop for Direct {
    fn drop(&mut self) {
        let mut child = lock(&self.child);
        let _ = child.kill();
        let _ = child.wait();
    }
}
