//! Binarios Rust: sección `.dep-v0` de cargo-auditable (JSON zlib con el
//! árbol de dependencias), commit de rustc y crates referenciados por rutas.

use crate::util::{find, find_all};
use crate::{Input, Report};
use reva_core::evidence::{Coverage, Location};
use serde_json::{json, Value};

pub fn sniff(i: &Input) -> bool {
    let b = &i.bytes;
    crate::is_native(b)
        && (crate::util::section(b, &[".dep-v0", "dep-v0"]).is_some()
            || find(b, b"/rustc/").is_some()
            || find(b, b"\\rustc\\").is_some())
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let b = &i.bytes;
    let mut rep = Report::new("rust_binary", "", Value::Null);
    let sec = crate::util::sections(b)
        .into_iter()
        .find(|(n, _, _)| n == ".dep-v0" || n.ends_with(",.dep-v0") || n == ".dep-v0\0");
    let mut audit = Value::Null;
    let mut pkgs: Vec<Value> = Vec::new();
    if let Some((_, off, size)) = &sec {
        let raw = b.get(*off..off + size).unwrap_or(&[]);
        match crate::util::zlib_decompress(raw, 64 << 20)
            .and_then(|d| serde_json::from_slice::<Value>(&d).ok())
        {
            Some(v) => {
                pkgs = v["packages"].as_array().cloned().unwrap_or_default();
                audit = v;
                rep = rep.loc(
                    Location::at_offset(*off as u64)
                        .path(".dep-v0")
                        .fact("cargo-auditable"),
                );
            }
            None => {
                rep = rep.limit(
                    "audit_decode",
                    ".dep-v0 presente pero no se pudo descomprimir/parsear",
                )
            }
        }
    } else {
        rep = rep.limit("no_cargo_auditable", "sin .dep-v0: no se compiló con cargo-auditable; las dependencias se infieren de rutas de cadenas");
    }
    // rustc commit (rutas /rustc/<40 hex>/library/...)
    let mut commits: Vec<String> = Vec::new();
    for pat in [&b"/rustc/"[..], b"\\rustc\\"] {
        for p in find_all(b, pat, 2000) {
            if let Some(h) = b.get(p + 7..p + 47) {
                if h.iter().all(u8::is_ascii_hexdigit) {
                    let s = String::from_utf8_lossy(h).into_owned();
                    if !commits.contains(&s) {
                        commits.push(s);
                    }
                }
            }
        }
    }
    // crates por rutas del registro: …/registry/src/<index>/<crate>-<ver>/
    let mut crates: std::collections::BTreeSet<String> = Default::default();
    for pat in [&b"registry/src/"[..], b"registry\\src\\"] {
        for p in find_all(b, pat, 50_000) {
            let rest = &b[p + pat.len()..b.len().min(p + pat.len() + 200)];
            let Some(sl) = rest.iter().position(|&c| c == b'/' || c == b'\\') else {
                continue;
            };
            let after = &rest[sl + 1..];
            let end = after
                .iter()
                .position(|&c| c == b'/' || c == b'\\' || c == 0)
                .unwrap_or(0);
            if end > 2 {
                crates.insert(String::from_utf8_lossy(&after[..end]).into_owned());
            }
        }
    }
    let inferred: Vec<Value> = crates
        .iter()
        .map(|c| {
            let (n, v) = c
                .rsplit_once('-')
                .filter(|(_, v)| v.chars().next().is_some_and(|x| x.is_ascii_digit()))
                .unwrap_or((c.as_str(), ""));
            json!({ "name": n, "version": v, "kind": "inferred" })
        })
        .collect();
    let root = pkgs
        .iter()
        .find(|p| p["root"] == json!(true))
        .and_then(|p| p["name"].as_str())
        .map(str::to_string);
    rep.summary = if pkgs.is_empty() {
        format!(
            "binario Rust: {} crates inferidos por rutas, rustc {}",
            inferred.len(),
            commits.first().map(|c| &c[..10]).unwrap_or("?")
        )
    } else {
        format!(
            "binario Rust (cargo-auditable): {} paquetes, raíz {}",
            pkgs.len(),
            root.clone().unwrap_or_else(|| "?".into())
        )
    };
    rep.data = json!({
        "cargo_auditable": !pkgs.is_empty(), "root_package": root, "packages": pkgs, "audit_raw": audit,
        "rustc_commits": commits, "crates_from_paths": inferred,
    });
    rep.coverage = if pkgs.is_empty() {
        Coverage::unknown("dependencias inferidas de cadenas, puede faltar alguna")
    } else {
        Coverage::complete(rep.data["packages"].as_array().map_or(0, Vec::len) as u64)
    };
    Ok(rep)
}
