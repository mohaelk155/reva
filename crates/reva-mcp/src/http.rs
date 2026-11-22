//! Transporte HTTP (MCP streamable HTTP, respuestas JSON): `POST /mcp`,
//! `DELETE /mcp` cierra la sesión. Una sesión MCP por cliente
//! (`Mcp-Session-Id`). Por defecto solo loopback; para escuchar en otra
//! interfaz hay que dar `--allowed-hosts`. Se valida `Host` y `Origin`
//! (protección contra DNS rebinding).

use crate::server::Server;
use reva_core::i18n::Lang;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub struct Config {
    pub host: String,
    pub port: u16,
    pub allowed_hosts: Vec<String>,
    pub lang: Lang,
    pub file: Option<std::path::PathBuf>,
    pub arch: Option<String>,
    /// Token obligatorio (`Authorization: Bearer …`); también REVA_MCP_TOKEN.
    pub token: Option<String>,
    /// Permite herramientas que ejecutan programas o instalan software.
    pub allow_exec: bool,
}

impl Config {
    pub fn new(host: &str, port: u16, lang: Lang) -> Self {
        Config {
            host: host.to_string(),
            port,
            allowed_hosts: vec![],
            lang,
            file: None,
            arch: None,
            token: None,
            allow_exec: false,
        }
    }
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

type Sessions = Arc<Mutex<HashMap<String, Arc<Mutex<Server>>>>>;

fn is_loopback(h: &str) -> bool {
    h == "localhost" || h.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// Hosts aceptados en la cabecera `Host` (sin puerto).
fn allowed(cfg: &Config) -> Vec<String> {
    let mut v = vec![
        "localhost".to_string(),
        "127.0.0.1".into(),
        "[::1]".into(),
        "::1".into(),
    ];
    v.extend(cfg.allowed_hosts.iter().map(|h| h.to_ascii_lowercase()));
    if !is_loopback(&cfg.host) && cfg.host != "0.0.0.0" && cfg.host != "::" {
        v.push(cfg.host.to_ascii_lowercase());
    }
    v
}

fn host_only(h: &str) -> String {
    let h = h.trim().to_ascii_lowercase();
    if let Some(r) = h.strip_prefix('[') {
        return format!("[{}]", r.split(']').next().unwrap_or(""));
    }
    h.rsplit_once(':')
        .filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit()))
        .map_or(h.clone(), |(a, _)| a.to_string())
}

pub fn validate_config(cfg: &Config) -> Result<(), String> {
    if !is_loopback(&cfg.host) && cfg.allowed_hosts.is_empty() {
        return Err(format!("escuchar en {} expone el servidor fuera de este equipo: indica los hosts permitidos con --allowed-hosts", cfg.host));
    }
    if !is_loopback(&cfg.host) && cfg.token.is_none() {
        return Err(format!("escuchar en {} sin token dejaría el servidor abierto: usa --token (o REVA_MCP_TOKEN)", cfg.host));
    }
    if cfg.allow_exec && !is_loopback(&cfg.host) {
        return Err("--allow-exec solo se permite escuchando en loopback".into());
    }
    Ok(())
}

fn new_id() -> String {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let d = reva_core::evidence::sha256_hex(format!("{t}-{n}-{}", std::process::id()).as_bytes());
    format!("mcp-{}", d.get(..32).unwrap_or(&d))
}

struct Req {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn read_req(s: &mut TcpStream) -> Result<Req, String> {
    let mut r = BufReader::new(s.try_clone().map_err(|e| e.to_string())?);
    let mut line = String::new();
    r.read_line(&mut line).map_err(|e| e.to_string())?;
    let mut it = line.split_whitespace();
    let method = it.next().unwrap_or("").to_string();
    let path = it.next().unwrap_or("").to_string();
    let mut headers = HashMap::new();
    loop {
        let mut h = String::new();
        if r.read_line(&mut h).map_err(|e| e.to_string())? == 0 {
            break;
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
        if headers.len() > 100 {
            return Err("demasiadas cabeceras".into());
        }
    }
    let len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if len > 64 << 20 {
        return Err("cuerpo demasiado grande".into());
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body).map_err(|e| e.to_string())?;
    Ok(Req {
        method,
        path,
        headers,
        body,
    })
}

fn respond(s: &mut TcpStream, code: u16, reason: &str, extra: &[(&str, String)], body: &str) {
    let mut h = format!("HTTP/1.1 {code} {reason}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n", body.len());
    if !body.is_empty() {
        h.push_str("Content-Type: application/json\r\n");
    }
    for (k, v) in extra {
        h.push_str(&format!("{k}: {v}\r\n"));
    }
    h.push_str("\r\n");
    let _ = s.write_all(h.as_bytes());
    let _ = s.write_all(body.as_bytes());
    let _ = s.flush();
}

fn err_body(msg: &str) -> String {
    json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32600, "message": msg } }).to_string()
}

fn handle_conn(mut s: TcpStream, cfg: &Config, sessions: &Sessions) {
    let _ = s.set_read_timeout(Some(Duration::from_secs(60)));
    let req = match read_req(&mut s) {
        Ok(r) => r,
        Err(e) => return respond(&mut s, 400, "Bad Request", &[], &err_body(&e)),
    };
    let ok_hosts = allowed(cfg);
    let host = req
        .headers
        .get("host")
        .map(|h| host_only(h))
        .unwrap_or_default();
    if !ok_hosts.contains(&host) {
        return respond(
            &mut s,
            403,
            "Forbidden",
            &[],
            &err_body(&format!("Host no permitido: {host}")),
        );
    }
    if let Some(o) = req.headers.get("origin") {
        let oh = host_only(
            o.split("://")
                .nth(1)
                .unwrap_or(o)
                .split('/')
                .next()
                .unwrap_or(""),
        );
        if !ok_hosts.contains(&oh) {
            return respond(
                &mut s,
                403,
                "Forbidden",
                &[],
                &err_body(&format!("Origin no permitido: {o}")),
            );
        }
    }
    if let Some(t) = &cfg.token {
        let got = req.headers.get("authorization").and_then(|h| h.strip_prefix("Bearer ").or_else(|| h.strip_prefix("bearer "))).unwrap_or("");
        if !ct_eq(got.as_bytes(), t.as_bytes()) {
            return respond(&mut s, 401, "Unauthorized", &[("WWW-Authenticate", "Bearer".into())], &err_body("token ausente o incorrecto"));
        }
    }
    if req.path.split('?').next() != Some("/mcp") {
        return respond(
            &mut s,
            404,
            "Not Found",
            &[],
            &err_body("ruta desconocida: usa /mcp"),
        );
    }
    let sid = req.headers.get("mcp-session-id").cloned();
    match req.method.as_str() {
        "DELETE" => {
            let removed = sid
                .as_ref()
                .and_then(|id| sessions.lock().ok().and_then(|mut m| m.remove(id)));
            if removed.is_some() {
                respond(&mut s, 204, "No Content", &[], "");
            } else {
                respond(
                    &mut s,
                    404,
                    "Not Found",
                    &[],
                    &err_body("sesión desconocida"),
                );
            }
        }
        "GET" => respond(
            &mut s,
            405,
            "Method Not Allowed",
            &[("Allow", "POST, DELETE".into())],
            &err_body("este servidor no ofrece stream SSE: usa POST"),
        ),
        "POST" => {
            let msg: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return respond(&mut s, 400, "Bad Request", &[], &json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "JSON inválido" } }).to_string()),
            };
            let is_init = msg["method"] == "initialize"
                || msg
                    .as_array()
                    .is_some_and(|a| a.iter().any(|m| m["method"] == "initialize"));
            let (id, srv) = if is_init {
                let id = new_id();
                let mut srv = Server::new(cfg.lang);
                srv.allow_exec = cfg.allow_exec;
                if let Some(f) = &cfg.file {
                    if let Err(e) = srv.open(f, cfg.arch.as_deref(), None) {
                        return respond(&mut s, 500, "Internal Server Error", &[], &err_body(&e));
                    }
                }
                let srv = Arc::new(Mutex::new(srv));
                if let Ok(mut m) = sessions.lock() {
                    m.insert(id.clone(), srv.clone());
                }
                (id, srv)
            } else {
                let Some(id) = sid else {
                    return respond(
                        &mut s,
                        400,
                        "Bad Request",
                        &[],
                        &err_body("falta la cabecera Mcp-Session-Id (inicia con initialize)"),
                    );
                };
                let found = sessions.lock().ok().and_then(|m| m.get(&id).cloned());
                match found {
                    Some(srv) => (id, srv),
                    None => {
                        return respond(
                            &mut s,
                            404,
                            "Not Found",
                            &[],
                            &err_body("sesión desconocida o cerrada"),
                        )
                    }
                }
            };
            let replies: Vec<Value> = {
                let Ok(mut g) = srv.lock() else {
                    return respond(
                        &mut s,
                        500,
                        "Internal Server Error",
                        &[],
                        &err_body("estado bloqueado"),
                    );
                };
                match &msg {
                    Value::Array(b) => b.iter().filter_map(|m| crate::handle(&mut g, m)).collect(),
                    m => crate::handle(&mut g, m).into_iter().collect(),
                }
            };
            let hdr = [("Mcp-Session-Id", id)];
            if replies.is_empty() {
                respond(&mut s, 202, "Accepted", &hdr, "");
            } else if msg.is_array() {
                respond(&mut s, 200, "OK", &hdr, &Value::Array(replies).to_string());
            } else {
                respond(&mut s, 200, "OK", &hdr, &replies[0].to_string());
            }
        }
        _ => respond(
            &mut s,
            405,
            "Method Not Allowed",
            &[("Allow", "POST, DELETE".into())],
            &err_body("método no permitido"),
        ),
    }
}

/// Arranca el servidor HTTP (bloquea).
pub fn serve(mut cfg: Config) -> Result<(), String> {
    if cfg.token.is_none() {
        cfg.token = std::env::var("REVA_MCP_TOKEN").ok().filter(|t| !t.is_empty());
    }
    validate_config(&cfg)?;
    let addr = if cfg.host.contains(':') && !cfg.host.starts_with('[') {
        format!("[{}]:{}", cfg.host, cfg.port)
    } else {
        format!("{}:{}", cfg.host, cfg.port)
    };
    let l = TcpListener::bind(&addr).map_err(|e| format!("no se pudo escuchar en {addr}: {e}"))?;
    let port = l.local_addr().map(|a| a.port()).unwrap_or(cfg.port);
    let shown = if cfg.host == "0.0.0.0" || cfg.host == "::" {
        "127.0.0.1".to_string()
    } else {
        cfg.host.clone()
    };
    eprintln!("Reva MCP (HTTP) en http://{shown}:{port}/mcp");
    let sessions: Sessions = Arc::new(Mutex::new(HashMap::new()));
    let cfg = Arc::new(cfg);
    for c in l.incoming() {
        let Ok(c) = c else { continue };
        let (cfg, sessions) = (cfg.clone(), sessions.clone());
        std::thread::spawn(move || handle_conn(c, &cfg, &sessions));
    }
    Ok(())
}
