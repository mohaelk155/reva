//! Aplicaciones JavaScript / Electron: módulos, imports, source maps, rutas,
//! endpoints, IPC, configuración de seguridad, add-ons nativos, ASAR y fuses.
// `Value[..]` de serde_json devuelve Null si falta la clave (no entra en pánico);
// los slices de texto se toman con offsets de coincidencias de regex.
#![allow(clippy::indexing_slicing)]

pub mod asar;

use regex::Regex;
use reva_artifacts::{Input, Kind, Report};
use reva_core::evidence::{Coverage, Location};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Fichero virtual (de disco, de un ASAR o suelto).
pub struct VFile {
    pub path: String,
    pub bytes: Vec<u8>,
    /// Origen: "dir", "asar", "asar.unpacked"…
    pub origin: String,
}

struct Rx {
    require: Regex,
    import: Regex,
    dyn_import: Regex,
    routes: Regex,
    fetch: Regex,
    axios: Regex,
    url: Regex,
    ipc_main: Regex,
    ipc_renderer: Regex,
    bridge: Regex,
    wc_send: Regex,
    smap: Regex,
    insecure: Regex,
    risky: Regex,
}

fn rx() -> Option<&'static Rx> {
    static R: OnceLock<Option<Rx>> = OnceLock::new();
    R.get_or_init(|| {
        Some(Rx {
            require: Regex::new(r#"\brequire\s*\(\s*['"`]([^'"`\n]{1,200})['"`]\s*\)"#).ok()?,
            import: Regex::new(r#"\b(?:import|export)\s+(?:type\s+)?(?:[\w*${}\s,]+?\s+from\s+)?['"]([^'"\n]{1,200})['"]"#).ok()?,
            dyn_import: Regex::new(r#"\bimport\s*\(\s*['"`]([^'"`\n]{1,200})['"`]\s*\)"#).ok()?,
            routes: Regex::new(r#"\b(app|router|server|fastify|api|r)\.(get|post|put|delete|patch|all|use|options|head)\s*\(\s*['"`](/[^'"`\n]{0,200})['"`]"#).ok()?,
            fetch: Regex::new(r#"\bfetch\s*\(\s*['"`]([^'"`\n]{1,300})['"`]"#).ok()?,
            axios: Regex::new(r#"\baxios\s*\.\s*(get|post|put|delete|patch|request)\s*\(\s*['"`]([^'"`\n]{1,300})['"`]"#).ok()?,
            url: Regex::new(r#"['"`]((?:https?|wss?)://[^'"`\s<>]{3,300})['"`]"#).ok()?,
            ipc_main: Regex::new(r#"\bipcMain\s*\.\s*(handle|handleOnce|on|once)\s*\(\s*['"`]([^'"`\n]{1,200})['"`]"#).ok()?,
            ipc_renderer: Regex::new(r#"\bipcRenderer\s*\.\s*(invoke|send|sendSync|sendTo|on|once|postMessage)\s*\(\s*['"`]([^'"`\n]{1,200})['"`]"#).ok()?,
            bridge: Regex::new(r#"\bcontextBridge\s*\.\s*exposeInMainWorld\s*\(\s*['"`]([^'"`\n]{1,100})['"`]"#).ok()?,
            wc_send: Regex::new(r#"\bwebContents\s*\.\s*send\s*\(\s*['"`]([^'"`\n]{1,200})['"`]"#).ok()?,
            smap: Regex::new(r#"//[#@]\s*sourceMappingURL\s*=\s*(\S+)"#).ok()?,
            insecure: Regex::new(r#"\b(nodeIntegration|nodeIntegrationInWorker|nodeIntegrationInSubFrames|allowRunningInsecureContent|enableRemoteModule|experimentalFeatures|webviewTag)\s*:\s*true\b|\b(contextIsolation|sandbox|webSecurity)\s*:\s*false\b"#).ok()?,
            risky: Regex::new(r#"\b(shell\s*\.\s*openExternal|child_process|execSync|spawnSync|\beval\s*\(|new\s+Function\s*\(|setPermissionRequestHandler|process\.dlopen|vm\.runIn\w+|dangerouslySetInnerHTML|innerHTML\s*=)"#).ok()?,
        })
    })
    .as_ref()
}

const NODE_BUILTINS: &[&str] = &[
    "assert",
    "async_hooks",
    "buffer",
    "child_process",
    "cluster",
    "console",
    "constants",
    "crypto",
    "dgram",
    "diagnostics_channel",
    "dns",
    "domain",
    "events",
    "fs",
    "fs/promises",
    "http",
    "http2",
    "https",
    "inspector",
    "module",
    "net",
    "os",
    "path",
    "perf_hooks",
    "process",
    "punycode",
    "querystring",
    "readline",
    "repl",
    "stream",
    "string_decoder",
    "sys",
    "timers",
    "tls",
    "trace_events",
    "tty",
    "url",
    "util",
    "v8",
    "vm",
    "wasi",
    "worker_threads",
    "zlib",
];

fn line_of(text: &str, off: usize) -> usize {
    text.as_bytes()
        .get(..off)
        .map_or(0, |b| b.iter().filter(|&&c| c == b'\n').count())
        + 1
}

fn is_js(p: &str) -> bool {
    let l = p.to_ascii_lowercase();
    [
        ".js", ".mjs", ".cjs", ".jsx", ".ts", ".tsx", ".vue", ".svelte",
    ]
    .iter()
    .any(|e| l.ends_with(e))
        && !l.ends_with(".d.ts")
}

/// Fuses de Electron a partir del ejecutable.
pub fn electron_fuses(b: &[u8]) -> Option<Value> {
    const SENTINEL: &[u8] = b"dL7pKGdnNz796PbbjQWNKmHXBZaB9tsX";
    let p = reva_artifacts::util::find(b, SENTINEL)?;
    let ver = *b.get(p + SENTINEL.len())?;
    let n = usize::from(*b.get(p + SENTINEL.len() + 1)?);
    let states = b.get(p + SENTINEL.len() + 2..p + SENTINEL.len() + 2 + n)?;
    let names = [
        "RunAsNode",
        "EnableCookieEncryption",
        "EnableNodeOptionsEnvironmentVariable",
        "EnableNodeCliInspectArguments",
        "EnableEmbeddedAsarIntegrityValidation",
        "OnlyLoadAppFromAsar",
        "LoadBrowserProcessSpecificV8Snapshot",
        "GrantFileProtocolExtraPrivileges",
    ];
    let mut m = serde_json::Map::new();
    for (k, s) in states.iter().enumerate() {
        let v = match s {
            b'1' => json!("enabled"),
            b'0' => json!("disabled"),
            b'r' => json!("removed"),
            _ => json!("unknown"),
        };
        m.insert(
            names
                .get(k)
                .map_or_else(|| format!("fuse_{k}"), |n| (*n).to_string()),
            v,
        );
    }
    let electron = reva_artifacts::util::find(b, b"Electron/").and_then(|q| {
        let v: String = b
            .get(q + 9..q + 30)?
            .iter()
            .take_while(|c| c.is_ascii_digit() || **c == b'.')
            .map(|&c| c as char)
            .collect();
        (!v.is_empty()).then_some(v)
    });
    Some(json!({ "offset": p, "wire_version": ver, "fuses": m, "electron_version": electron }))
}

fn native_exports(b: &[u8]) -> Vec<String> {
    match goblin::Object::parse(b) {
        Ok(goblin::Object::Elf(e)) => e
            .dynsyms
            .iter()
            .filter(|s| s.st_value != 0 && s.st_bind() == goblin::elf::sym::STB_GLOBAL)
            .filter_map(|s| e.dynstrtab.get_at(s.st_name).map(str::to_string))
            .take(500)
            .collect(),
        Ok(goblin::Object::PE(p)) => p
            .exports
            .iter()
            .filter_map(|x| x.name.map(str::to_string))
            .take(500)
            .collect(),
        Ok(goblin::Object::Mach(goblin::mach::Mach::Binary(m))) => m
            .exports()
            .map(|x| x.into_iter().map(|e| e.name).take(500).collect())
            .unwrap_or_default(),
        _ => vec![],
    }
}

/// Analiza un conjunto de ficheros.
pub fn analyze_files(files: &[VFile], exe: Option<&[u8]>) -> Report {
    let mut rep = Report::new("javascript_application", "", Value::Null);
    let Some(rx) = rx() else {
        return rep.limit("internal", "no se pudieron compilar las expresiones");
    };
    let mut packages = Vec::new();
    let mut imports: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut routes = Vec::new();
    let mut endpoints: Vec<Value> = Vec::new();
    let mut urls: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut ipc_main = Vec::new();
    let mut ipc_renderer = Vec::new();
    let mut bridges = Vec::new();
    let mut insecure = Vec::new();
    let mut risky = Vec::new();
    let mut maps = Vec::new();
    let mut natives = Vec::new();
    let mut js_count = 0usize;
    let mut js_bytes = 0usize;
    let mut skipped_big = 0usize;
    let names: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
    for f in files {
        let p = f.path.as_str();
        if p.ends_with("package.json") && !p.contains("node_modules/") || p == "package.json" {
            if let Ok(v) = serde_json::from_slice::<Value>(&f.bytes) {
                let deps = |k: &str| {
                    v.get(k)
                        .and_then(Value::as_object)
                        .map(|o| {
                            o.iter()
                                .map(|(n, ver)| json!({ "name": n, "version": ver }))
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default()
                };
                packages.push(json!({
                    "path": p, "name": v["name"], "version": v["version"], "main": v["main"], "type": v["type"],
                    "electron": v["devDependencies"]["electron"].as_str().or(v["dependencies"]["electron"].as_str()),
                    "dependencies": deps("dependencies"), "dev_dependencies": deps("devDependencies"), "scripts": v["scripts"],
                }));
            }
            continue;
        }
        if p.ends_with(".node") && reva_artifacts::is_native(&f.bytes) {
            let ex = native_exports(&f.bytes);
            let napi = ex.iter().any(|e| {
                e.contains("napi_register_module") || e.starts_with("node_register_module")
            });
            natives.push(json!({ "path": p, "origin": f.origin, "size": f.bytes.len(), "napi": napi, "exports": ex }));
            continue;
        }
        if p.ends_with(".map") {
            if let Ok(v) = serde_json::from_slice::<Value>(&f.bytes) {
                if v.get("mappings").is_some() {
                    let srcs: Vec<Value> = v["sources"].as_array().cloned().unwrap_or_default();
                    let with_content = v["sourcesContent"]
                        .as_array()
                        .map_or(0, |a| a.iter().filter(|x| x.is_string()).count());
                    maps.push(json!({ "path": p, "file": v["file"], "sources": srcs, "sources_with_content": with_content }));
                }
            }
            continue;
        }
        if !is_js(p) && !p.ends_with(".html") && !p.ends_with(".htm") {
            continue;
        }
        if p.contains("node_modules/") {
            continue; // dependencias: se cuentan aparte
        }
        if f.bytes.len() > 16 << 20 {
            skipped_big += 1;
            continue;
        }
        js_count += 1;
        js_bytes += f.bytes.len();
        let text = String::from_utf8_lossy(&f.bytes);
        let loc = |off: usize, fact: String| {
            Location::file(p.to_string()).fact(format!("{fact} (línea {})", line_of(&text, off)))
        };
        let mut add_imp = |m: &str| {
            let e = imports.entry(m.to_string()).or_default();
            if !e.iter().any(|x| x == p) && e.len() < 50 {
                e.push(p.to_string());
            }
        };
        for c in rx
            .require
            .captures_iter(&text)
            .chain(rx.import.captures_iter(&text))
            .chain(rx.dyn_import.captures_iter(&text))
        {
            if let Some(m) = c.get(1) {
                add_imp(m.as_str());
            }
        }
        for c in rx.routes.captures_iter(&text) {
            if let (Some(o), Some(m), Some(r)) = (c.get(0), c.get(2), c.get(3)) {
                routes.push(json!({ "method": m.as_str().to_ascii_uppercase(), "path": r.as_str(), "file": p, "line": line_of(&text, o.start()), "framework_object": c.get(1).map(|x| x.as_str()) }));
            }
        }
        for c in rx.fetch.captures_iter(&text) {
            if let (Some(o), Some(u)) = (c.get(0), c.get(1)) {
                endpoints.push(json!({ "client": "fetch", "method": null, "target": u.as_str(), "file": p, "line": line_of(&text, o.start()) }));
            }
        }
        for c in rx.axios.captures_iter(&text) {
            if let (Some(o), Some(m), Some(u)) = (c.get(0), c.get(1), c.get(2)) {
                endpoints.push(json!({ "client": "axios", "method": m.as_str().to_ascii_uppercase(), "target": u.as_str(), "file": p, "line": line_of(&text, o.start()) }));
            }
        }
        for c in rx.url.captures_iter(&text) {
            if let Some(u) = c.get(1) {
                let s = u.as_str().trim_end_matches(['\\', ',', ')']).to_string();
                if s.contains("www.w3.org/") || s.contains("schemas.") {
                    continue;
                }
                let e = urls.entry(s).or_default();
                if !e.iter().any(|x| x == p) && e.len() < 20 {
                    e.push(p.to_string());
                }
            }
        }
        for c in rx.ipc_main.captures_iter(&text) {
            if let (Some(o), Some(k), Some(ch)) = (c.get(0), c.get(1), c.get(2)) {
                ipc_main.push(json!({ "channel": ch.as_str(), "kind": k.as_str(), "file": p, "line": line_of(&text, o.start()) }));
                rep.locations.push(loc(
                    o.start(),
                    format!("ipcMain.{} '{}'", k.as_str(), ch.as_str()),
                ));
            }
        }
        for c in rx
            .ipc_renderer
            .captures_iter(&text)
            .chain(rx.wc_send.captures_iter(&text))
        {
            let (Some(o), Some(ch)) = (c.get(0), c.get(c.len() - 1)) else {
                continue;
            };
            let kind = if c.len() == 3 {
                c.get(1).map_or("send", |x| x.as_str())
            } else {
                "webContents.send"
            };
            ipc_renderer.push(json!({ "channel": ch.as_str(), "kind": kind, "file": p, "line": line_of(&text, o.start()) }));
        }
        for c in rx.bridge.captures_iter(&text) {
            if let (Some(o), Some(n)) = (c.get(0), c.get(1)) {
                bridges.push(
                    json!({ "api_key": n.as_str(), "file": p, "line": line_of(&text, o.start()) }),
                );
            }
        }
        for m in rx.insecure.find_iter(&text) {
            insecure.push(json!({ "setting": m.as_str().split_whitespace().collect::<String>(), "file": p, "line": line_of(&text, m.start()) }));
            rep.locations.push(loc(
                m.start(),
                format!("webPreferences inseguro: {}", m.as_str()),
            ));
        }
        for m in rx.risky.find_iter(&text) {
            if risky.len() < 500 {
                risky.push(json!({ "pattern": m.as_str().split_whitespace().collect::<String>(), "file": p, "line": line_of(&text, m.start()) }));
            }
        }
        for c in rx.smap.captures_iter(&text) {
            if let Some(u) = c.get(1) {
                let target = u.as_str().to_string();
                let resolved = if target.starts_with("data:") {
                    "inline".to_string()
                } else {
                    let dir = p.rsplit_once('/').map_or("", |(d, _)| d);
                    let cand = if dir.is_empty() {
                        target.clone()
                    } else {
                        format!("{dir}/{target}")
                    };
                    if names.contains(&cand.as_str()) {
                        cand
                    } else {
                        "missing".into()
                    }
                };
                maps.push(json!({ "referenced_by": p, "url": if target.starts_with("data:") { "data:…".to_string() } else { target }, "resolved": resolved }));
            }
        }
    }
    let node_modules: std::collections::BTreeSet<String> = files
        .iter()
        .filter_map(|f| {
            let i = f.path.find("node_modules/")?;
            let rest = &f.path[i + 13..];
            let mut it = rest.split('/');
            let a = it.next()?;
            Some(if a.starts_with('@') {
                format!("{a}/{}", it.next().unwrap_or(""))
            } else {
                a.to_string()
            })
        })
        .collect();
    let mut builtin = Vec::new();
    let mut external = Vec::new();
    let mut local = Vec::new();
    for (m, used) in &imports {
        let base = m.trim_start_matches("node:");
        if NODE_BUILTINS.contains(&base) || m == "electron" || m.starts_with("electron/") {
            builtin.push(json!({ "module": m, "used_in": used }));
        } else if m.starts_with('.') || m.starts_with('/') {
            local.push(json!({ "module": m, "used_in": used }));
        } else {
            external.push(json!({ "module": m, "used_in": used, "bundled": node_modules.contains(m.split('/').take(if m.starts_with('@') { 2 } else { 1 }).collect::<Vec<_>>().join("/").as_str()) }));
        }
    }
    // Emparejar canales IPC renderer ↔ main
    let main_ch: std::collections::BTreeSet<&str> = ipc_main
        .iter()
        .filter_map(|x| x["channel"].as_str())
        .collect();
    let rend_ch: std::collections::BTreeSet<&str> = ipc_renderer
        .iter()
        .filter_map(|x| x["channel"].as_str())
        .collect();
    let unhandled: Vec<&str> = rend_ch
        .iter()
        .filter(|c| !main_ch.contains(**c))
        .copied()
        .collect();
    let fuses = exe.and_then(electron_fuses);
    if let Some(f) = &fuses {
        if f["fuses"]["RunAsNode"] == "enabled" {
            rep = rep.limit(
                "electron_fuse",
                "fuse RunAsNode activo: ELECTRON_RUN_AS_NODE permite ejecutar el binario como Node",
            );
        }
        if f["fuses"]["EnableEmbeddedAsarIntegrityValidation"] != "enabled" {
            rep = rep.limit(
                "electron_fuse",
                "sin validación de integridad del ASAR: app.asar se puede modificar",
            );
        }
    }
    if skipped_big > 0 {
        rep = rep.limit(
            "too_large",
            format!("{skipped_big} ficheros JS de más de 16 MiB no se analizaron"),
        );
    }
    rep = rep.limit("lexical_analysis", "análisis léxico (expresiones regulares), no AST: código generado dinámicamente u ofuscado puede escapar");
    let electron = packages
        .iter()
        .find_map(|p| p["electron"].as_str().map(str::to_string))
        .or_else(|| {
            fuses
                .as_ref()
                .and_then(|f| f["electron_version"].as_str().map(str::to_string))
        });
    rep.summary = format!(
        "{} ficheros JS, {} imports externos, {} rutas, {} endpoints, IPC {}↔{}, {} ajustes inseguros, {} add-ons nativos{}",
        js_count,
        external.len(),
        routes.len(),
        endpoints.len(),
        main_ch.len(),
        rend_ch.len(),
        insecure.len(),
        natives.len(),
        electron.as_ref().map(|e| format!(", Electron {e}")).unwrap_or_default()
    );
    rep.data = json!({
        "files": files.len(), "js_files": js_count, "js_bytes": js_bytes, "packages": packages, "electron_version": electron,
        "imports": { "builtin": builtin, "external": external, "local_count": local.len() }, "bundled_node_modules": node_modules,
        "routes": routes, "endpoints": endpoints, "urls": urls, "ipc": { "main": ipc_main, "renderer": ipc_renderer, "context_bridge": bridges, "renderer_channels_without_main_handler": unhandled },
        "insecure_settings": insecure, "risky_calls": risky, "source_maps": maps, "native_addons": natives, "electron_fuses": fuses,
    });
    rep.coverage = Coverage::complete(js_count as u64);
    rep
}

/// Lee un directorio (con ASAR dentro si los hay) o un ASAR/JS suelto.
pub fn collect(path: &Path) -> Result<(Vec<VFile>, Option<Vec<u8>>), String> {
    let mut files = Vec::new();
    let mut exe = None;
    if path.is_dir() {
        let mut stack = vec![path.to_path_buf()];
        let mut total = 0u64;
        while let Some(d) = stack.pop() {
            let rd = std::fs::read_dir(&d).map_err(|e| format!("{}: {e}", d.display()))?;
            for e in rd.flatten() {
                let p = e.path();
                let rel = p
                    .strip_prefix(path)
                    .unwrap_or(&p)
                    .to_string_lossy()
                    .replace('\\', "/");
                if p.is_dir() {
                    if !rel.ends_with(".git") {
                        stack.push(p);
                    }
                    continue;
                }
                let len = e.metadata().map(|m| m.len()).unwrap_or(0);
                let lower = rel.to_ascii_lowercase();
                let interesting = lower.ends_with(".asar")
                    || lower.ends_with(".node")
                    || lower.ends_with(".json")
                    || lower.ends_with(".map")
                    || is_js(&lower)
                    || lower.ends_with(".html");
                let is_exe = !lower.contains('/')
                    && (lower.ends_with(".exe") || !lower.contains('.'))
                    && len > 1 << 20;
                if is_exe && exe.is_none() {
                    if let Ok(b) = std::fs::read(&p) {
                        if electron_fuses(&b).is_some() {
                            exe = Some(b);
                        }
                    }
                    continue;
                }
                if !interesting || len > 256 << 20 {
                    continue;
                }
                total += len;
                if total > 2 << 30 {
                    return Err("resource_constraint: más de 2 GiB de fuentes".into());
                }
                let b = std::fs::read(&p).map_err(|e| e.to_string())?;
                if asar::is_asar(&b) {
                    add_asar(&b, &rel, &mut files);
                } else {
                    files.push(VFile {
                        path: rel,
                        bytes: b,
                        origin: "dir".into(),
                    });
                }
            }
        }
        // también el ejecutable si está dentro de un nivel (p. ej. Contents/MacOS)
        files.sort_by(|a, b| a.path.cmp(&b.path));
    } else {
        let b = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if asar::is_asar(&b) {
            add_asar(&b, &name, &mut files);
        } else {
            files.push(VFile {
                path: name,
                bytes: b,
                origin: "file".into(),
            });
        }
    }
    Ok((files, exe))
}

fn add_asar(b: &[u8], rel: &str, files: &mut Vec<VFile>) {
    let Ok(a) = asar::parse(b) else { return };
    for e in &a.entries {
        if let Some(d) = a.read(b, e) {
            files.push(VFile {
                path: format!("{rel}/{}", e.path),
                bytes: d.to_vec(),
                origin: "asar".into(),
            });
        }
    }
}

pub fn analyze_path(path: &Path) -> Result<Report, String> {
    let (files, exe) = collect(path)?;
    if files.is_empty() {
        return Err("no se encontraron ficheros JavaScript/ASAR".into());
    }
    Ok(analyze_files(&files, exe.as_deref()))
}

/// Inspección del ASAR en sí (índice, integridad, unpacked).
pub fn inspect_asar(i: &Input) -> Result<Report, String> {
    let a = asar::parse(&i.bytes)?;
    let unpacked = a.entries.iter().filter(|e| e.unpacked).count();
    let with_int = a.entries.iter().filter(|e| e.integrity.is_some()).count();
    let total: u64 = a.entries.iter().map(|e| e.size).sum();
    let files: Vec<VFile> = a
        .entries
        .iter()
        .filter_map(|e| {
            a.read(&i.bytes, e).map(|d| VFile {
                path: e.path.clone(),
                bytes: d.to_vec(),
                origin: "asar".into(),
            })
        })
        .collect();
    let mut rep = analyze_files(&files, None);
    rep.kind = "asar".into();
    rep.summary = format!(
        "ASAR: {} ficheros ({} unpacked, {} con integridad), {} bytes — {}",
        a.entries.len(),
        unpacked,
        with_int,
        total,
        rep.summary
    );
    rep.data["asar"] = json!({
        "header_sha256": reva_artifacts::util::sha256(&a.header_hash_input), "entries": a.entries.len(), "unpacked": unpacked,
        "with_integrity": with_int, "data_start": a.data_start, "index": a.entries.iter().take(5000).collect::<Vec<_>>(),
    });
    if unpacked > 0 {
        rep = rep.limit(
            "asar_unpacked",
            "hay ficheros en app.asar.unpacked: analiza el directorio de la app para incluirlos",
        );
    }
    Ok(rep)
}

pub fn inspect_js(i: &Input) -> Result<Report, String> {
    Ok(analyze_files(
        &[VFile {
            path: i.name.clone(),
            bytes: i.bytes.clone(),
            origin: "file".into(),
        }],
        None,
    ))
}

pub fn sniff_js(i: &Input) -> bool {
    is_js(&i.name) || (i.name.ends_with(".map") && i.bytes.starts_with(b"{"))
}

pub fn sniff_asar(i: &Input) -> bool {
    asar::is_asar(&i.bytes)
}

pub fn kinds() -> Vec<Kind> {
    vec![
        Kind {
            id: "asar",
            title: "Electron ASAR archive",
            inspect: inspect_asar,
            sniff: sniff_asar,
        },
        Kind {
            id: "javascript",
            title: "JavaScript source/bundle",
            inspect: inspect_js,
            sniff: sniff_js,
        },
    ]
}

/// Ruta del ejecutable de Electron dentro de una carpeta de app.
pub fn find_electron_exe(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.is_file()
                && std::fs::read(p)
                    .ok()
                    .is_some_and(|b| electron_fuses(&b).is_some())
        })
}
