//! `environment-build`: entornos reproducibles para agentes.
//!
//! * Sesión web grabada (HAR o mitmproxy) → servidor que reproduce las
//!   respuestas, cada endpoint descrito como herramienta (tools.json), un
//!   registro de peticiones para evaluar al agente y su Dockerfile.
//! * App de escritorio Linux (binario ELF, AppImage, .deb o carpeta
//!   Electron) → contenedor con Xvfb + noVNC para amd64 o arm64, con las
//!   dependencias deducidas de DT_NEEDED.

use base64::Engine;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

const SERVER_PY: &str = r#"#!/usr/bin/env python3
# Servidor de reproducción generado por Reva (environment-build).
import base64, json, os, re, sys, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlsplit

HERE = os.path.dirname(os.path.abspath(__file__))
REC = json.load(open(os.path.join(HERE, "recordings.json"), encoding="utf-8"))
TOOLS = json.load(open(os.path.join(HERE, "tools.json"), encoding="utf-8"))
LOG = []

def template(path):
    return "/".join("{id}" if (s.isdigit() or (len(s) >= 16 and re.fullmatch(r"[0-9a-fA-F-]+", s))) else s for s in path.split("/"))

class H(BaseHTTPRequestHandler):
    def _send(self, status, headers, body):
        self.send_response(status)
        for k, v in headers:
            if k.lower() not in ("content-length", "transfer-encoding", "content-encoding", "connection"):
                self.send_header(k, v)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def _handle(self):
        u = urlsplit(self.path)
        n = int(self.headers.get("Content-Length") or 0)
        body = self.rfile.read(n) if n else b""
        if u.path == "/__reva/reset":
            LOG.clear(); return self._send(200, [("Content-Type", "application/json")], b'{"ok":true}')
        if u.path == "/__reva/requests":
            return self._send(200, [("Content-Type", "application/json")], json.dumps(LOG).encode())
        if u.path == "/__reva/tools":
            return self._send(200, [("Content-Type", "application/json")], json.dumps(TOOLS).encode())
        LOG.append({"t": time.time(), "method": self.command, "path": u.path, "query": u.query, "body": body.decode("utf-8", "replace")[:4000]})
        cands = [r for r in REC if r["method"] == self.command and r["path"] == u.path]
        exact = [r for r in cands if r["query"] == u.query]
        if not cands:
            cands = [r for r in REC if r["method"] == self.command and template(r["path"]) == template(u.path)]
        r = (exact or cands or [None])[0]
        if r is None:
            return self._send(404, [("Content-Type", "application/json")], json.dumps({"error": "sin grabación para " + self.command + " " + u.path}).encode())
        return self._send(r["status"] or 200, r["headers"], base64.b64decode(r["body_b64"]))

    do_GET = do_POST = do_PUT = do_PATCH = do_DELETE = do_OPTIONS = do_HEAD = _handle
    def log_message(self, *a): pass

if __name__ == "__main__":
    port = int(os.environ.get("PORT", sys.argv[1] if len(sys.argv) > 1 else 8080))
    print(f"reproduciendo {len(REC)} respuestas en :{port}", flush=True)
    ThreadingHTTPServer(("0.0.0.0", port), H).serve_forever()
"#;

struct Rec {
    method: String,
    url: String,
    status: i64,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    req_body: String,
}

fn split(u: &str) -> (String, String, String) {
    let rest = u.split_once("://").map_or(u, |x| x.1);
    let (hp, q) = rest.split_once('?').unwrap_or((rest, ""));
    let (h, p) = hp.split_once('/').map_or((hp, "/".to_string()), |(h, p)| (h, format!("/{p}")));
    (h.to_string(), p, q.split('#').next().unwrap_or("").to_string())
}

fn templ(p: &str) -> String {
    p.split('/')
        .map(|s| if !s.is_empty() && (s.chars().all(|c| c.is_ascii_digit()) || (s.len() >= 16 && s.chars().all(|c| c.is_ascii_hexdigit() || c == '-'))) { "{id}" } else { s })
        .collect::<Vec<_>>()
        .join("/")
}

fn load(path: &Path) -> Result<Vec<Rec>, String> {
    let b = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if reva_capture::http::is_mitm(&b) {
        let mut out = Vec::new();
        let mut pos = 0;
        while let Some((f, n)) = reva_capture::http::tnetstring(&b, pos, 0) {
            pos = n;
            let (Some(rq), Some(rs)) = (f.get("request"), f.get("response")) else { continue };
            let t = |v: Option<&reva_capture::http::Tn>| v.and_then(|x| x.text()).unwrap_or_default();
            let hdr = |v: Option<&reva_capture::http::Tn>| match v {
                Some(reva_capture::http::Tn::List(l)) => l.iter().filter_map(|x| match x { reva_capture::http::Tn::List(kv) if kv.len() == 2 => Some((kv[0].text()?, kv[1].text()?)), _ => None }).collect(),
                _ => vec![],
            };
            let body = match rs.get("content") { Some(reva_capture::http::Tn::Bytes(b)) => b.clone(), _ => vec![] };
            out.push(Rec {
                method: t(rq.get("method")),
                url: format!("{}://{}{}", t(rq.get("scheme")), t(rq.get("host")), t(rq.get("path"))),
                status: rs.get("status_code").and_then(|x| x.int()).unwrap_or(200),
                headers: hdr(rs.get("headers")),
                body,
                req_body: t(rq.get("content")),
            });
        }
        return Ok(out);
    }
    let v: Value = serde_json::from_slice(&b).map_err(|e| format!("HAR inválido: {e}"))?;
    let mut out = Vec::new();
    for e in v["log"]["entries"].as_array().into_iter().flatten() {
        let c = &e["response"]["content"];
        let text = c["text"].as_str().unwrap_or("");
        let body = if c["encoding"] == "base64" { base64::engine::general_purpose::STANDARD.decode(text).unwrap_or_default() } else { text.as_bytes().to_vec() };
        out.push(Rec {
            method: e["request"]["method"].as_str().unwrap_or("GET").to_string(),
            url: e["request"]["url"].as_str().unwrap_or("").to_string(),
            status: e["response"]["status"].as_i64().unwrap_or(200),
            headers: e["response"]["headers"].as_array().map(|h| h.iter().filter_map(|x| Some((x["name"].as_str()?.to_string(), x["value"].as_str()?.to_string()))).collect()).unwrap_or_default(),
            body,
            req_body: e["request"]["postData"]["text"].as_str().unwrap_or("").to_string(),
        });
    }
    Ok(out)
}

fn tool_name(method: &str, path: &str) -> String {
    let mut n = format!("{}_{}", method.to_lowercase(), path.replace("{id}", "by_id"));
    n = n.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
    while n.contains("__") {
        n = n.replace("__", "_");
    }
    n.trim_matches('_').chars().take(64).collect()
}

/// Entorno de reproducción a partir de una sesión web grabada.
pub fn from_web_session(capture: &Path, out: &Path, only_host: Option<&str>) -> Result<Value, String> {
    let recs = load(capture)?;
    if recs.is_empty() {
        return Err("la captura no tiene intercambios HTTP".into());
    }
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let mut recordings = Vec::new();
    let mut tools: BTreeMap<String, Value> = BTreeMap::new();
    let mut hosts: BTreeMap<String, u64> = BTreeMap::new();
    for r in &recs {
        let (h, p, q) = split(&r.url);
        *hosts.entry(h.clone()).or_default() += 1;
        if only_host.is_some_and(|o| o != h) {
            continue;
        }
        let ct = r.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-type")).map(|x| x.1.clone()).unwrap_or_default();
        recordings.push(json!({ "method": r.method, "path": p, "query": q, "status": r.status, "headers": r.headers, "body_b64": base64::engine::general_purpose::STANDARD.encode(&r.body) }));
        // herramientas: solo API (JSON) o peticiones con cuerpo
        let api = ct.contains("json") || !r.req_body.is_empty() || r.method != "GET";
        if !api {
            continue;
        }
        let t = templ(&p);
        let name = tool_name(&r.method, &t);
        let mut props = serde_json::Map::new();
        let mut required = Vec::new();
        if t.contains("{id}") {
            props.insert("id".into(), json!({ "type": "string", "description": "identificador en la ruta" }));
            required.push("id");
        }
        for k in q.split('&').filter_map(|kv| kv.split('=').next()).filter(|k| !k.is_empty()) {
            props.insert(k.to_string(), json!({ "type": "string", "in": "query" }));
        }
        if let Ok(Value::Object(o)) = serde_json::from_str::<Value>(&r.req_body) {
            for (k, v) in o {
                let ty = match v { Value::Number(_) => "number", Value::Bool(_) => "boolean", Value::Array(_) => "array", Value::Object(_) => "object", _ => "string" };
                props.insert(k, json!({ "type": ty, "in": "body" }));
            }
        }
        let e = tools.entry(name.clone()).or_insert_with(|| json!({ "name": name, "description": format!("{} {t} (grabado: HTTP {})", r.method, r.status), "method": r.method, "path": t, "inputSchema": { "type": "object", "properties": {}, "required": required } }));
        if let Some(p) = e["inputSchema"]["properties"].as_object_mut() {
            for (k, v) in props {
                p.entry(k).or_insert(v);
            }
        }
    }
    let tools: Vec<Value> = tools.into_values().collect();
    let w = |f: &str, c: &str| std::fs::write(out.join(f), c).map_err(|e| format!("{f}: {e}"));
    w("recordings.json", &serde_json::to_string(&recordings).unwrap_or_default())?;
    w("tools.json", &serde_json::to_string_pretty(&tools).unwrap_or_default())?;
    w("server.py", SERVER_PY)?;
    let env = json!({ "name": format!("reva-web-{}", capture.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()), "kind": "recorded_web_session", "base_url": "http://localhost:8080", "tools": "tools.json", "reset": "POST /__reva/reset", "observe": "GET /__reva/requests", "source": capture.to_string_lossy(), "recordings": recordings.len() });
    w("agent_env.json", &serde_json::to_string_pretty(&env).unwrap_or_default())?;
    w("Dockerfile", "FROM python:3.12-slim\nWORKDIR /env\nCOPY . .\nEXPOSE 8080\nCMD [\"python\", \"server.py\", \"8080\"]\n")?;
    w("docker-compose.yml", "services:\n  web-env:\n    build: .\n    ports:\n      - \"8080:8080\"\n")?;
    w("README.md", &format!("# Entorno web reproducible (Reva)\n\nGenerado desde `{}`: {} respuestas grabadas, {} herramientas.\n\n```\ndocker compose up --build      # o: python server.py 8080\n```\n\n- `tools.json`: cada endpoint como herramienta para un agente.\n- `POST /__reva/reset` reinicia el registro; `GET /__reva/requests` devuelve lo que hizo el agente (para evaluarlo).\n- Las respuestas se sirven tal cual se grabaron; revisa `recordings.json` y elimina datos personales antes de compartirlo.\n", capture.display(), recordings.len(), tools.len()))?;
    Ok(json!({ "output_dir": out.to_string_lossy(), "recordings": recordings.len(), "tools": tools.len(), "tool_names": tools.iter().filter_map(|t| t["name"].as_str()).collect::<Vec<_>>(), "hosts": hosts, "files": ["server.py", "recordings.json", "tools.json", "agent_env.json", "Dockerfile", "docker-compose.yml", "README.md"],
               "run": "docker compose up --build (o python server.py 8080)", "privacy": "las grabaciones pueden contener datos personales o tokens: revísalas antes de compartir" }))
}

/// Paquete Debian para cada biblioteca típica (DT_NEEDED → apt).
const LIBMAP: &[(&str, &str)] = &[
    ("libgtk-3.so", "libgtk-3-0"), ("libgdk-3.so", "libgtk-3-0"), ("libnss3.so", "libnss3"), ("libnssutil3.so", "libnss3"), ("libsmime3.so", "libnss3"), ("libnspr4.so", "libnspr4"),
    ("libasound.so", "libasound2"), ("libX11.so", "libx11-6"), ("libXext.so", "libxext6"), ("libXrandr.so", "libxrandr2"), ("libXcomposite.so", "libxcomposite1"), ("libXdamage.so", "libxdamage1"),
    ("libXfixes.so", "libxfixes3"), ("libXss.so", "libxss1"), ("libXtst.so", "libxtst6"), ("libxcb.so", "libxcb1"), ("libxkbcommon.so", "libxkbcommon0"), ("libgbm.so", "libgbm1"), ("libdrm.so", "libdrm2"),
    ("libatk-1.0.so", "libatk1.0-0"), ("libatk-bridge-2.0.so", "libatk-bridge2.0-0"), ("libatspi.so", "libatspi2.0-0"), ("libcups.so", "libcups2"), ("libdbus-1.so", "libdbus-1-3"), ("libexpat.so", "libexpat1"),
    ("libpango-1.0.so", "libpango-1.0-0"), ("libcairo.so", "libcairo2"), ("libglib-2.0.so", "libglib2.0-0"), ("libgio-2.0.so", "libglib2.0-0"), ("libgobject-2.0.so", "libglib2.0-0"),
    ("libGL.so", "libgl1"), ("libEGL.so", "libegl1"), ("libQt5Core.so", "libqt5core5a"), ("libQt5Widgets.so", "libqt5widgets5"), ("libQt5Gui.so", "libqt5gui5"), ("libQt6Core.so", "libqt6core6"),
    ("libSDL2-2.0.so", "libsdl2-2.0-0"), ("libpulse.so", "libpulse0"), ("libfuse.so", "libfuse2"), ("libssl.so.3", "libssl3"), ("libcrypto.so.3", "libssl3"), ("libsecret-1.so", "libsecret-1-0"),
    ("libnotify.so", "libnotify4"), ("libuuid.so", "libuuid1"), ("libfreetype.so", "libfreetype6"), ("libfontconfig.so", "libfontconfig1"), ("libpng16.so", "libpng16-16"), ("libjpeg.so", "libjpeg62-turbo"),
    ("libwebkit2gtk-4.1.so", "libwebkit2gtk-4.1-0"), ("libwebkit2gtk-4.0.so", "libwebkit2gtk-4.0-37"), ("libayatana-appindicator3.so", "libayatana-appindicator3-1"),
];

fn needed(b: &[u8]) -> (Vec<String>, Option<&'static str>) {
    match goblin::elf::Elf::parse(b) {
        Ok(e) => {
            let arch = match e.header.e_machine {
                goblin::elf::header::EM_X86_64 => Some("amd64"),
                goblin::elf::header::EM_AARCH64 => Some("arm64"),
                _ => None,
            };
            (e.libraries.iter().map(|s| s.to_string()).collect(), arch)
        }
        Err(_) => (vec![], None),
    }
}

/// Contenedor de escritorio (Xvfb + noVNC) para una app Linux.
pub fn desktop(app: &Path, out: &Path, arch: Option<&str>) -> Result<Value, String> {
    std::fs::create_dir_all(out.join("app")).map_err(|e| e.to_string())?;
    let name = app.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "app".into());
    let (kind, exe_rel, libs, detected_arch): (&str, String, Vec<String>, Option<&str>) = if app.is_dir() {
        // carpeta: ejecutable ELF principal (Electron: el que tiene resources/app.asar al lado)
        let mut best: Option<(String, Vec<String>, Option<&str>)> = None;
        let electron = app.join("resources").join("app.asar").is_file() || app.join("resources").join("app").is_dir();
        for e in std::fs::read_dir(app).map_err(|e| e.to_string())?.flatten() {
            let p = e.path();
            if !p.is_file() {
                continue;
            }
            let Ok(b) = std::fs::read(&p) else { continue };
            if !b.starts_with(b"\x7fELF") || goblin::elf::Elf::parse(&b).map(|x| x.header.e_type != goblin::elf::header::ET_EXEC && x.header.e_type != goblin::elf::header::ET_DYN || x.is_lib && x.interpreter.is_none()).unwrap_or(true) {
                continue;
            }
            let (l, a) = needed(&b);
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with("chrome") || n.contains("crashpad") || n.ends_with(".so") {
                continue;
            }
            if best.as_ref().is_none_or(|b| l.len() > b.1.len()) {
                best = Some((n, l, a));
            }
        }
        let (n, l, a) = best.ok_or("no se encontró un ejecutable ELF en la carpeta")?;
        copy_dir(app, &out.join("app"))?;
        (if electron { "electron" } else { "directory" }, n, l, a)
    } else {
        let b = std::fs::read(app).map_err(|e| e.to_string())?;
        std::fs::copy(app, out.join("app").join(&name)).map_err(|e| e.to_string())?;
        if name.ends_with(".deb") {
            ("deb", name.clone(), vec![], None)
        } else if name.to_lowercase().ends_with(".appimage") {
            let (l, a) = needed(&b);
            ("appimage", name.clone(), l, a)
        } else if b.starts_with(b"\x7fELF") {
            let (l, a) = needed(&b);
            ("elf", name.clone(), l, a)
        } else {
            return Err("formato no soportado: binario ELF, AppImage, .deb o carpeta con la app".into());
        }
    };
    let arch = arch.or(detected_arch).unwrap_or("amd64");
    let mut pkgs: Vec<&str> = LIBMAP.iter().filter(|(l, _)| libs.iter().any(|x| x.starts_with(l.trim_end_matches(".so")) && x.contains(".so"))).map(|x| x.1).collect();
    if kind == "electron" {
        pkgs.extend(["libnss3", "libatk-bridge2.0-0", "libgtk-3-0", "libgbm1", "libasound2", "libxss1", "libxtst6"]);
    }
    if kind == "appimage" {
        pkgs.push("libfuse2");
    }
    pkgs.sort_unstable();
    pkgs.dedup();
    let unknown: Vec<&String> = libs.iter().filter(|l| !LIBMAP.iter().any(|(m, _)| l.starts_with(m.trim_end_matches(".so"))) && !["libc.so", "libm.so", "libpthread", "libdl.so", "librt.so", "ld-linux", "libgcc_s", "libstdc++"].iter().any(|s| l.starts_with(s))).collect();
    let run = match kind {
        "deb" => "apt-get install -y /opt/app/*.deb >/dev/null 2>&1; APP=$(dpkg -c /opt/app/*.deb | awk '{print $6}' | grep -E '^\\./usr/bin/' | head -1 | sed 's#^\\.##'); \"$APP\"".to_string(),
        "appimage" => format!("chmod +x \"/opt/app/{exe_rel}\"; \"/opt/app/{exe_rel}\" --appimage-extract-and-run --no-sandbox"),
        "electron" => format!("\"/opt/app/{exe_rel}\" --no-sandbox"),
        _ => format!("chmod +x \"/opt/app/{exe_rel}\"; \"/opt/app/{exe_rel}\""),
    };
    let dockerfile = format!(
        "# Generado por Reva (environment-build): {name} ({kind}, linux/{arch})\nFROM --platform=linux/{arch} debian:bookworm-slim\nENV DEBIAN_FRONTEND=noninteractive DISPLAY=:99\nRUN apt-get update && apt-get install -y --no-install-recommends \\\n    xvfb x11vnc fluxbox novnc websockify ca-certificates fonts-dejavu-core {} \\\n    && rm -rf /var/lib/apt/lists/*\nCOPY app /opt/app\nCOPY entrypoint.sh /entrypoint.sh\nRUN chmod +x /entrypoint.sh\nEXPOSE 6080 5900\nENTRYPOINT [\"/entrypoint.sh\"]\n",
        pkgs.join(" ")
    );
    let entry = format!("#!/bin/sh\nXvfb :99 -screen 0 1280x800x24 -nolisten tcp &\nsleep 1\nfluxbox >/dev/null 2>&1 &\n( {run} ) > /tmp/app.log 2>&1 &\nx11vnc -display :99 -forever -shared -nopw -rfbport 5900 -quiet &\nexec websockify --web /usr/share/novnc 6080 localhost:5900\n");
    let w = |f: &str, c: &str| std::fs::write(out.join(f), c).map_err(|e| format!("{f}: {e}"));
    w("Dockerfile", &dockerfile)?;
    w("entrypoint.sh", &entry)?;
    w("docker-compose.yml", &format!("services:\n  desktop-env:\n    build: .\n    platform: linux/{arch}\n    ports:\n      - \"6080:6080\"\n    shm_size: \"1gb\"\n"))?;
    w("agent_env.json", &serde_json::to_string_pretty(&json!({ "name": format!("reva-desktop-{}", name.to_lowercase()), "kind": "linux_desktop_app", "arch": arch, "app_kind": kind, "vnc_web": "http://localhost:6080/vnc.html", "vnc": "localhost:5900", "app_log": "/tmp/app.log" })).unwrap_or_default())?;
    w("README.md", &format!("# Entorno de escritorio (Reva)\n\nApp: `{name}` ({kind}), linux/{arch}.\n\n```\ndocker compose up --build\n# o para otra arquitectura:\ndocker buildx build --platform linux/{} -t reva-desktop .\n```\n\nAbre http://localhost:6080/vnc.html para ver el escritorio. El agente puede controlar la app por VNC (5900) o con herramientas de computer use.\n\nDependencias deducidas de DT_NEEDED: {}.{}\n", if arch == "amd64" { "arm64" } else { "amd64" }, if pkgs.is_empty() { "ninguna".to_string() } else { pkgs.join(", ") }, if unknown.is_empty() { String::new() } else { format!("\nBibliotecas sin paquete conocido (añádelas a mano): {}.", unknown.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")) }))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(out.join("entrypoint.sh"), std::fs::Permissions::from_mode(0o755));
    }
    Ok(json!({ "output_dir": out.to_string_lossy(), "app": name, "app_kind": kind, "executable": exe_rel, "arch": arch, "apt_packages": pkgs, "unmapped_libraries": unknown, "needed": libs,
               "files": ["Dockerfile", "entrypoint.sh", "docker-compose.yml", "agent_env.json", "README.md", "app/"], "run": "docker compose up --build → http://localhost:6080/vnc.html" }))
}

fn copy_dir(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    for e in std::fs::read_dir(src).map_err(|e| e.to_string())?.flatten() {
        let p = e.path();
        let t = dst.join(e.file_name());
        if p.is_dir() {
            copy_dir(&p, &t)?;
        } else {
            std::fs::copy(&p, &t).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// ¿Hay Docker para construir? (no construye nada).
pub fn docker_status() -> Value {
    let found = std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(if cfg!(windows) { "docker.exe" } else { "docker" })).find(|x| x.is_file()));
    json!({ "docker": found.map(|p| p.to_string_lossy().into_owned()) })
}
