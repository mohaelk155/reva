//! Binario abierto: bytes + imagen Mach-O + ObjC + análisis, en una sola
//! estructura auto-referencial segura (`self_cell`, sin `unsafe`).

use reva_analysis::{analyze, Analysis};
use reva_core::{Arch, Va};
use reva_macho::objc::{parse_objc, ObjcMetadata};
use reva_macho::{MachFile, MachO};
use self_cell::self_cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Lo que depende de los bytes del fichero.
pub struct Parsed<'a> {
    pub img: MachO<'a>,
    pub objc: ObjcMetadata,
    pub an: Analysis,
}

self_cell!(
    pub struct Loaded {
        owner: Vec<u8>,
        #[covariant]
        dependent: Parsed,
    }
);

/// Entrada del índice de búsqueda.
pub struct SearchEntry {
    pub key: String,
    pub kind: &'static str,
    pub address: Va,
    pub label: String,
    pub detail: String,
}

/// Sesión de trabajo sobre un binario.
pub struct Session {
    pub path: PathBuf,
    pub file_name: String,
    pub archs: Vec<String>,
    pub loaded: Loaded,
    /// Comentarios del usuario (`;`).
    pub comments: HashMap<Va, String>,
    pub search: Vec<SearchEntry>,
    pub load_ms: f64,
    /// SHA-256 del fichero + arquitectura (clave en la base de datos).
    pub key: reva_db::Key,
    /// Persistencia de nombres/comentarios/notas (None = solo en memoria).
    pub db: Option<std::sync::Arc<reva_db::Db>>,
    /// Errores de la base de datos (no impiden trabajar).
    pub db_error: Option<String>,
}

impl Session {
    /// Abre y analiza un fichero.
    pub fn open(path: &Path, arch: Option<&str>) -> Result<Session, String> {
        let t0 = Instant::now();
        let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let sha = reva_db::sha256(&data);
        let arch = match arch {
            Some(a) => {
                Some(Arch::parse(a).ok_or_else(|| format!("arquitectura desconocida: {a}"))?)
            }
            None => None,
        };
        let archs = MachFile::open(&data)
            .map_err(|e| e.to_string())?
            .archs()
            .iter()
            .map(|a| a.to_string())
            .collect();
        let loaded = Loaded::try_new(data, |data| -> Result<Parsed<'_>, String> {
            let file = MachFile::open(data).map_err(|e| e.to_string())?;
            let img = file.image(arch).map_err(|e| e.to_string())?;
            let objc = parse_objc(&img);
            let an = analyze(&img, &objc);
            Ok(Parsed { img, objc, an })
        })?;
        let mut s = Session {
            file_name: path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path: path.to_path_buf(),
            archs,
            loaded,
            comments: HashMap::new(),
            search: vec![],
            load_ms: 0.0,
            key: reva_db::Key {
                sha256: sha,
                arch: String::new(),
            },
            db: None,
            db_error: None,
        };
        s.key.arch = s.p().img.arch().to_string();
        s.rebuild_search();
        s.load_ms = t0.elapsed().as_secs_f64() * 1000.0;
        Ok(s)
    }

    /// Abre y recupera de la base de datos los nombres, comentarios y notas que
    /// guardaste la última vez para este mismo binario (mismo SHA-256 y arquitectura).
    pub fn open_persistent(
        path: &Path,
        arch: Option<&str>,
        db: Option<std::sync::Arc<reva_db::Db>>,
    ) -> Result<Session, String> {
        let mut s = Session::open(path, arch)?;
        if let Some(db) = db {
            let res = (|| -> Result<(), String> {
                db.touch(&s.key, &s.file_name, &s.path.display().to_string())?;
                let names = db.names(&s.key)?;
                s.rename_many(&names);
                s.comments.extend(db.comments(&s.key)?);
                Ok(())
            })();
            s.db_error = res.err();
            s.db = Some(db);
        }
        Ok(s)
    }

    /// Base de datos por defecto, salvo `REVA_DB=off`.
    pub fn default_db() -> Option<std::sync::Arc<reva_db::Db>> {
        if std::env::var("REVA_DB").is_ok_and(|v| v.eq_ignore_ascii_case("off")) {
            return None;
        }
        reva_db::Db::open_default().ok().map(std::sync::Arc::new)
    }

    /// Comentario del usuario (vacío = quitar); se guarda en la base de datos.
    pub fn set_comment(&mut self, va: Va, text: &str) {
        if text.trim().is_empty() {
            self.comments.remove(&va);
        } else {
            self.comments.insert(va, text.to_string());
        }
        if let Some(db) = &self.db {
            if let Err(e) = db.set_comment(
                &self.key,
                va,
                if text.trim().is_empty() { "" } else { text },
            ) {
                self.db_error = Some(e);
            }
        }
    }

    pub fn notes(&self) -> String {
        self.db
            .as_ref()
            .and_then(|d| d.notes(&self.key).ok())
            .unwrap_or_default()
    }

    pub fn set_notes(&mut self, text: &str) -> Result<(), String> {
        match &self.db {
            Some(d) => d.set_notes(&self.key, text),
            None => Err("las notas necesitan la base de datos (REVA_DB está desactivada)".into()),
        }
    }

    pub fn p(&self) -> &Parsed<'_> {
        self.loaded.borrow_dependent()
    }

    /// Reconstruye el índice de búsqueda (tras abrir o renombrar).
    pub fn rebuild_search(&mut self) {
        let p = self.loaded.borrow_dependent();
        let mut v = Vec::new();
        for f in &p.an.functions {
            let kind = if f.objc_method.is_some() {
                "method"
            } else {
                "function"
            };
            v.push(SearchEntry {
                key: f.name.to_lowercase(),
                kind,
                address: f.start,
                label: f.name.clone(),
                detail: format!("{} bytes", f.size()),
            });
        }
        for s in &p.an.strings {
            if p.an.is_cfstring_backing(s) {
                continue;
            }
            v.push(SearchEntry {
                key: s.value.to_lowercase(),
                kind: "string",
                address: s.address,
                label: s.value.chars().take(160).collect(),
                detail: format!("{:?}", s.category).to_lowercase(),
            });
        }
        for st in &p.an.stubs {
            v.push(SearchEntry {
                key: st.name.to_lowercase(),
                kind: "import",
                address: st.address,
                label: st.name.clone(),
                detail: "stub".into(),
            });
        }
        for c in &p.objc.classes {
            v.push(SearchEntry {
                key: c.name.to_lowercase(),
                kind: "class",
                address: c.address,
                label: c.name.clone(),
                detail: format!("{} métodos", c.method_count()),
            });
        }
        for sym in &p.img.symbols {
            if sym.kind == reva_macho::symbols::SymbolKind::Local
                || sym.kind == reva_macho::symbols::SymbolKind::External
            {
                if sym.name.is_empty() || p.an.function(sym.address).is_some() {
                    continue;
                }
                v.push(SearchEntry {
                    key: sym.name.to_lowercase(),
                    kind: "symbol",
                    address: sym.address,
                    label: sym.name.clone(),
                    detail: String::new(),
                });
            }
        }
        self.search = v;
    }

    /// Renombra una dirección (función o dato).
    pub fn rename(&mut self, va: Va, name: &str) {
        self.apply_name(va, name);
        if let Some(db) = &self.db {
            if let Err(e) = db.set_name(&self.key, va, name) {
                self.db_error = Some(e);
            }
        }
        self.rebuild_search();
    }

    /// Aplica muchos nombres (recuperados de la base de datos) con una sola reindexación.
    pub fn rename_many(&mut self, names: &[(Va, String)]) {
        if names.is_empty() {
            return;
        }
        for (va, n) in names {
            self.apply_name(*va, n);
        }
        self.rebuild_search();
    }

    fn apply_name(&mut self, va: Va, name: &str) {
        let name = name.trim().to_string();
        self.loaded.with_dependent_mut(|_, p| {
            if name.is_empty() {
                p.an.names.remove(&va);
            } else {
                p.an.names.insert(va, name.clone());
            }
            if let Some(f) = p.an.functions.iter_mut().find(|f| f.start == va) {
                f.name = if name.is_empty() {
                    format!("sub_{va:X}")
                } else {
                    name.clone()
                };
                p.an.names.insert(va, f.name.clone());
            }
        });
    }
}
