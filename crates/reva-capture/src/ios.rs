//! iOS: aplicaciones .ipa y paquetes .deb de jailbreak (Theos/Logos).
//!
//! IPA: Info.plist, perfil, ejecutable principal por arquitectura (cifrado
//! FairPlay, dylibs enlazadas, versión mínima, entitlements), frameworks,
//! extensiones, motores (Flutter, React Native, Unity…), detección de
//! jailbreak y dylibs inyectadas (IPAs modificadas).
//!
//! .deb: control, scripts del mantenedor, rootful/rootless/roothide, tweaks
//! de MobileSubstrate con su filtro y, gracias a los símbolos que genera
//! Logos (`_logos_method$grupo$Clase$selector`), qué clases y métodos hookea.

use crate::apple;
use reva_artifacts::util::{find, read_zip};
use reva_artifacts::{Input, Report};
use reva_core::evidence::{Coverage, Location};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

pub fn sniff_ipa(i: &Input) -> bool {
    reva_artifacts::util::is_zip(&i.bytes)
        && (i.ext() == "ipa" || find(&i.bytes[..i.bytes.len().min(1 << 20)], b"Payload/").is_some())
        && find(&i.bytes, b".app/Info.plist").is_some()
}

pub fn sniff_deb(i: &Input) -> bool {
    i.bytes.starts_with(b"!<arch>\n") && find(&i.bytes[..i.bytes.len().min(4096)], b"debian-binary").is_some()
}

const JB_MARKERS: &[&str] = &[
    "/Applications/Cydia.app", "cydia://", "/Library/MobileSubstrate", "MobileSubstrate", "/bin/bash", "/usr/sbin/sshd", "/etc/apt",
    "/private/var/lib/apt", "frida-server", "frida", "/usr/lib/frida", "Sileo", "/var/jb", "substrate", "libhooker", "ellekit", "checkra1n",
    "unc0ver", "palera1n", "Dopamine", "/.bootstrapped", "/usr/bin/ssh", "TrollStore",
];

fn cpu_name(t: u32, sub: u32) -> String {
    match t {
        0x0100_000c => if sub & 0xff == 2 { "arm64e".into() } else { "arm64".into() },
        12 => "armv7".into(),
        0x0100_0007 => "x86_64".into(),
        7 => "i386".into(),
        _ => format!("cpu {t:#x}"),
    }
}

/// Resumen de un Mach-O (fino o fat) para IPA/deb.
pub fn macho_summary(b: &[u8]) -> Value {
    use goblin::mach::{Mach, MachO};
    fn one(m: &MachO, raw: &[u8]) -> Value {
        let mut crypt = None;
        let mut minos = None;
        let mut has_sig = false;
        for lc in &m.load_commands {
            use goblin::mach::load_command::CommandVariant as C;
            match &lc.command {
                C::EncryptionInfo32(e) => crypt = Some(e.cryptid),
                C::EncryptionInfo64(e) => crypt = Some(e.cryptid),
                C::VersionMinIphoneos(v) => minos = Some(format!("{}.{}", v.version >> 16, (v.version >> 8) & 0xff)),
                C::BuildVersion(v) => minos = Some(format!("{}.{} (plataforma {})", v.minos >> 16, (v.minos >> 8) & 0xff, v.platform)),
                C::CodeSignature(_) => has_sig = true,
                _ => {}
            }
        }
        let syms: Vec<String> = m
            .symbols()
            .filter_map(Result::ok)
            .map(|(n, _)| n.to_string())
            .take(400_000)
            .collect();
        json!({
            "arch": cpu_name(m.header.cputype, m.header.cpusubtype), "filetype": m.header.filetype, "pie": m.header.flags & 0x0020_0000 != 0,
            "encrypted": crypt.map(|c| c != 0), "cryptid": crypt, "min_os": minos, "code_signature": has_sig,
            "linked_libraries": m.libs.iter().filter(|l| **l != "self").map(|s| s.to_string()).collect::<Vec<_>>(),
            "symbols": syms.len(), "logos_hooks": logos_hooks(&syms), "entitlements": apple::macho_entitlements(raw),
        })
    }
    match Mach::parse(b) {
        Ok(Mach::Binary(m)) => json!({ "fat": false, "slices": [one(&m, b)] }),
        Ok(Mach::Fat(f)) => {
            let mut v = Vec::new();
            if let Ok(arches) = f.arches() {
                for a in arches {
                    let s = a.offset as usize;
                    let e = s + a.size as usize;
                    if let Some(sl) = b.get(s..e) {
                        if let Ok(m) = MachO::parse(sl, 0) {
                            v.push(one(&m, sl));
                        }
                    }
                }
            }
            json!({ "fat": true, "slices": v })
        }
        Err(e) => json!({ "error": e.to_string() }),
    }
}

/// Hooks de Logos a partir de sus símbolos: `_logos_method$grupo$Clase$sel$parts$`.
pub fn logos_hooks(syms: &[String]) -> Value {
    let mut hooks: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut groups = BTreeSet::new();
    let mut functions = BTreeSet::new();
    for s in syms {
        let s = s.trim_start_matches('_');
        if let Some(rest) = s.strip_prefix("logos_method$").or_else(|| s.strip_prefix("logos_meta_method$")) {
            let meta = s.starts_with("logos_meta_method$");
            let parts: Vec<&str> = rest.split('$').collect();
            if parts.len() >= 3 {
                groups.insert(parts[0].to_string());
                let cls = parts[1].to_string();
                let sel: Vec<&str> = parts[2..].to_vec();
                // los ':' del selector se codifican como '$'
                let sel = if sel.len() > 1 { format!("{}:", sel.iter().filter(|x| !x.is_empty()).cloned().collect::<Vec<_>>().join(":")) } else { sel.concat() };
                hooks.entry(cls).or_default().insert(format!("{}{sel}", if meta { "+" } else { "-" }));
            }
        } else if let Some(rest) = s.strip_prefix("logos_function$") {
            functions.insert(rest.split('$').next_back().unwrap_or(rest).to_string());
        }
    }
    if hooks.is_empty() && functions.is_empty() {
        return Value::Null;
    }
    json!({ "groups": groups, "classes": hooks.iter().map(|(c, m)| json!({ "class": c, "methods": m })).collect::<Vec<_>>(), "functions": functions, "hooked_methods": hooks.values().map(BTreeSet::len).sum::<usize>() })
}

fn jb_markers(b: &[u8]) -> Vec<&'static str> {
    JB_MARKERS.iter().filter(|m| find(b, m.as_bytes()).is_some()).copied().collect()
}

pub fn inspect_ipa(i: &Input) -> Result<Report, String> {
    let names: Vec<String> = {
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(&i.bytes)).map_err(|e| format!("IPA inválida: {e}"))?;
        (0..z.len()).filter_map(|k| z.by_index(k).ok().map(|f| f.name().to_string())).collect()
    };
    let info_name = names
        .iter()
        .filter(|n| n.starts_with("Payload/") && n.ends_with(".app/Info.plist") && n.matches('/').count() == 2)
        .min_by_key(|n| n.len())
        .cloned()
        .ok_or("no hay Payload/*.app/Info.plist")?;
    let app = info_name.trim_end_matches("Info.plist").to_string();
    let want = |n: &str| n == info_name || n == format!("{app}embedded.mobileprovision") || (n.starts_with(&format!("{app}PlugIns/")) && n.ends_with(".appex/Info.plist"));
    let files: Vec<(String, Vec<u8>)> = read_zip(&i.bytes, &want, 64 << 20)?.into_iter().filter_map(|f| Some((f.name, f.data?))).collect();
    let get = |n: &str| files.iter().find(|(a, _)| a == n).map(|(_, b)| b.as_slice());
    let info = apple::plist_to_json(get(&info_name).ok_or("Info.plist ilegible")?)?;
    let exe_name = info["CFBundleExecutable"].as_str().unwrap_or("").to_string();
    let exe_path = format!("{app}{exe_name}");
    let exe = read_zip(&i.bytes, &|n: &str| n == exe_path, 1 << 30)?.into_iter().find_map(|x| x.data);
    let mut rep = Report::new("ipa", "", Value::Null);
    let main = exe.as_deref().map(macho_summary);
    let encrypted = main.as_ref().and_then(|m| m["slices"].as_array()).is_some_and(|s| s.iter().any(|x| x["encrypted"] == json!(true)));
    if encrypted {
        rep = rep.limit("fairplay_encrypted", "el ejecutable está cifrado con FairPlay (cryptid=1): el código no es analizable hasta descifrarlo en un dispositivo (p. ej. con un dumper)");
    }
    let provisioning = get(&format!("{app}embedded.mobileprovision")).and_then(apple::embedded_plist).map(|p| apple::provision_summary(&p));
    let rel: Vec<&str> = names.iter().filter_map(|n| n.strip_prefix(app.as_str())).collect();
    let frameworks: BTreeSet<String> = rel.iter().filter_map(|n| n.strip_prefix("Frameworks/")).filter_map(|n| n.split('/').next()).filter(|n| !n.is_empty()).map(str::to_string).collect();
    let plugins: Vec<Value> = files
        .iter()
        .filter(|(n, _)| n.ends_with(".appex/Info.plist"))
        .filter_map(|(n, b)| {
            let p = apple::plist_to_json(b).ok()?;
            Some(json!({ "name": n.trim_start_matches(&app).trim_end_matches("/Info.plist"), "bundle_id": p["CFBundleIdentifier"], "extension_point": p["NSExtension"]["NSExtensionPointIdentifier"] }))
        })
        .collect();
    // dylibs fuera de Frameworks/ → posible inyección (IPA modificada)
    let loose_dylibs: Vec<&str> = rel.iter().filter(|n| n.ends_with(".dylib") && !n.starts_with("Frameworks/")).copied().collect();
    let injected: Vec<String> = main
        .as_ref()
        .and_then(|m| m["slices"][0]["linked_libraries"].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|l| l.as_str())
        .filter(|l| (l.starts_with("@executable_path/") || l.starts_with("@rpath/")) && l.ends_with(".dylib") && !l.contains("libswift"))
        .map(str::to_string)
        .collect();
    let mut engines = Vec::new();
    for (k, v) in [("Flutter.framework", "Flutter"), ("App.framework", "Flutter (Dart AOT)"), ("UnityFramework.framework", "Unity"), ("hermes.framework", "React Native (Hermes)"), ("Xamarin", "Xamarin")] {
        if frameworks.iter().any(|f| f.contains(k)) {
            engines.push(v);
        }
    }
    if rel.iter().any(|n| n.ends_with("main.jsbundle")) {
        engines.push("React Native");
    }
    if rel.iter().any(|n| n.starts_with("www/") && n.ends_with("cordova.js")) {
        engines.push("Cordova");
    }
    if rel.iter().any(|n| n.ends_with(".dll")) {
        engines.push(".NET (Xamarin/MAUI)");
    }
    let markers = exe.as_deref().map(jb_markers).unwrap_or_default();
    let mut by_ext: BTreeMap<String, u64> = BTreeMap::new();
    for n in &rel {
        if let Some((_, e)) = n.rsplit_once('.') {
            if e.len() <= 8 && !e.contains('/') {
                *by_ext.entry(e.to_lowercase()).or_default() += 1;
            }
        }
    }
    let summary = apple::info_summary(&info);
    rep.summary = format!(
        "IPA {} {} ({}): {} frameworks, {} extensiones{}{}",
        info["CFBundleIdentifier"].as_str().unwrap_or("?"),
        info["CFBundleShortVersionString"].as_str().unwrap_or(""),
        if encrypted { "cifrada" } else { "descifrada" },
        frameworks.len(),
        plugins.len(),
        if engines.is_empty() { String::new() } else { format!(", motor: {}", engines.join(", ")) },
        if injected.is_empty() && loose_dylibs.is_empty() { String::new() } else { ", con dylibs inyectadas".into() }
    );
    rep = rep.loc(Location::file(exe_path.clone()).fact("ejecutable principal"));
    if !injected.is_empty() {
        rep = rep.limit("injected_dylibs", format!("el ejecutable carga dylibs del propio bundle fuera de los frameworks del SDK: {} (IPA modificada o con tweaks inyectados)", injected.join(", ")));
    }
    rep.data = json!({
        "app": app.trim_start_matches("Payload/").trim_end_matches('/'), "info": summary, "bundle_id": info["CFBundleIdentifier"], "version": info["CFBundleShortVersionString"], "build": info["CFBundleVersion"],
        "minimum_os": info["MinimumOSVersion"], "device_family": info["UIDeviceFamily"], "executable": exe_name, "main_binary": main,
        "provisioning": provisioning, "frameworks": frameworks, "plugins": plugins, "engines": engines,
        "injected_dylibs": injected, "loose_dylibs": loose_dylibs, "sc_info": rel.iter().any(|n| n.starts_with("SC_Info/")),
        "jailbreak_detection_markers": markers, "files": rel.len(), "by_extension": by_ext,
    });
    rep.coverage = Coverage::complete(rel.len() as u64);
    Ok(rep)
}

fn decompress(name: &str, data: &[u8]) -> Result<Vec<u8>, String> {
    let max = 512u64 << 20;
    let mut out = Vec::new();
    if name.ends_with(".gz") {
        flate2::read::GzDecoder::new(data).take(max).read_to_end(&mut out).map_err(|e| e.to_string())?;
    } else if name.ends_with(".xz") {
        lzma_rs::xz_decompress(&mut std::io::Cursor::new(data), &mut out).map_err(|e| e.to_string())?;
    } else if name.ends_with(".lzma") {
        lzma_rs::lzma_decompress(&mut std::io::Cursor::new(data), &mut out).map_err(|e| e.to_string())?;
    } else if name.ends_with(".zst") {
        let mut d = ruzstd::decoding::StreamingDecoder::new(std::io::Cursor::new(data)).map_err(|e| e.to_string())?;
        d.by_ref().take(max).read_to_end(&mut out).map_err(|e| e.to_string())?;
    } else if name.ends_with(".tar") {
        out = data.to_vec();
    } else {
        return Err(format!("compresión no soportada: {name}"));
    }
    Ok(out)
}

/// Miembros de un archivo `ar`.
pub fn ar_members(b: &[u8]) -> Vec<(String, &[u8])> {
    let mut v = Vec::new();
    let mut p = 8;
    while p + 60 <= b.len() {
        let h = &b[p..p + 60];
        let name = String::from_utf8_lossy(&h[..16]).trim().trim_end_matches('/').to_string();
        let size: usize = String::from_utf8_lossy(&h[48..58]).trim().parse().unwrap_or(0);
        let start = p + 60;
        let Some(data) = b.get(start..start + size) else { break };
        v.push((name, data));
        p = start + size + (size & 1);
    }
    v
}

fn tar_entries(t: &[u8], want: &dyn Fn(&str) -> bool, max_read: usize) -> (Vec<(String, u64, u32)>, BTreeMap<String, Vec<u8>>) {
    let mut list = Vec::new();
    let mut got = BTreeMap::new();
    let mut a = tar::Archive::new(std::io::Cursor::new(t));
    if let Ok(es) = a.entries() {
        for e in es.flatten().take(200_000) {
            let mut e = e;
            let path = e.path().map(|p| p.to_string_lossy().trim_start_matches("./").to_string()).unwrap_or_default();
            let size = e.header().size().unwrap_or(0);
            let mode = e.header().mode().unwrap_or(0);
            if want(&path) && (size as usize) <= max_read {
                let mut buf = Vec::new();
                if e.read_to_end(&mut buf).is_ok() {
                    got.insert(path.clone(), buf);
                }
            }
            if !path.is_empty() {
                list.push((path, size, mode));
            }
        }
    }
    (list, got)
}

pub fn inspect_deb(i: &Input) -> Result<Report, String> {
    let members = ar_members(&i.bytes);
    let ctl = members.iter().find(|(n, _)| n.starts_with("control.tar")).ok_or("sin control.tar")?;
    let dat = members.iter().find(|(n, _)| n.starts_with("data.tar")).ok_or("sin data.tar")?;
    let mut rep = Report::new("deb_package", "", Value::Null);
    let ctl_tar = decompress(&ctl.0, ctl.1)?;
    let (_, cfiles) = tar_entries(&ctl_tar, &|_| true, 1 << 20);
    let control_text = cfiles.get("control").map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
    let mut control = serde_json::Map::new();
    let mut last = String::new();
    for l in control_text.lines() {
        if l.starts_with(' ') || l.starts_with('\t') {
            if let Some(Value::String(s)) = control.get_mut(&last) {
                s.push('\n');
                s.push_str(l.trim());
            }
        } else if let Some((k, v)) = l.split_once(':') {
            last = k.trim().to_string();
            control.insert(last.clone(), json!(v.trim()));
        }
    }
    let scripts: Vec<Value> = ["preinst", "postinst", "prerm", "postrm", "extrainst_", "triggers"]
        .iter()
        .filter_map(|s| cfiles.get(*s).map(|b| json!({ "name": s, "size": b.len(), "content": String::from_utf8_lossy(&b[..b.len().min(4000)]) })))
        .collect();
    let (data_tar, data_err) = match decompress(&dat.0, dat.1) {
        Ok(d) => (d, None),
        Err(e) => (Vec::new(), Some(e)),
    };
    if let Some(e) = &data_err {
        rep = rep.limit("data_compression", format!("no se pudo descomprimir {}: {e}", dat.0));
    }
    let is_tweak_file = |p: &str| {
        (p.contains("MobileSubstrate/DynamicLibraries/") || p.contains("/TweakInject/") || p.contains("PreferenceBundles/") || p.contains("PreferenceLoader/"))
            && (p.ends_with(".dylib") || p.ends_with(".plist") || p.contains(".bundle/"))
            || p.ends_with(".dylib")
            || p.contains("LaunchDaemons/") && p.ends_with(".plist")
    };
    let (files, got) = tar_entries(&data_tar, &is_tweak_file, 128 << 20);
    let arch = control.get("Architecture").and_then(Value::as_str).unwrap_or("").to_string();
    let rootless = files.iter().any(|(p, _, _)| p.starts_with("var/jb/")) || arch == "iphoneos-arm64";
    let roothide = arch == "iphoneos-arm64e";
    let mut tweaks = Vec::new();
    for (p, b) in &got {
        if !p.ends_with(".dylib") {
            continue;
        }
        let filter_path = format!("{}.plist", p.trim_end_matches(".dylib"));
        let filter = got.get(&filter_path).and_then(|f| apple::plist_to_json(f).ok());
        let m = macho_summary(b);
        let deps: Vec<Value> = m["slices"][0]["linked_libraries"].as_array().cloned().unwrap_or_default();
        let own = p.rsplit('/').next().unwrap_or("");
        let hook_lib = deps
            .iter()
            .filter_map(Value::as_str)
            .filter(|l| !l.ends_with(own))
            .find(|l| {
                let l = l.to_lowercase();
                ["substrate", "ellekit", "libhooker", "substitute"].iter().any(|k| l.contains(k))
            })
            .map(str::to_string);
        tweaks.push(json!({
            "dylib": p, "size": b.len(), "filter": filter.as_ref().map(|f| json!({ "bundles": f["Filter"]["Bundles"], "executables": f["Filter"]["Executables"], "classes": f["Filter"]["Classes"], "mode": f["Filter"]["Mode"] })),
            "hooking_library": hook_lib, "binary": m, "jailbreak_paths": jb_markers(b),
        }));
    }
    let hooked: usize = tweaks.iter().map(|t| t["binary"]["slices"][0]["logos_hooks"]["hooked_methods"].as_u64().unwrap_or(0) as usize).sum();
    let daemons: Vec<&str> = files.iter().filter(|(p, _, _)| p.contains("LaunchDaemons/") && p.ends_with(".plist")).map(|(p, _, _)| p.as_str()).collect();
    let apps: BTreeSet<String> = files.iter().filter_map(|(p, _, _)| p.split_once("Applications/").and_then(|(_, r)| r.split('/').next()).filter(|a| a.ends_with(".app")).map(str::to_string)).collect();
    let setuid: Vec<&str> = files.iter().filter(|(_, _, m)| m & 0o4000 != 0).map(|(p, _, _)| p.as_str()).collect();
    if !setuid.is_empty() {
        rep = rep.limit("setuid", format!("el paquete instala binarios setuid: {}", setuid.join(", ")));
    }
    if !scripts.is_empty() {
        rep = rep.limit("maintainer_scripts", "incluye scripts del mantenedor que se ejecutan como root al instalar/desinstalar: revísalos");
    }
    rep.summary = format!(
        "paquete .deb {} {} ({}{}): {} ficheros, {} tweaks, {} métodos hookeados",
        control.get("Package").and_then(Value::as_str).unwrap_or("?"),
        control.get("Version").and_then(Value::as_str).unwrap_or(""),
        if arch.is_empty() { "?" } else { &arch },
        if roothide { ", roothide" } else if rootless { ", rootless" } else { ", rootful" },
        files.len(),
        tweaks.len(),
        hooked
    );
    rep.data = json!({
        "control": control, "architecture": arch, "jailbreak_layout": if roothide { "roothide" } else if rootless { "rootless (/var/jb)" } else { "rootful" },
        "maintainer_scripts": scripts, "tweaks": tweaks, "launch_daemons": daemons, "applications": apps, "setuid": setuid,
        "files": files.iter().take(5000).map(|(p, s, m)| json!({ "path": p, "size": s, "mode": format!("{m:o}") })).collect::<Vec<_>>(), "file_count": files.len(),
        "members": members.iter().map(|(n, d)| json!({ "name": n, "size": d.len() })).collect::<Vec<_>>(),
    });
    rep.coverage = Coverage::complete(files.len() as u64);
    Ok(rep)
}
