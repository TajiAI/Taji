//! `taji registry keygen` and `taji registry pack`: the signing key, and
//! each plugin directory as the artifact install unpacks byte for byte, its
//! entry in `index.json`, and the index signed again. Nothing is built: a
//! directory is packed as it stands, without `.venv` and `node_modules` at
//! any depth, and under `ui/` only `index.js`, `index.css`, its icons and
//! its layers' renderer scripts and shaders.
//! A `SKILL.md` is held to the frontmatter install holds it to ([`skilled`]).

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use ed25519_dalek::SigningKey;
use ed25519_dalek::ed25519::signature::Signer;
use taji_host::relative;
use taji_plugin::Manifest;

use super::{Artifact, Entry, Index, MANIFEST, checked, hex, sha256, shown, skilled, unhex};

/// Writes 32 random bytes, hex, to `file`, owner-only and never over one
/// already there; answers the public key, hex.
///
/// # Errors
/// The file's.
pub fn keygen(file: &Path) -> Result<String, String> {
    let mut secret = [0u8; 32];
    rand::fill(&mut secret);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(file)
        .and_then(|mut f| f.write_all(hex(&secret).as_bytes()))
        .map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(hex(SigningKey::from_bytes(&secret)
        .verifying_key()
        .as_bytes()))
}

/// Packs each of `dirs` into `registry` under `publisher`, signing the index
/// with the key in `key`; answers one line per plugin packed. An id and
/// version the index holds already packs to the same entry or is refused.
///
/// # Errors
/// The sentence naming the directory or file and what it breaks.
pub fn pack(
    registry: &Path,
    key: &Path,
    publisher: &str,
    dirs: &[PathBuf],
) -> Result<Vec<String>, String> {
    let key = std::fs::read_to_string(key)
        .ok()
        .and_then(|k| unhex(k.trim()))
        .and_then(|k| <[u8; 32]>::try_from(k).ok())
        .map(|k| SigningKey::from_bytes(&k))
        .ok_or_else(|| format!("{}: not 64 hex digits", key.display()))?;
    let index_path = registry.join("index.json");
    let mut index: Index = match std::fs::read(&index_path) {
        Ok(bytes) => {
            serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", index_path.display()))?
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Index::default(),
        Err(e) => return Err(format!("{}: {e}", index_path.display())),
    };
    let artifacts = registry.join("artifacts");
    std::fs::create_dir_all(&artifacts).map_err(|e| format!("{}: {e}", artifacts.display()))?;
    let mut said = Vec::new();
    for dir in dirs {
        let named = |e: String| format!("{}: {e}", dir.display());
        let manifest =
            std::fs::read_to_string(dir.join(MANIFEST)).map_err(|e| named(e.to_string()))?;
        let m = Manifest::try_parse(&manifest).map_err(named)?;
        let texts: BTreeMap<String, String> = (shown(&m).into_iter())
            .map(|file| {
                let text = std::fs::read_to_string(dir.join(file))
                    .map_err(|e| named(format!("{file}: {e}")))?;
                Ok((file.to_string(), text))
            })
            .collect::<Result<_, String>>()?;
        if let Some(text) = texts.get("SKILL.md").filter(|_| !m.skill.is_empty()) {
            skilled(&m.id, text).map_err(named)?;
        }
        let bytes = tarball(dir, &m).map_err(named)?;
        let file = format!("{}-{}.tar.gz", m.id, m.version);
        let entry = Entry {
            id: m.id.clone(),
            version: m.version.clone(),
            publisher: publisher.to_string(),
            manifest,
            texts,
            artifact: Artifact {
                path: format!("artifacts/{file}"),
                sha256: sha256(&bytes),
            },
        };
        checked(&entry).map_err(|r| named(String::from_utf8_lossy(&r.body).into_owned()))?;
        match index
            .plugins
            .iter()
            .find(|e| e.id == m.id && e.version == m.version)
        {
            Some(held) if *held == entry => {}
            Some(_) => {
                return Err(named(format!(
                    "{} {} is in the index already, packed from other bytes or by another publisher",
                    m.id, m.version
                )));
            }
            None => {
                let path = artifacts.join(&file);
                std::fs::write(&path, &bytes).map_err(|e| format!("{}: {e}", path.display()))?;
                index.plugins.push(entry.clone());
            }
        }
        said.push(format!(
            "packed {} {} {}",
            entry.id, entry.version, entry.artifact.sha256
        ));
    }
    let bytes = serde_json::to_vec_pretty(&index).expect("the index serializes");
    std::fs::write(&index_path, &bytes).map_err(|e| format!("{}: {e}", index_path.display()))?;
    let sig = registry.join("index.json.sig");
    std::fs::write(&sig, hex(&key.sign(&bytes).to_bytes()))
        .map_err(|e| format!("{}: {e}", sig.display()))?;
    Ok(said)
}

/// Whether a file at `rel`, a path in the package outside `.venv` and
/// `node_modules`, is packed: under `ui/` only the bundle, the icons and the
/// renderer scripts and shaders `m`'s layers name.
fn packed(m: &Manifest, rel: &str) -> bool {
    rel.strip_prefix("ui/").is_none_or(|file| {
        file == "index.js"
            || file == "index.css"
            || file.ends_with(".svg")
            || file.ends_with(".png")
            || (m.ui.iter().flat_map(|ui| &ui.layers))
                .any(|l| l.renderer == rel || l.shader.as_deref() == Some(rel))
    })
}

/// Every regular file under `root` that [`packed`] keeps for `m`, by sorted
/// path, relative and `/`-separated; a link anywhere is refused.
fn files(root: &Path, m: &Manifest) -> Result<Vec<(String, PathBuf)>, String> {
    let mut out = Vec::new();
    let mut dirs = vec![(String::new(), root.to_path_buf())];
    while let Some((prefix, dir)) = dirs.pop() {
        let entries = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| e.to_string())?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel = format!("{prefix}{name}");
            let kind = entry.file_type().map_err(|e| format!("{rel}: {e}"))?;
            if kind.is_symlink() {
                return Err(format!("{rel} is a link"));
            }
            if kind.is_dir() {
                if name != ".venv" && name != "node_modules" && prefix != "ui/" {
                    dirs.push((format!("{rel}/"), entry.path()));
                }
            } else if packed(m, &rel) {
                out.push((rel, entry.path()));
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Whether `rel` is the program `m` starts: `[process] run[0]`, or its `.exe`
/// (the one Windows finds, as the host resolves it), unless Taji's Python runs
/// it as a script.
fn runs(m: &Manifest, rel: &str) -> bool {
    let Some(process) = m.process.as_ref().filter(|p| p.python.is_none()) else {
        return false;
    };
    let run0 = &process.run[0];
    [run0.clone(), format!("{run0}.exe")]
        .iter()
        .any(|program| relative(program).is_ok_and(|program| program == Path::new(rel)))
}

/// `root` as a gzipped tar of its [`files`]: mtime 0, owner 0, modes 0755 for
/// the program `m` runs ([`runs`]) and 0644 for the rest, so the same tree packs
/// to the same bytes on every OS, whatever mode its filesystem gives a file.
fn tarball(root: &Path, m: &Manifest) -> Result<Vec<u8>, String> {
    let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let mut tar = tar::Builder::new(gz);
    for (rel, path) in files(root, m)? {
        let body = std::fs::read(&path).map_err(|e| format!("{rel}: {e}"))?;
        let exec = runs(m, &rel);
        let mut header = tar::Header::new_ustar();
        header.set_entry_type(tar::EntryType::Regular);
        header.set_size(body.len() as u64);
        header.set_mode(if exec { 0o755 } else { 0o644 });
        header.set_mtime(0);
        header.set_uid(0);
        header.set_gid(0);
        tar.append_data(&mut header, &rel, body.as_slice())
            .map_err(|e| format!("{rel}: {e}"))?;
    }
    tar.into_inner()
        .and_then(flate2::write::GzEncoder::finish)
        .map_err(|e| e.to_string())
}
