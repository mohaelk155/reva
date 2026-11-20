//! Bases de datos SQLite: cabecera, esquema, tablas con número de filas y
//! columnas; abierta en solo lectura e inmutable.

use crate::util::Rd;
use crate::{Input, Report};
use reva_core::evidence::{Coverage, Location};
use serde_json::{json, Value};

pub fn sniff(i: &Input) -> bool {
    i.bytes.starts_with(b"SQLite format 3\0")
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let b = &i.bytes;
    if !sniff(i) {
        return Err("no es una base de datos SQLite 3".into());
    }
    let mut h = Rd::at(b, 16);
    let page_size = match h.u16be().unwrap_or(0) {
        1 => 65536u32,
        n => u32::from(n),
    };
    let mut h = Rd::at(b, 18);
    let (wv, rv) = (h.u8().unwrap_or(0), h.u8().unwrap_or(0));
    let mut h = Rd::at(b, 28);
    let pages = h.u32be().unwrap_or(0);
    let mut h = Rd::at(b, 40);
    let schema_cookie = h.u32be().unwrap_or(0);
    let mut h = Rd::at(b, 56);
    let enc = match h.u32be().unwrap_or(0) {
        1 => "UTF-8",
        2 => "UTF-16le",
        3 => "UTF-16be",
        _ => "?",
    };
    let mut h = Rd::at(b, 60);
    let user_version = h.u32be().unwrap_or(0);
    let mut h = Rd::at(b, 68);
    let app_id = h.u32be().unwrap_or(0);
    let mut h = Rd::at(b, 96);
    let sqlite_ver = h.u32be().unwrap_or(0);
    let mut h = Rd::at(b, 36);
    let freelist = h.u32be().unwrap_or(0);
    let mut rep = Report::new("sqlite", "", Value::Null);
    // Abrimos una copia temporal en solo lectura (rusqlite necesita fichero o memoria deserializada).
    let tmp = std::env::temp_dir().join(format!(
        "reva-sqlite-{}-{}.db",
        std::process::id(),
        crate::util::sha256(b).get(..12).unwrap_or("x")
    ));
    let path = match &i.path {
        Some(p) => p.clone(),
        None => {
            std::fs::write(&tmp, b).map_err(|e| format!("temporal: {e}"))?;
            tmp.clone()
        }
    };
    let uri = format!(
        "file:{}?mode=ro&immutable=1",
        path.to_string_lossy()
            .replace('\\', "/")
            .replace('?', "%3f")
            .replace('#', "%23")
    );
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
        | rusqlite::OpenFlags::SQLITE_OPEN_URI
        | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let mut tables = Vec::new();
    let mut objects = Vec::new();
    match rusqlite::Connection::open_with_flags(&uri, flags) {
        Ok(c) => {
            let rows: Vec<(String, String, String, Option<String>)> = c
                .prepare("SELECT type, name, tbl_name, sql FROM sqlite_schema ORDER BY type, name")
                .and_then(|mut st| {
                    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                        .collect()
                })
                .unwrap_or_default();
            for (ty, name, tbl, sql) in &rows {
                objects.push(json!({ "type": ty, "name": name, "table": tbl, "sql": sql }));
                if ty == "table" {
                    let q = name.replace('"', "\"\"");
                    let count: Option<i64> =
                        if name.starts_with("sqlite_") && name != "sqlite_sequence" {
                            None
                        } else {
                            c.query_row(&format!("SELECT count(*) FROM \"{q}\""), [], |r| r.get(0))
                                .ok()
                        };
                    let cols: Vec<Value> = c
                        .prepare(&format!("PRAGMA table_info(\"{q}\")"))
                        .and_then(|mut st| {
                            st.query_map([], |r| Ok(json!({ "name": r.get::<_, String>(1)?, "type": r.get::<_, String>(2)?, "notnull": r.get::<_, i64>(3)? != 0, "pk": r.get::<_, i64>(5)? })))?
                                .collect()
                        })
                        .unwrap_or_default();
                    if count.is_none()
                        && sql
                            .as_deref()
                            .is_some_and(|s| s.to_ascii_uppercase().contains("VIRTUAL"))
                    {
                        rep = rep.limit(
                            "virtual_table",
                            format!("{name}: tabla virtual (módulo puede no estar disponible)"),
                        );
                    }
                    tables.push(json!({ "name": name, "rows": count, "columns": cols }));
                }
            }
        }
        Err(e) => {
            rep = rep.limit(
                "open_failed",
                format!("no se pudo abrir con SQLite: {e}; solo se muestra la cabecera"),
            );
        }
    }
    if i.path.is_none() {
        let _ = std::fs::remove_file(&tmp);
    }
    let wal = i.path.as_ref().map(|p| {
        let mut w = p.clone().into_os_string();
        w.push("-wal");
        std::path::PathBuf::from(w).exists()
    });
    if wal == Some(true) {
        rep = rep.limit("wal_present", "existe un fichero -wal: se lee en modo inmutable y los cambios pendientes del WAL no se incluyen");
    }
    rep = rep.loc(Location::at_offset(0).fact("cabecera SQLite"));
    rep.summary = format!(
        "SQLite {}: {} tablas, {} objetos, página {page_size} B × {pages}",
        sqlite_ver_str(sqlite_ver),
        tables.len(),
        objects.len()
    );
    rep.data = json!({
        "header": { "page_size": page_size, "pages": pages, "write_version": wv, "read_version": rv, "journal": if wv == 2 { "wal" } else { "rollback" },
            "encoding": enc, "user_version": user_version, "application_id": format!("{app_id:#x}"), "schema_cookie": schema_cookie,
            "freelist_pages": freelist, "sqlite_version": sqlite_ver_str(sqlite_ver) },
        "tables": tables, "schema": objects,
    });
    rep.coverage = Coverage::complete(objects.len() as u64);
    Ok(rep)
}

fn sqlite_ver_str(v: u32) -> String {
    if v == 0 {
        return "?".into();
    }
    format!("{}.{}.{}", v / 1_000_000, v / 1000 % 1000, v % 1000)
}
