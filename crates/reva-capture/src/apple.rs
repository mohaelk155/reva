//! Bundles y plists de Apple: Info.plist, embedded.mobileprovision,
//! entitlements, ATS, esquemas de URL, permisos y componentes embebidos.

use serde_json::{json, Map, Value};
use std::path::Path;

pub fn is_plist(b: &[u8]) -> bool {
    b.starts_with(b"bplist00")
        || (b.starts_with(b"<?xml")
            && reva_artifacts::util::find(&b[..b.len().min(512)], b"<plist").is_some())
        || b.starts_with(b"<plist")
}

/// plist (binario o XML) → JSON.
pub fn plist_to_json(b: &[u8]) -> Result<Value, String> {
    let v: plist::Value = plist::from_bytes(b).map_err(|e| format!("plist inválido: {e}"))?;
    Ok(conv(&v, 0))
}

fn conv(v: &plist::Value, depth: usize) -> Value {
    if depth > 64 {
        return Value::Null;
    }
    match v {
        plist::Value::Array(a) => Value::Array(a.iter().map(|x| conv(x, depth + 1)).collect()),
        plist::Value::Dictionary(d) => Value::Object(
            d.iter()
                .map(|(k, x)| (k.clone(), conv(x, depth + 1)))
                .collect::<Map<_, _>>(),
        ),
        plist::Value::Boolean(b) => json!(b),
        plist::Value::Data(d) => {
            json!({ "data_base64_len": d.len(), "sha256": reva_artifacts::util::sha256(d) })
        }
        plist::Value::Date(d) => json!(d.to_xml_format()),
        plist::Value::Real(r) => json!(r),
        plist::Value::Integer(i) => i
            .as_signed()
            .map(|x| json!(x))
            .or_else(|| i.as_unsigned().map(|x| json!(x)))
            .unwrap_or(Value::Null),
        plist::Value::String(s) => json!(s),
        plist::Value::Uid(u) => json!({ "uid": u.get() }),
        _ => Value::Null,
    }
}

/// Plist XML incrustado (mobileprovision: CMS con el plist como contenido).
pub fn embedded_plist(b: &[u8]) -> Option<Value> {
    let s = reva_artifacts::util::find(b, b"<?xml")?;
    let e = reva_artifacts::util::find(&b[s..], b"</plist>")? + s + 8;
    plist_to_json(&b[s..e]).ok()
}

/// Resumen de seguridad de un Info.plist.
pub fn info_summary(p: &Value) -> Value {
    let ats = &p["NSAppTransportSecurity"];
    let mut ats_issues = Vec::new();
    if ats["NSAllowsArbitraryLoads"] == json!(true) {
        ats_issues
            .push("NSAllowsArbitraryLoads=true (HTTP en claro permitido globalmente)".to_string());
    }
    if let Some(d) = ats["NSExceptionDomains"].as_object() {
        for (dom, cfg) in d {
            if cfg["NSExceptionAllowsInsecureHTTPLoads"] == json!(true)
                || cfg["NSTemporaryExceptionAllowsInsecureHTTPLoads"] == json!(true)
            {
                ats_issues.push(format!("HTTP permitido para {dom}"));
            }
        }
    }
    let usage: Map<String, Value> = p
        .as_object()
        .map(|o| {
            o.iter()
                .filter(|(k, _)| k.ends_with("UsageDescription"))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        })
        .unwrap_or_default();
    let schemes: Vec<Value> = p["CFBundleURLTypes"]
        .as_array()
        .map(|a| {
            a.iter()
                .flat_map(|t| {
                    t["CFBundleURLSchemes"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default()
                })
                .collect()
        })
        .unwrap_or_default();
    json!({
        "bundle_id": p["CFBundleIdentifier"], "name": p["CFBundleDisplayName"].as_str().or(p["CFBundleName"].as_str()), "version": p["CFBundleShortVersionString"], "build": p["CFBundleVersion"],
        "executable": p["CFBundleExecutable"], "minimum_os": p["MinimumOSVersion"].as_str().or(p["LSMinimumSystemVersion"].as_str()), "platforms": p["CFBundleSupportedPlatforms"],
        "url_schemes": schemes, "queried_schemes": p["LSApplicationQueriesSchemes"], "permissions": usage, "ats_issues": ats_issues,
        "background_modes": p["UIBackgroundModes"], "associated_domains_hint": p["com.apple.developer.associated-domains"],
    })
}

pub fn provision_summary(p: &Value) -> Value {
    let ent = &p["Entitlements"];
    json!({
        "name": p["Name"], "app_id_name": p["AppIDName"], "team": p["TeamName"], "team_id": p["TeamIdentifier"], "creation": p["CreationDate"], "expiration": p["ExpirationDate"],
        "provisioned_devices": p["ProvisionedDevices"].as_array().map_or(0, Vec::len), "provisions_all_devices": p["ProvisionsAllDevices"],
        "get_task_allow": ent["get-task-allow"], "aps_environment": ent["aps-environment"], "application_identifier": ent["application-identifier"],
        "entitlements": ent, "type": if p["ProvisionsAllDevices"] == json!(true) { "enterprise" } else if p["ProvisionedDevices"].is_array() { if ent["get-task-allow"] == json!(true) { "development" } else { "ad_hoc" } } else { "app_store" },
    })
}

/// Entitlements embebidos en la firma de un Mach-O (blob 0xfade7171).
pub fn macho_entitlements(b: &[u8]) -> Option<Value> {
    let p = reva_artifacts::util::find(b, &[0xfa, 0xde, 0x71, 0x71])?;
    let len = u32::from_be_bytes(b.get(p + 4..p + 8)?.try_into().ok()?) as usize;
    plist_to_json(b.get(p + 8..p + len)?).ok()
}

/// Bundle .app (directorio).
pub fn inspect_bundle(dir: &Path) -> Result<Value, String> {
    let ip = [
        dir.join("Info.plist"),
        dir.join("Contents").join("Info.plist"),
    ]
    .into_iter()
    .find(|p| p.is_file())
    .ok_or("no hay Info.plist en el bundle")?;
    let info = plist_to_json(&std::fs::read(&ip).map_err(|e| e.to_string())?)?;
    let root = ip.parent().unwrap_or(dir).to_path_buf();
    let mut out = json!({ "info_plist": ip.to_string_lossy(), "summary": info_summary(&info) });
    for mp in [
        root.join("embedded.mobileprovision"),
        root.join("embedded.provisionprofile"),
    ] {
        if let Ok(b) = std::fs::read(&mp) {
            if let Some(p) = embedded_plist(&b) {
                out["provisioning"] = provision_summary(&p);
            }
        }
    }
    if let Some(exe) = info["CFBundleExecutable"].as_str() {
        let cands = [root.join(exe), root.join("MacOS").join(exe)];
        if let Some(e) = cands.iter().find(|p| p.is_file()) {
            if let Ok(b) = std::fs::read(e) {
                out["executable"] = json!({ "path": e.to_string_lossy(), "size": b.len(), "native": reva_artifacts::is_native(&b), "entitlements": macho_entitlements(&b) });
            }
        }
    }
    let list = |sub: &str| -> Vec<String> {
        std::fs::read_dir(root.join(sub))
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default()
    };
    out["frameworks"] = json!(list("Frameworks"));
    out["plugins"] = json!(list("PlugIns"));
    out["localizations"] = json!(std::fs::read_dir(&root)
        .map(|rd| rd
            .flatten()
            .filter_map(|e| e
                .file_name()
                .to_string_lossy()
                .strip_suffix(".lproj")
                .map(str::to_string))
            .collect::<Vec<_>>())
        .unwrap_or_default());
    Ok(out)
}
