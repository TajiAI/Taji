//! A suite's secrets. Nothing here prints, logs or asserts on a value.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};

use taji_brokerage::egress::Keep;
use zeroize::Zeroizing;

/// `name` from the process environment, else from the `.env` [`file`] names.
#[must_use]
pub fn secret(name: &str) -> Option<String> {
    secret_from(file().as_deref(), name)
}

/// A sign-in's grant fields, held in this process alone and dropped when it
/// exits: a sign-in token is never written to a file. As
/// the egress table's [`Keep`], a field the vendor rotated replaces the held
/// one, so the next login is admitted with it.
pub struct Held(Mutex<Vec<(&'static str, Zeroizing<String>)>>);

impl Held {
    /// The fields to admit a login with.
    #[must_use]
    pub fn fields(&self) -> Vec<(&'static str, Zeroizing<String>)> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Keep for Held {
    fn keep(
        &self,
        _: &str,
        _: &str,
        fields: &[(String, Zeroizing<String>)],
        _: &[(String, Zeroizing<String>)],
    ) -> bool {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for (name, value) in fields {
            if let Some((_, slot)) = held.iter_mut().find(|(held, _)| held == name) {
                slot.clone_from(value);
            }
        }
        true
    }
}

/// Under `TAJI_LIVE_SIGNIN=1`, `sign_in` (the plugin's own, the person at the
/// browser) run to its end on a thread and a runtime of its own, since each
/// test runs its own; a failure is said past the capture and is `None`.
/// Without the flag `None`, nothing run. A suite calls it once per process,
/// from a `OnceLock`.
pub fn signed_in<F>(sign_in: impl FnOnce() -> F + Send + 'static) -> Option<Arc<Held>>
where
    F: Future<Output = Result<Vec<(&'static str, Zeroizing<String>)>, String>>,
{
    if std::env::var("TAJI_LIVE_SIGNIN").as_deref() != Ok("1") {
        return None;
    }
    let signed = std::thread::spawn(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime")
            .block_on(sign_in())
    })
    .join()
    .expect("the sign-in thread");
    match signed {
        Ok(fields) => Some(Arc::new(Held(Mutex::new(fields)))),
        Err(why) => {
            crate::note(&format!("the sign-in failed: {why}"));
            None
        }
    }
}

/// `TAJI_LIVE_ENV`, else `.env` beside the git common dir, so a worktree
/// reads the main checkout's.
fn file() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("TAJI_LIVE_ENV") {
        return Some(path.into());
    }
    let out = Command::new("git")
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output()
        .ok()?;
    let common = PathBuf::from(String::from_utf8(out.stdout).ok()?.trim());
    Some(common.parent()?.join(".env"))
}

fn secret_from(path: Option<&Path>, name: &str) -> Option<String> {
    std::env::var(name).ok().or_else(|| read(path?, name))
}

fn read(path: &Path, name: &str) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    text.lines().find_map(|line| {
        let (key, value) = pair(line)?;
        (key == name).then(|| unquote(value).to_string())
    })
}

/// `NAME=value`, `export NAME=value`; `None` for a comment or a blank.
fn pair(line: &str) -> Option<(&str, &str)> {
    let line = line.trim();
    if line.starts_with('#') {
        return None;
    }
    let line = line.strip_prefix("export ").unwrap_or(line);
    let (key, value) = line.split_once('=')?;
    Some((key.trim(), value.trim()))
}

fn unquote(value: &str) -> &str {
    ['"', '\'']
        .into_iter()
        .find_map(|q| value.strip_prefix(q)?.strip_suffix(q))
        .unwrap_or(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(body: &str) -> tempfile::NamedTempFile {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), body).unwrap();
        file
    }

    #[test]
    fn reads_a_name_from_the_file() {
        let f = temp("# a comment\nTAJI_LIVE_A=one\nexport TAJI_LIVE_B=\"two\"\n\n");
        assert_eq!(
            secret_from(Some(f.path()), "TAJI_LIVE_A").as_deref(),
            Some("one")
        );
        assert_eq!(
            secret_from(Some(f.path()), "TAJI_LIVE_B").as_deref(),
            Some("two")
        );
        assert_eq!(secret_from(Some(f.path()), "TAJI_LIVE_C"), None);
        assert_eq!(secret_from(None, "TAJI_LIVE_A"), None);
    }

    #[test]
    fn the_process_environment_overrides_the_file() {
        // Cargo sets it on every test process.
        let f = temp("CARGO_PKG_NAME=from_the_file\n");
        assert_eq!(
            secret_from(Some(f.path()), "CARGO_PKG_NAME").as_deref(),
            Some("taji-live")
        );
    }
}
