//! Persistencia de lo que añade el usuario a un binario: renombres, comentarios y
//! notas. Se guarda en una base SQLite indexada por el **SHA-256 del fichero** y la
//! arquitectura, así que reabrir el mismo binario (aunque lo muevas o lo renombres)
//! recupera todo tu trabajo.
//!
//! Ubicación: `REVA_DB` si está definida; si no `%APPDATA%\Reva\reva.db` (Windows),
//! `~/Library/Application Support/Reva/reva.db` (macOS) o `~/.local/share/reva/reva.db`.

use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub type R<T> = Result<T, String>;

fn e(x: rusqlite::Error) -> String {
    format!("base de datos: {x}")
}

/// SHA-256 en hex.
pub fn sha256(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Ruta por defecto de la base de datos.
pub fn default_path() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("REVA_DB") {
        if !p.trim().is_empty() {
            return Some(PathBuf::from(p));
        }
    }
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Reva").join("reva.db"))
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join("Library/Application Support/Reva/reva.db"))
    } else {
        let base = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")));
        base.map(|b| b.join("reva").join("reva.db"))
    }
}

/// Binario reciente: (nombre, ruta, sha256, arch, nº nombres, nº comentarios).
pub type Recent = (String, String, String, String, i64, i64);

/// Conexión (compartible entre hilos).
pub struct Db {
    conn: Mutex<Connection>,
    pub path: PathBuf,
}

/// Clave de un binario: hash del fichero + arquitectura del slice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    pub sha256: String,
    pub arch: String,
}

impl Db {
    pub fn open(path: &Path) -> R<Db> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|x| format!("{}: {x}", dir.display()))?;
        }
        let conn = Connection::open(path).map_err(e)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA busy_timeout=3000;
             CREATE TABLE IF NOT EXISTS binaries (sha256 TEXT NOT NULL, arch TEXT NOT NULL, file_name TEXT, path TEXT,
                 first_seen INTEGER, last_opened INTEGER, PRIMARY KEY (sha256, arch));
             CREATE TABLE IF NOT EXISTS names (sha256 TEXT NOT NULL, arch TEXT NOT NULL, addr INTEGER NOT NULL, name TEXT NOT NULL,
                 updated INTEGER, PRIMARY KEY (sha256, arch, addr));
             CREATE TABLE IF NOT EXISTS comments (sha256 TEXT NOT NULL, arch TEXT NOT NULL, addr INTEGER NOT NULL, text TEXT NOT NULL,
                 updated INTEGER, PRIMARY KEY (sha256, arch, addr));
             CREATE TABLE IF NOT EXISTS notes (sha256 TEXT NOT NULL, arch TEXT NOT NULL, text TEXT NOT NULL, updated INTEGER,
                 PRIMARY KEY (sha256, arch));
             CREATE TABLE IF NOT EXISTS evidence (evidence_id TEXT PRIMARY KEY, sha256 TEXT NOT NULL, arch TEXT NOT NULL,
                 operation TEXT NOT NULL, created INTEGER, json TEXT NOT NULL);
             CREATE INDEX IF NOT EXISTS evidence_by_bin ON evidence (sha256, arch, created);",
        )
        .map_err(e)?;
        Ok(Db {
            conn: Mutex::new(conn),
            path: path.to_path_buf(),
        })
    }

    /// Base de datos por defecto (ver [`default_path`]).
    pub fn open_default() -> R<Db> {
        Db::open(&default_path().ok_or("no se encontró la carpeta de datos del usuario")?)
    }

    fn c(&self) -> R<std::sync::MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| "base de datos bloqueada".to_string())
    }

    fn now() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }

    /// Registra la apertura de un binario.
    pub fn touch(&self, k: &Key, file_name: &str, path: &str) -> R<()> {
        let t = Db::now();
        self.c()?
            .execute(
                "INSERT INTO binaries (sha256, arch, file_name, path, first_seen, last_opened) VALUES (?1, ?2, ?3, ?4, ?5, ?5)
                 ON CONFLICT (sha256, arch) DO UPDATE SET file_name = ?3, path = ?4, last_opened = ?5",
                params![k.sha256, k.arch, file_name, path, t],
            )
            .map_err(e)?;
        Ok(())
    }

    /// Renombre (cadena vacía = quitar).
    pub fn set_name(&self, k: &Key, addr: u64, name: &str) -> R<()> {
        let c = self.c()?;
        if name.trim().is_empty() {
            c.execute(
                "DELETE FROM names WHERE sha256 = ?1 AND arch = ?2 AND addr = ?3",
                params![k.sha256, k.arch, addr as i64],
            )
            .map_err(e)?;
        } else {
            c.execute(
                "INSERT INTO names (sha256, arch, addr, name, updated) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (sha256, arch, addr) DO UPDATE SET name = ?4, updated = ?5",
                params![k.sha256, k.arch, addr as i64, name.trim(), Db::now()],
            )
            .map_err(e)?;
        }
        Ok(())
    }

    /// Comentario (cadena vacía = quitar).
    pub fn set_comment(&self, k: &Key, addr: u64, text: &str) -> R<()> {
        let c = self.c()?;
        if text.is_empty() {
            c.execute(
                "DELETE FROM comments WHERE sha256 = ?1 AND arch = ?2 AND addr = ?3",
                params![k.sha256, k.arch, addr as i64],
            )
            .map_err(e)?;
        } else {
            c.execute(
                "INSERT INTO comments (sha256, arch, addr, text, updated) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (sha256, arch, addr) DO UPDATE SET text = ?4, updated = ?5",
                params![k.sha256, k.arch, addr as i64, text, Db::now()],
            )
            .map_err(e)?;
        }
        Ok(())
    }

    pub fn names(&self, k: &Key) -> R<Vec<(u64, String)>> {
        let c = self.c()?;
        let mut st = c
            .prepare("SELECT addr, name FROM names WHERE sha256 = ?1 AND arch = ?2 ORDER BY addr")
            .map_err(e)?;
        let rows = st
            .query_map(params![k.sha256, k.arch], |r| {
                Ok((r.get::<_, i64>(0)? as u64, r.get::<_, String>(1)?))
            })
            .map_err(e)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(e)
    }

    pub fn comments(&self, k: &Key) -> R<Vec<(u64, String)>> {
        let c = self.c()?;
        let mut st = c
            .prepare(
                "SELECT addr, text FROM comments WHERE sha256 = ?1 AND arch = ?2 ORDER BY addr",
            )
            .map_err(e)?;
        let rows = st
            .query_map(params![k.sha256, k.arch], |r| {
                Ok((r.get::<_, i64>(0)? as u64, r.get::<_, String>(1)?))
            })
            .map_err(e)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(e)
    }

    pub fn notes(&self, k: &Key) -> R<String> {
        let c = self.c()?;
        let v: Option<String> = c
            .query_row(
                "SELECT text FROM notes WHERE sha256 = ?1 AND arch = ?2",
                params![k.sha256, k.arch],
                |r| r.get(0),
            )
            .optional()
            .map_err(e)?;
        Ok(v.unwrap_or_default())
    }

    pub fn set_notes(&self, k: &Key, text: &str) -> R<()> {
        self.c()?
            .execute(
                "INSERT INTO notes (sha256, arch, text, updated) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (sha256, arch) DO UPDATE SET text = ?3, updated = ?4",
                params![k.sha256, k.arch, text, Db::now()],
            )
            .map_err(e)?;
        Ok(())
    }

    /// Guarda una evidencia (idempotente: el id es el digest canónico).
    pub fn save_evidence(&self, k: &Key, evidence_id: &str, operation: &str, json: &str) -> R<()> {
        self.c()?
            .execute(
                "INSERT INTO evidence (evidence_id, sha256, arch, operation, created, json) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (evidence_id) DO NOTHING",
                params![evidence_id, k.sha256, k.arch, operation, Db::now(), json],
            )
            .map_err(e)?;
        Ok(())
    }

    /// Evidencias de un binario (más recientes primero): (id, operación, json).
    pub fn evidence(&self, k: &Key, limit: usize) -> R<Vec<(String, String, String)>> {
        let c = self.c()?;
        let mut st = c
            .prepare("SELECT evidence_id, operation, json FROM evidence WHERE sha256 = ?1 AND arch = ?2 ORDER BY created DESC, evidence_id LIMIT ?3")
            .map_err(e)?;
        let rows = st
            .query_map(params![k.sha256, k.arch, limit as i64], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .map_err(e)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(e)
    }

    /// Una evidencia por id.
    pub fn evidence_by_id(&self, id: &str) -> R<Option<String>> {
        self.c()?
            .query_row(
                "SELECT json FROM evidence WHERE evidence_id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()
            .map_err(e)
    }

    /// Binarios recientes: (nombre, ruta, sha256, arch, nº nombres, nº comentarios).
    pub fn recent(&self, limit: usize) -> R<Vec<Recent>> {
        let c = self.c()?;
        let mut st = c
            .prepare(
                "SELECT b.file_name, b.path, b.sha256, b.arch,
                        (SELECT COUNT(*) FROM names n WHERE n.sha256 = b.sha256 AND n.arch = b.arch),
                        (SELECT COUNT(*) FROM comments m WHERE m.sha256 = b.sha256 AND m.arch = b.arch)
                 FROM binaries b ORDER BY b.last_opened DESC LIMIT ?1",
            )
            .map_err(e)?;
        let rows = st
            .query_map(params![limit as i64], |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                    r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })
            .map_err(e)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(e)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn evidence_roundtrip() {
        let d = std::env::temp_dir().join(format!("reva-ev-{}.db", std::process::id()));
        let db = Db::open(&d).unwrap();
        let k = Key {
            sha256: "ab".into(),
            arch: "arm64".into(),
        };
        db.save_evidence(&k, "ev_1", "op", "{}").unwrap();
        db.save_evidence(&k, "ev_1", "op", "{}").unwrap();
        assert_eq!(db.evidence(&k, 10).unwrap().len(), 1);
        assert_eq!(db.evidence_by_id("ev_1").unwrap().as_deref(), Some("{}"));
        drop(db);
        let _ = std::fs::remove_file(&d);
    }

    #[test]
    fn roundtrip_names_comments_notes() {
        let dir = std::env::temp_dir().join(format!("reva-db-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("t.db");
        let _ = std::fs::remove_file(&p);
        let db = Db::open(&p).unwrap();
        let k = Key {
            sha256: sha256(b"hola"),
            arch: "arm64".into(),
        };
        assert_eq!(
            k.sha256,
            "b221d9dbb083a7f33428d7c2a3c3198ae925614d70210e28716ccaa7cd4ddb79"
        );
        db.touch(&k, "App", "/tmp/App").unwrap();
        db.set_name(&k, 0x1_0000_4000, "login_check").unwrap();
        db.set_name(&k, 0x1_0000_4000, "login_check_v2").unwrap();
        db.set_name(&k, 0x1_0000_5000, "x").unwrap();
        db.set_name(&k, 0x1_0000_5000, "").unwrap();
        db.set_comment(&k, 0x1_0000_4004, "aquí compara la licencia")
            .unwrap();
        db.set_notes(&k, "notas libres").unwrap();
        drop(db);
        // Reabrir: todo persiste.
        let db = Db::open(&p).unwrap();
        assert_eq!(
            db.names(&k).unwrap(),
            vec![(0x1_0000_4000, "login_check_v2".to_string())]
        );
        assert_eq!(db.comments(&k).unwrap().len(), 1);
        assert_eq!(db.notes(&k).unwrap(), "notas libres");
        let other = Key {
            sha256: k.sha256.clone(),
            arch: "x86_64".into(),
        };
        assert!(db.names(&other).unwrap().is_empty(), "por arquitectura");
        let rec = db.recent(5).unwrap();
        assert_eq!(rec.len(), 1);
        assert_eq!((rec[0].4, rec[0].5), (1, 1));
    }
}
