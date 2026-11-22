//! Observación del sistema de ficheros: instantánea antes/después de una
//! ejecución y diferencia (creados, modificados, borrados).

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub size: u64,
    pub mtime_ns: u128,
    pub sha256: Option<String>,
    pub dir: bool,
}

pub struct Snapshot {
    pub roots: Vec<PathBuf>,
    pub entries: BTreeMap<PathBuf, Entry>,
    pub truncated: bool,
}

const MAX_FILES: usize = 50_000;
const MAX_HASH: u64 = 16 << 20;

fn hash(p: &Path, size: u64) -> Option<String> {
    if size > MAX_HASH {
        return None;
    }
    let b = std::fs::read(p).ok()?;
    let d = Sha256::digest(&b);
    Some(d.iter().map(|x| format!("{x:02x}")).collect())
}

pub fn snapshot(roots: &[PathBuf]) -> Snapshot {
    let mut entries = BTreeMap::new();
    let mut truncated = false;
    let mut stack: Vec<PathBuf> = roots.to_vec();
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            if entries.len() >= MAX_FILES {
                truncated = true;
                break;
            }
            let p = e.path();
            let Ok(md) = std::fs::symlink_metadata(&p) else {
                continue;
            };
            let mtime_ns = md
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            if md.is_dir() {
                entries.insert(
                    p.clone(),
                    Entry {
                        size: 0,
                        mtime_ns,
                        sha256: None,
                        dir: true,
                    },
                );
                stack.push(p);
            } else {
                let size = md.len();
                let sha256 = if md.is_file() { hash(&p, size) } else { None };
                entries.insert(
                    p,
                    Entry {
                        size,
                        mtime_ns,
                        sha256,
                        dir: false,
                    },
                );
            }
        }
    }
    Snapshot {
        roots: roots.to_vec(),
        entries,
        truncated,
    }
}

fn rel(roots: &[PathBuf], p: &Path) -> String {
    for r in roots {
        if let Ok(x) = p.strip_prefix(r) {
            return format!(
                "{}/{}",
                r.file_name().map_or_else(|| r.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned()),
                x.to_string_lossy().replace('\\', "/")
            );
        }
    }
    p.to_string_lossy().into_owned()
}

/// Diferencia entre dos instantáneas.
pub fn diff(before: &Snapshot, after: &Snapshot) -> Value {
    let mut created = Vec::new();
    let mut modified = Vec::new();
    let mut deleted = Vec::new();
    for (p, e) in &after.entries {
        match before.entries.get(p) {
            None => created.push(json!({ "path": rel(&after.roots, p), "dir": e.dir, "size": e.size, "sha256": e.sha256 })),
            Some(b) if !e.dir && (b.size != e.size || b.sha256 != e.sha256 || (b.sha256.is_none() && b.mtime_ns != e.mtime_ns)) => {
                modified.push(json!({ "path": rel(&after.roots, p), "size_before": b.size, "size_after": e.size, "sha256_before": b.sha256, "sha256_after": e.sha256 }))
            }
            _ => {}
        }
    }
    for (p, e) in &before.entries {
        if !after.entries.contains_key(p) {
            deleted.push(json!({ "path": rel(&before.roots, p), "dir": e.dir, "size": e.size }));
        }
    }
    json!({
        "roots": after.roots.iter().map(|r| r.to_string_lossy().into_owned()).collect::<Vec<_>>(),
        "created": created, "modified": modified, "deleted": deleted,
        "files_before": before.entries.len(), "files_after": after.entries.len(),
        "truncated": before.truncated || after.truncated,
    })
}
