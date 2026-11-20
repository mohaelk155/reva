//! Capturas HTTP: HAR (JSON) y SAZ (Fiddler).

use reva_artifacts::util::{is_zip, read_zip};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const SENSITIVE_HEADERS: &[&str] = &[
    "authorization",
    "cookie",
    "set-cookie",
    "x-api-key",
    "x-auth-token",
    "proxy-authorization",
];

fn redact(name: &str, value: &str) -> String {
    if SENSITIVE_HEADERS.contains(&name.to_ascii_lowercase().as_str()) {
        let keep: String = value.chars().take(12).collect();
        format!("{keep}… [{} chars]", value.chars().count())
    } else {
        value.to_string()
    }
}

/// Normaliza una URL a (host, ruta sin query, query keys).
fn split_url(u: &str) -> (String, String, Vec<String>) {
    let rest = u.split_once("://").map_or(u, |(_, r)| r);
    let (hostpath, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (host, path) = hostpath
        .split_once('/')
        .map_or((hostpath, "/".to_string()), |(h, p)| (h, format!("/{p}")));
    let keys = query
        .split('&')
        .filter_map(|kv| kv.split('=').next())
        .filter(|k| !k.is_empty())
        .map(str::to_string)
        .collect();
    (host.to_string(), path, keys)
}

/// Agrupa por (método, host, plantilla de ruta) con ids numéricos/uuid como {id}.
fn template(path: &str) -> String {
    path.split('/')
        .map(|seg| {
            let is_id = !seg.is_empty()
                && (seg.chars().all(|c| c.is_ascii_digit())
                    || (seg.len() >= 16 && seg.chars().all(|c| c.is_ascii_hexdigit() || c == '-')));
            if is_id {
                "{id}"
            } else {
                seg
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

pub struct Exchange {
    pub method: String,
    pub url: String,
    pub status: i64,
    pub mime: String,
    pub req_headers: Vec<(String, String)>,
    pub resp_size: i64,
    pub time_ms: f64,
    pub started: String,
}

pub fn parse_har(b: &[u8]) -> Result<(Vec<Exchange>, Value), String> {
    let v: Value = serde_json::from_slice(b).map_err(|e| format!("HAR no es JSON válido: {e}"))?;
    let log = v.get("log").ok_or("HAR sin objeto log")?;
    let entries = log
        .get("entries")
        .and_then(Value::as_array)
        .ok_or("HAR sin entries")?;
    let ex = entries
        .iter()
        .map(|e| Exchange {
            method: e["request"]["method"].as_str().unwrap_or("?").to_string(),
            url: e["request"]["url"].as_str().unwrap_or("").to_string(),
            status: e["response"]["status"].as_i64().unwrap_or(0),
            mime: e["response"]["content"]["mimeType"]
                .as_str()
                .unwrap_or("")
                .to_string(),
            req_headers: e["request"]["headers"]
                .as_array()
                .map(|h| {
                    h.iter()
                        .map(|x| {
                            (
                                x["name"].as_str().unwrap_or("").to_string(),
                                x["value"].as_str().unwrap_or("").to_string(),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default(),
            resp_size: e["response"]["content"]["size"].as_i64().unwrap_or(-1),
            time_ms: e["time"].as_f64().unwrap_or(0.0),
            started: e["startedDateTime"].as_str().unwrap_or("").to_string(),
        })
        .collect();
    Ok((
        ex,
        json!({ "creator": log["creator"], "browser": log["browser"], "pages": log["pages"].as_array().map_or(0, Vec::len) }),
    ))
}

pub fn parse_saz(b: &[u8]) -> Result<(Vec<Exchange>, Value), String> {
    if !is_zip(b) {
        return Err("SAZ no es un ZIP".into());
    }
    let files = read_zip(
        b,
        &|n| {
            n.starts_with("raw/")
                && (n.ends_with("_c.txt") || n.ends_with("_s.txt") || n.ends_with("_m.xml"))
        },
        32 << 20,
    )?;
    let mut by_id: BTreeMap<String, (Option<Vec<u8>>, Option<Vec<u8>>)> = BTreeMap::new();
    for f in files {
        let Some(name) = f.name.strip_prefix("raw/") else {
            continue;
        };
        let (id, kind) = name.split_once('_').unwrap_or((name, ""));
        let e = by_id.entry(id.to_string()).or_default();
        match kind {
            "c.txt" => e.0 = f.data,
            "s.txt" => e.1 = f.data,
            _ => {}
        }
    }
    let mut ex = Vec::new();
    for (_, (c, s)) in by_id {
        let Some(c) = c else { continue };
        let head = String::from_utf8_lossy(&c[..c.len().min(64 << 10)]).into_owned();
        let mut lines = head.split("\r\n");
        let first = lines.next().unwrap_or("");
        let mut it = first.split(' ');
        let method = it.next().unwrap_or("?").to_string();
        let target = it.next().unwrap_or("").to_string();
        let headers: Vec<(String, String)> = lines
            .take_while(|l| !l.is_empty())
            .filter_map(|l| l.split_once(':'))
            .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
            .collect();
        let host = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("host"))
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        let url = if target.starts_with("http") {
            target
        } else if method == "CONNECT" {
            format!("https://{target}")
        } else {
            format!("http://{host}{target}")
        };
        let (status, mime, size) = s.as_ref().map_or((0, String::new(), -1), |s| {
            let t = String::from_utf8_lossy(&s[..s.len().min(64 << 10)]).into_owned();
            let st = t
                .split(' ')
                .nth(1)
                .and_then(|x| x.parse().ok())
                .unwrap_or(0);
            let mime = t
                .split("\r\n")
                .find_map(|l| {
                    l.split_once(':')
                        .filter(|(k, _)| k.eq_ignore_ascii_case("content-type"))
                        .map(|(_, v)| v.trim().to_string())
                })
                .unwrap_or_default();
            let body = reva_artifacts::util::find(s, b"\r\n\r\n").map_or(0, |p| s.len() - p - 4);
            (st, mime, body as i64)
        });
        ex.push(Exchange {
            method,
            url,
            status,
            mime,
            req_headers: headers,
            resp_size: size,
            time_ms: 0.0,
            started: String::new(),
        });
    }
    Ok((ex, json!({ "tool": "Fiddler" })))
}

pub fn summarize(ex: &[Exchange], meta: Value) -> Value {
    let mut hosts: BTreeMap<String, u64> = BTreeMap::new();
    let mut endpoints: BTreeMap<(String, String, String), (u64, Vec<i64>, Vec<String>)> =
        BTreeMap::new();
    let mut auth = Vec::new();
    let mut insecure = Vec::new();
    for e in ex {
        let (host, path, keys) = split_url(&e.url);
        *hosts.entry(host.clone()).or_default() += 1;
        let k = (e.method.clone(), host.clone(), template(&path));
        let en = endpoints.entry(k).or_insert((0, vec![], vec![]));
        en.0 += 1;
        if !en.1.contains(&e.status) {
            en.1.push(e.status);
        }
        for q in keys {
            if !en.2.contains(&q) {
                en.2.push(q);
            }
        }
        for (n, v) in &e.req_headers {
            if SENSITIVE_HEADERS.contains(&n.to_ascii_lowercase().as_str()) && auth.len() < 200 {
                auth.push(json!({ "url": e.url, "header": n, "value": redact(n, v) }));
            }
        }
        if e.url.starts_with("http://")
            && !host.starts_with("localhost")
            && !host.starts_with("127.")
        {
            insecure.push(e.url.clone());
        }
    }
    json!({
        "meta": meta, "requests": ex.len(), "hosts": hosts,
        "endpoints": endpoints.into_iter().map(|((m, h, p), (n, st, q))| json!({ "method": m, "host": h, "path_template": p, "count": n, "statuses": st, "query_keys": q })).collect::<Vec<_>>(),
        "credentials_seen": auth, "cleartext_http": insecure,
        "exchanges": ex.iter().take(2000).map(|e| json!({ "method": e.method, "url": e.url, "status": e.status, "mime": e.mime, "response_size": e.resp_size, "time_ms": e.time_ms, "started": e.started })).collect::<Vec<_>>(),
    })
}
