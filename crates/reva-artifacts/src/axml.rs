//! Recursos Android: XML binario (AXML, p. ej. AndroidManifest.xml) y
//! resources.arsc (paquetes, tipos, configuraciones/idiomas, cadenas).

use crate::util::{is_zip, read_zip, Rd};
use crate::{Input, Report};
use reva_core::evidence::{Coverage, Location};
use serde_json::{json, Map, Value};

pub fn sniff(i: &Input) -> bool {
    let b = &i.bytes;
    b.starts_with(&[0x03, 0x00, 0x08, 0x00])
        || b.starts_with(&[0x02, 0x00, 0x0c, 0x00])
        || (is_zip(b)
            && crate::util::find(b, b"AndroidManifest.xml").is_some()
            && crate::util::find(b, b"resources.arsc").is_some())
}

/// Pool de cadenas (chunk 0x0001). Devuelve cadenas.
pub fn string_pool(b: &[u8], off: usize) -> Vec<String> {
    let mut r = Rd::at(b, off);
    let (
        Some(_t),
        Some(hs),
        Some(_sz),
        Some(n),
        Some(_styles),
        Some(flags),
        Some(str_start),
        Some(_sty),
    ) = (
        r.u16le(),
        r.u16le(),
        r.u32le(),
        r.u32le(),
        r.u32le(),
        r.u32le(),
        r.u32le(),
        r.u32le(),
    )
    else {
        return vec![];
    };
    let utf8 = flags & (1 << 8) != 0;
    let idx_base = off + usize::from(hs);
    let data = off + str_start as usize;
    let mut out = Vec::with_capacity(n.min(500_000) as usize);
    for k in 0..n.min(500_000) as usize {
        let mut ir = Rd::at(b, idx_base + k * 4);
        let Some(so) = ir.u32le() else { break };
        let p = data + so as usize;
        let s = if utf8 {
            let mut sr = Rd::at(b, p);
            let len8 = |r: &mut Rd<'_>| -> Option<usize> {
                let a = usize::from(r.u8()?);
                Some(if a & 0x80 != 0 {
                    ((a & 0x7f) << 8) | usize::from(r.u8()?)
                } else {
                    a
                })
            };
            let _u16len = len8(&mut sr);
            let blen = len8(&mut sr).unwrap_or(0);
            sr.bytes(blen)
                .map(|x| String::from_utf8_lossy(x).into_owned())
                .unwrap_or_default()
        } else {
            let mut sr = Rd::at(b, p);
            let a = usize::from(sr.u16le().unwrap_or(0));
            let len = if a & 0x8000 != 0 {
                ((a & 0x7fff) << 16) | usize::from(sr.u16le().unwrap_or(0))
            } else {
                a
            };
            let raw = sr.bytes(len * 2).unwrap_or(&[]);
            let u: Vec<u16> = raw
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16_lossy(&u)
        };
        out.push(s);
    }
    out
}

fn typed(dt: u8, data: u32, strings: &[String]) -> String {
    match dt {
        0x03 => strings.get(data as usize).cloned().unwrap_or_default(),
        0x01 => format!("@0x{data:08x}"),
        0x02 => format!("?0x{data:08x}"),
        0x10 => (data as i32).to_string(),
        0x11 => format!("0x{data:x}"),
        0x12 => (data != 0).to_string(),
        0x04 => f32::from_bits(data).to_string(),
        0x1c..=0x1f => format!("#{data:08x}"),
        0x05 => format!("dimension(0x{data:x})"),
        0x06 => format!("fraction(0x{data:x})"),
        _ => format!("(type {dt:#x}) 0x{data:x}"),
    }
}

const ATTR_IDS: &[(u32, &str)] = &[
    (0x0101_0003, "name"),
    (0x0101_0010, "exported"),
    (0x0101_000f, "debuggable"),
    (0x0101_021b, "versionCode"),
    (0x0101_021c, "versionName"),
    (0x0101_020c, "minSdkVersion"),
    (0x0101_0270, "targetSdkVersion"),
    (0x0101_0280, "allowBackup"),
    (0x0101_04ec, "usesCleartextTraffic"),
    (0x0101_0006, "permission"),
    (0x0101_0001, "label"),
    (0x0101_0002, "icon"),
    (0x0101_0000, "theme"),
    (0x0101_0018, "authorities"),
    (0x0101_0011, "process"),
    (0x0101_0024, "value"),
    (0x0101_0026, "scheme"),
    (0x0101_0028, "host"),
    (0x0101_0527, "networkSecurityConfig"),
];

/// Parsea AXML a (texto XML, árbol plano de elementos con atributos).
/// Elemento: (profundidad, nombre, atributos).
pub type Elem = (usize, String, Map<String, Value>);

pub fn parse_axml(b: &[u8]) -> Result<(String, Vec<Elem>), String> {
    let mut r = Rd::new(b);
    let (Some(t), Some(_hs), Some(size)) = (r.u16le(), r.u16le(), r.u32le()) else {
        return Err("AXML truncado".into());
    };
    if t != 0x0003 {
        return Err("no es XML binario de Android".into());
    }
    let end = (size as usize).min(b.len());
    let mut strings: Vec<String> = Vec::new();
    let mut resmap: Vec<u32> = Vec::new();
    let mut ns: Vec<(String, String)> = Vec::new();
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    let mut depth = 0usize;
    let mut elems = Vec::new();
    let mut pending_ns: Vec<(String, String)> = Vec::new();
    let mut p = 8usize;
    while p + 8 <= end {
        let mut c = Rd::at(b, p);
        let (Some(ct), Some(chs), Some(csz)) = (c.u16le(), c.u16le(), c.u32le()) else {
            break;
        };
        if csz < 8 {
            break;
        }
        match ct {
            0x0001 => strings = string_pool(b, p),
            0x0180 => {
                let mut m = Rd::at(b, p + 8);
                for _ in 0..(csz as usize - 8) / 4 {
                    resmap.push(m.u32le().unwrap_or(0));
                }
            }
            0x0100 => {
                let mut m = Rd::at(b, p + usize::from(chs));
                let (pf, uri) = (m.u32le().unwrap_or(u32::MAX), m.u32le().unwrap_or(u32::MAX));
                let pair = (
                    strings.get(pf as usize).cloned().unwrap_or_default(),
                    strings.get(uri as usize).cloned().unwrap_or_default(),
                );
                ns.push(pair.clone());
                pending_ns.push(pair);
            }
            0x0101 => {
                ns.pop();
            }
            0x0102 => {
                let mut m = Rd::at(b, p + usize::from(chs));
                let _ns = m.u32le();
                let name = m
                    .u32le()
                    .and_then(|n| strings.get(n as usize).cloned())
                    .unwrap_or_default();
                let (Some(astart), Some(asize), Some(acount)) = (m.u16le(), m.u16le(), m.u16le())
                else {
                    break;
                };
                let mut attrs = Map::new();
                let mut txt = format!("{}<{name}", "  ".repeat(depth));
                for (pf, uri) in pending_ns.drain(..) {
                    txt.push_str(&format!(" xmlns:{pf}=\"{uri}\""));
                }
                for k in 0..usize::from(acount) {
                    let mut a = Rd::at(
                        b,
                        p + usize::from(chs) + usize::from(astart) + k * usize::from(asize.max(20)),
                    );
                    let ans = a.u32le().unwrap_or(u32::MAX);
                    let an = a.u32le().unwrap_or(u32::MAX);
                    let raw = a.u32le().unwrap_or(u32::MAX);
                    let _vs = a.u16le();
                    let _r0 = a.u8();
                    let dt = a.u8().unwrap_or(0);
                    let data = a.u32le().unwrap_or(0);
                    let mut aname = strings.get(an as usize).cloned().unwrap_or_default();
                    if aname.is_empty() {
                        if let Some(id) = resmap.get(an as usize) {
                            aname = ATTR_IDS
                                .iter()
                                .find(|(i, _)| i == id)
                                .map(|(_, n)| (*n).to_string())
                                .unwrap_or_else(|| format!("attr_{id:08x}"));
                        }
                    }
                    let prefix = ns
                        .iter()
                        .find(|(_, u)| strings.get(ans as usize) == Some(u))
                        .map(|(pf, _)| format!("{pf}:"))
                        .unwrap_or_default();
                    let val = if raw != u32::MAX {
                        strings.get(raw as usize).cloned().unwrap_or_default()
                    } else {
                        typed(dt, data, &strings)
                    };
                    txt.push_str(&format!(
                        " {prefix}{aname}=\"{}\"",
                        val.replace('&', "&amp;")
                            .replace('"', "&quot;")
                            .replace('<', "&lt;")
                    ));
                    attrs.insert(aname, json!(val));
                }
                txt.push_str(">\n");
                xml.push_str(&txt);
                elems.push((depth, name, attrs));
                depth += 1;
            }
            0x0103 => {
                depth = depth.saturating_sub(1);
                let mut m = Rd::at(b, p + usize::from(chs));
                let _ns = m.u32le();
                let name = m
                    .u32le()
                    .and_then(|n| strings.get(n as usize).cloned())
                    .unwrap_or_default();
                xml.push_str(&format!("{}</{name}>\n", "  ".repeat(depth)));
            }
            0x0104 => {
                let mut m = Rd::at(b, p + usize::from(chs));
                let t = m
                    .u32le()
                    .and_then(|n| strings.get(n as usize).cloned())
                    .unwrap_or_default();
                xml.push_str(&format!(
                    "{}{}\n",
                    "  ".repeat(depth),
                    t.replace('&', "&amp;").replace('<', "&lt;")
                ));
            }
            _ => {}
        }
        p += csz as usize;
    }
    Ok((xml, elems))
}

/// Resumen del manifiesto a partir de los elementos.
pub fn manifest_summary(elems: &[Elem]) -> Value {
    let g = |m: &Map<String, Value>, k: &str| m.get(k).cloned().unwrap_or(Value::Null);
    let man = elems
        .iter()
        .find(|(_, n, _)| n == "manifest")
        .map(|(_, _, a)| a.clone())
        .unwrap_or_default();
    let sdk = elems
        .iter()
        .find(|(_, n, _)| n == "uses-sdk")
        .map(|(_, _, a)| a.clone())
        .unwrap_or_default();
    let app = elems
        .iter()
        .find(|(_, n, _)| n == "application")
        .map(|(_, _, a)| a.clone())
        .unwrap_or_default();
    let perms: Vec<Value> = elems
        .iter()
        .filter(|(_, n, _)| n == "uses-permission" || n == "uses-permission-sdk-23")
        .map(|(_, _, a)| g(a, "name"))
        .collect();
    let declared: Vec<Value> = elems
        .iter()
        .filter(|(_, n, _)| n == "permission")
        .map(
            |(_, _, a)| json!({ "name": g(a, "name"), "protectionLevel": g(a, "protectionLevel") }),
        )
        .collect();
    let mut comps: Vec<Value> = Vec::new();
    for (k, (d, n, a)) in elems.iter().enumerate() {
        if !matches!(
            n.as_str(),
            "activity" | "activity-alias" | "service" | "receiver" | "provider"
        ) {
            continue;
        }
        let mut actions = Vec::new();
        let mut cats = Vec::new();
        let mut data = Vec::new();
        for (d2, n2, a2) in elems.iter().skip(k + 1) {
            if d2 <= d {
                break;
            }
            match n2.as_str() {
                "action" => actions.push(g(a2, "name")),
                "category" => cats.push(g(a2, "name")),
                "data" => data.push(Value::Object(a2.clone())),
                _ => {}
            }
        }
        let has_filter = !actions.is_empty();
        let exported = match a.get("exported").and_then(Value::as_str) {
            Some("true") => json!({ "value": true, "kind": "observed" }),
            Some("false") => json!({ "value": false, "kind": "observed" }),
            _ => {
                json!({ "value": has_filter, "kind": "inferred", "basis": "sin android:exported: exportado si tiene intent-filter (API < 31)" })
            }
        };
        comps.push(json!({ "type": n, "name": g(a, "name"), "exported": exported, "permission": g(a, "permission"), "authorities": g(a, "authorities"), "actions": actions, "categories": cats, "data": data }));
    }
    json!({
        "package": g(&man, "package"), "versionCode": g(&man, "versionCode"), "versionName": g(&man, "versionName"),
        "minSdk": g(&sdk, "minSdkVersion"), "targetSdk": g(&sdk, "targetSdkVersion"),
        "application": { "name": g(&app, "name"), "debuggable": g(&app, "debuggable"), "allowBackup": g(&app, "allowBackup"), "usesCleartextTraffic": g(&app, "usesCleartextTraffic"), "networkSecurityConfig": g(&app, "networkSecurityConfig"), "extractNativeLibs": g(&app, "extractNativeLibs") },
        "permissions": perms, "declared_permissions": declared, "components": comps,
    })
}

/// resources.arsc: paquetes, tipos, idiomas y cadenas por defecto.
pub fn parse_arsc(b: &[u8]) -> Value {
    let mut r = Rd::new(b);
    let (Some(t), Some(hs), Some(_sz)) = (r.u16le(), r.u16le(), r.u32le()) else {
        return Value::Null;
    };
    if t != 0x0002 {
        return Value::Null;
    }
    let mut p = usize::from(hs);
    let mut global: Vec<String> = Vec::new();
    let mut packages = Vec::new();
    let mut locales: std::collections::BTreeSet<String> = Default::default();
    let mut strings_default: Vec<Value> = Vec::new();
    while p + 8 <= b.len() {
        let mut c = Rd::at(b, p);
        let (Some(ct), Some(chs), Some(csz)) = (c.u16le(), c.u16le(), c.u32le()) else {
            break;
        };
        if csz < 8 {
            break;
        }
        if ct == 0x0001 {
            global = string_pool(b, p);
        } else if ct == 0x0200 {
            let mut m = Rd::at(b, p + 8);
            let id = m.u32le().unwrap_or(0);
            let nm: Vec<u16> = (0..128)
                .map(|_| m.u16le().unwrap_or(0))
                .take_while(|&c| c != 0)
                .collect();
            let name = String::from_utf16_lossy(&nm);
            let mut m = Rd::at(b, p + 8 + 4 + 256);
            let type_strings = m.u32le().unwrap_or(0) as usize;
            let _last_pub = m.u32le();
            let key_strings = m.u32le().unwrap_or(0) as usize;
            let types = if type_strings > 0 {
                string_pool(b, p + type_strings)
            } else {
                vec![]
            };
            let keys = if key_strings > 0 {
                string_pool(b, p + key_strings)
            } else {
                vec![]
            };
            let mut type_counts: Map<String, Value> = Map::new();
            // Sub-chunks
            let mut q = p + usize::from(chs);
            let pend = p + csz as usize;
            while q + 8 <= pend.min(b.len()) {
                let mut s = Rd::at(b, q);
                let (Some(st), Some(shs), Some(ssz)) = (s.u16le(), s.u16le(), s.u32le()) else {
                    break;
                };
                if ssz < 8 {
                    break;
                }
                if st == 0x0201 {
                    let mut tr = Rd::at(b, q + 8);
                    let tid = usize::from(tr.u8().unwrap_or(0));
                    let flags = tr.u8().unwrap_or(0);
                    let _res = tr.u16le();
                    let count = tr.u32le().unwrap_or(0) as usize;
                    let entries_start = tr.u32le().unwrap_or(0) as usize;
                    let cfg = q + 20;
                    let lang = b
                        .get(cfg + 8..cfg + 10)
                        .map(|x| {
                            if x[0] & 0x80 == 0 && x[0] != 0 {
                                String::from_utf8_lossy(x).into_owned()
                            } else {
                                String::new()
                            }
                        })
                        .unwrap_or_default();
                    let country = b
                        .get(cfg + 10..cfg + 12)
                        .map(|x| {
                            if x[0] != 0 && x[0] & 0x80 == 0 {
                                String::from_utf8_lossy(x).into_owned()
                            } else {
                                String::new()
                            }
                        })
                        .unwrap_or_default();
                    let tname = types
                        .get(tid.wrapping_sub(1))
                        .cloned()
                        .unwrap_or_else(|| format!("type{tid}"));
                    if !lang.is_empty() {
                        locales.insert(if country.is_empty() {
                            lang.clone()
                        } else {
                            format!("{lang}-r{country}")
                        });
                    }
                    let e = type_counts.entry(tname.clone()).or_insert(json!(0));
                    *e = json!(e.as_u64().unwrap_or(0) + count as u64);
                    // Cadenas en configuración por defecto (sin idioma).
                    if tname == "string"
                        && lang.is_empty()
                        && flags & 1 == 0
                        && strings_default.len() < 2000
                    {
                        let offs = q + usize::from(shs);
                        for k in 0..count {
                            let mut orr = Rd::at(b, offs + k * 4);
                            let Some(eo) = orr.u32le() else { break };
                            if eo == u32::MAX {
                                continue;
                            }
                            let mut er = Rd::at(b, q + entries_start + eo as usize);
                            let (Some(esz), Some(ef), Some(key)) =
                                (er.u16le(), er.u16le(), er.u32le())
                            else {
                                continue;
                            };
                            if ef & 1 != 0 || esz < 8 {
                                continue;
                            }
                            let mut vr =
                                Rd::at(b, q + entries_start + eo as usize + usize::from(esz));
                            let (Some(_vs), Some(_r0), Some(dt), Some(data)) =
                                (vr.u16le(), vr.u8(), vr.u8(), vr.u32le())
                            else {
                                continue;
                            };
                            strings_default.push(json!({ "name": keys.get(key as usize), "value": typed(dt, data, &global) }));
                            if strings_default.len() >= 2000 {
                                break;
                            }
                        }
                    }
                }
                q += ssz as usize;
            }
            packages.push(json!({ "id": format!("{id:#x}"), "name": name, "types": types, "entries_by_type": type_counts, "keys": keys.len() }));
        }
        p += csz as usize;
    }
    json!({ "packages": packages, "global_strings": global.len(), "locales": locales, "default_strings": strings_default })
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let b = &i.bytes;
    let mut rep = Report::new("android_resources", "", Value::Null);
    let (manifest_bin, arsc_bin, from_apk) = if is_zip(b) {
        let files = read_zip(
            b,
            &|n| n == "AndroidManifest.xml" || n == "resources.arsc",
            64 << 20,
        )?;
        let get = |n: &str| {
            files
                .iter()
                .find(|f| f.name == n)
                .and_then(|f| f.data.clone())
        };
        (get("AndroidManifest.xml"), get("resources.arsc"), true)
    } else if b.starts_with(&[0x03, 0x00]) {
        (Some(b.clone()), None, false)
    } else {
        (None, Some(b.clone()), false)
    };
    let mut out = json!({});
    if let Some(m) = &manifest_bin {
        match parse_axml(m) {
            Ok((xml, elems)) => {
                out["manifest"] = manifest_summary(&elems);
                out["manifest_xml"] = json!(xml);
                rep =
                    rep.loc(Location::file("AndroidManifest.xml").fact("manifiesto (XML binario)"));
            }
            Err(e) => rep = rep.limit("manifest_parse", e),
        }
    } else if from_apk {
        rep = rep.limit("no_manifest", "el APK no contiene AndroidManifest.xml");
    }
    if let Some(a) = &arsc_bin {
        let v = parse_arsc(a);
        if v.is_null() {
            rep = rep.limit("arsc_parse", "resources.arsc no reconocido");
        } else {
            out["resources"] = v;
            rep = rep.loc(Location::file("resources.arsc").fact("tabla de recursos"));
        }
    }
    let pkg = out["manifest"]["package"]
        .as_str()
        .or(out["resources"]["packages"][0]["name"].as_str())
        .unwrap_or("?")
        .to_string();
    let n_perm = out["manifest"]["permissions"]
        .as_array()
        .map_or(0, Vec::len);
    let n_comp = out["manifest"]["components"].as_array().map_or(0, Vec::len);
    let n_loc = out["resources"]["locales"].as_array().map_or(0, Vec::len);
    rep.summary = format!("{pkg}: {n_perm} permisos, {n_comp} componentes, {n_loc} idiomas");
    rep.data = out;
    rep.coverage = Coverage::complete(1);
    Ok(rep)
}
