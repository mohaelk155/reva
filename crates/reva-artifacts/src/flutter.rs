//! APKs Flutter: ABIs con libflutter.so/libapp.so, hash y features del
//! snapshot Dart (AOT), versión del motor y paquetes Dart referenciados.

use crate::util::{find, find_all, is_zip, read_zip};
use crate::{Input, Report};
use reva_core::evidence::{Coverage, Location};
use serde_json::{json, Value};

const SNAPSHOT_MAGIC: [u8; 4] = [0xf5, 0xf5, 0xdc, 0xdc];

pub fn sniff(i: &Input) -> bool {
    is_zip(&i.bytes) && find(&i.bytes, b"libflutter.so").is_some()
}

/// (hash, features) del primer snapshot en libapp.so.
pub fn snapshot_info(b: &[u8]) -> Option<(String, String)> {
    for p in find_all(b, &SNAPSHOT_MAGIC, 16) {
        let h = b.get(p + 20..p + 52)?;
        if h.iter().all(u8::is_ascii_hexdigit) {
            let feats = crate::util::cstr_at(b, p + 52, 512).unwrap_or_default();
            return Some((String::from_utf8_lossy(h).into_owned(), feats));
        }
    }
    None
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let files = read_zip(
        &i.bytes,
        &|n| n.ends_with("/libapp.so") || n.ends_with("/libflutter.so"),
        256 << 20,
    )?;
    let mut rep = Report::new("flutter_apk", "", Value::Null);
    let mut abis: Vec<Value> = Vec::new();
    let mut snap: Option<(String, String)> = None;
    let mut engine_hashes: Vec<String> = Vec::new();
    let mut packages: std::collections::BTreeSet<String> = Default::default();
    let mut dart_ver: Option<String> = None;
    for f in files
        .iter()
        .filter(|f| f.name.ends_with("/libapp.so") || f.name.ends_with("/libflutter.so"))
    {
        let abi = f.name.split('/').nth(1).unwrap_or("?").to_string();
        let lib = f.name.rsplit('/').next().unwrap_or("").to_string();
        let Some(d) = &f.data else {
            rep = rep.limit("too_large", format!("{} no se leyó (tamaño)", f.name));
            continue;
        };
        if lib == "libapp.so" {
            if snap.is_none() {
                snap = snapshot_info(d);
            }
            for p in find_all(d, b"package:", 20_000) {
                let end = d[p..]
                    .iter()
                    .take(200)
                    .position(|&c| c == b'/' || c == 0 || c == b'\'' || c == b'"')
                    .unwrap_or(0);
                if end > 8 {
                    packages.insert(String::from_utf8_lossy(&d[p + 8..p + end]).into_owned());
                }
            }
            let has_syms = find(d, b"_kDartIsolateSnapshotInstructions").is_some();
            abis.push(json!({ "abi": abi, "file": f.name, "size": f.size, "kind": "libapp", "dart_symbols": has_syms }));
        } else {
            // El motor incluye el hash del snapshot que acepta (32 hex) y la versión de Dart.
            for (_, s) in crate::util::ascii_strings(d, 32, 400_000) {
                if s.len() == 32
                    && s.bytes()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
                    && !engine_hashes.contains(&s)
                    && engine_hashes.len() < 8
                {
                    engine_hashes.push(s);
                }
            }
            if dart_ver.is_none() {
                if let Some(p) = find(d, b" (stable) (").or_else(|| find(d, b" (beta) (")) {
                    let st = d[..p].iter().rposition(|&c| c == 0).map_or(0, |x| x + 1);
                    dart_ver = Some(String::from_utf8_lossy(&d[st..p + 9]).into_owned());
                }
            }
            abis.push(json!({ "abi": abi, "file": f.name, "size": f.size, "kind": "libflutter" }));
        }
        rep = rep.loc(Location::file(f.name.clone()).fact(lib));
    }
    let snapshot_matches = snap.as_ref().map(|(h, _)| engine_hashes.contains(h));
    let features = snap
        .as_ref()
        .map(|(_, f)| f.split_whitespace().map(str::to_string).collect::<Vec<_>>())
        .unwrap_or_default();
    let mode = if features.iter().any(|f| f == "product") {
        "release"
    } else if features.iter().any(|f| f == "debug") {
        "debug"
    } else {
        "?"
    };
    if snap.is_none() {
        rep = rep.limit(
            "no_snapshot",
            "no se encontró el snapshot Dart en libapp.so (¿JIT/debug, ofuscado o lib separada?)",
        );
    }
    let obf = packages.is_empty() && snap.is_some();
    if obf {
        rep = rep.limit(
            "obfuscated",
            "sin rutas package: — probablemente compilado con --obfuscate / --split-debug-info",
        );
    }
    rep.summary = format!(
        "APK Flutter ({mode}): {} ABIs, snapshot {}, {} paquetes Dart",
        abis.iter().filter(|a| a["kind"] == "libapp").count(),
        snap.as_ref().map(|s| &s.0[..12]).unwrap_or("?"),
        packages.len()
    );
    rep.data = json!({
        "abis": abis, "snapshot_hash": snap.as_ref().map(|s| s.0.clone()), "snapshot_features": features, "build_mode": mode,
        "engine_snapshot_hashes": engine_hashes, "snapshot_matches_engine": snapshot_matches, "dart_version": dart_ver,
        "dart_packages": packages, "likely_obfuscated": obf,
    });
    rep.coverage = Coverage::complete(abis.len() as u64);
    Ok(rep.limit("no_dart_decompile", "no se descompila el código Dart AOT (requiere blutter/reflutter con la versión exacta del SDK)"))
}
