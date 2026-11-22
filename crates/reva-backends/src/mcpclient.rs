//! Cliente MCP (Streamable HTTP, con respuestas JSON o SSE) para usar otros
//! servidores MCP como proveedores: el puente MCP de IDA, JEB, Ghidra MCP u
//! otros. Se configuran con REVA_IDA_MCP_URL, REVA_JEB_MCP_URL y
//! REVA_MCP_BRIDGES="nombre=url,nombre2=url2".

use serde_json::{json, Value};
use std::time::Duration;

pub struct Client {
    url: String,
    session: Option<String>,
    token: Option<String>,
    next: u64,
    agent: ureq::Agent,
    pub server_info: Value,
}

fn parse_body(content_type: &str, body: &str) -> Result<Value, String> {
    if content_type.contains("text/event-stream") {
        // última línea `data:` con JSON-RPC
        let mut last = None;
        let mut cur = String::new();
        for l in body.lines() {
            if let Some(d) = l.strip_prefix("data:") {
                cur.push_str(d.trim_start());
            } else if l.trim().is_empty() && !cur.is_empty() {
                if let Ok(v) = serde_json::from_str::<Value>(&cur) {
                    if v.get("id").is_some() {
                        last = Some(v);
                    }
                }
                cur.clear();
            }
        }
        if !cur.is_empty() {
            if let Ok(v) = serde_json::from_str::<Value>(&cur) {
                last = Some(v);
            }
        }
        last.ok_or_else(|| "respuesta SSE sin mensaje JSON-RPC".to_string())
    } else {
        serde_json::from_str(body).map_err(|e| format!("respuesta MCP inválida: {e}"))
    }
}

impl Client {
    pub fn connect(url: &str, token: Option<&str>) -> Result<Client, String> {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(10))
            .timeout_read(Duration::from_secs(600))
            .build();
        let mut c = Client {
            url: url.to_string(),
            session: None,
            token: token.map(str::to_string),
            next: 0,
            agent,
            server_info: Value::Null,
        };
        let init = c.request(
            "initialize",
            json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "reva", "version": env!("CARGO_PKG_VERSION") } }),
        )?;
        c.server_info = init.get("serverInfo").cloned().unwrap_or(Value::Null);
        let _ = c.notify("notifications/initialized");
        Ok(c)
    }

    fn post(&mut self, body: &Value) -> Result<Option<Value>, String> {
        let mut req = self
            .agent
            .post(&self.url)
            .set("Content-Type", "application/json")
            .set("Accept", "application/json, text/event-stream")
            .set("MCP-Protocol-Version", "2025-06-18");
        if let Some(s) = &self.session {
            req = req.set("Mcp-Session-Id", s);
        }
        if let Some(t) = &self.token {
            req = req.set("Authorization", &format!("Bearer {t}"));
        }
        let resp = match req.send_string(&body.to_string()) {
            Ok(r) => r,
            Err(ureq::Error::Status(code, r)) => {
                return Err(format!("MCP {}: HTTP {code} {}", self.url, r.into_string().unwrap_or_default().chars().take(300).collect::<String>()))
            }
            Err(e) => return Err(format!("provider_missing: no se pudo conectar con {}: {e}", self.url)),
        };
        if let Some(s) = resp.header("Mcp-Session-Id") {
            self.session = Some(s.to_string());
        }
        if resp.status() == 202 {
            return Ok(None);
        }
        let ct = resp.content_type().to_string();
        let text = resp.into_string().map_err(|e| e.to_string())?;
        if text.trim().is_empty() {
            return Ok(None);
        }
        parse_body(&ct, &text).map(Some)
    }

    pub fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next += 1;
        let body = json!({ "jsonrpc": "2.0", "id": self.next, "method": method, "params": params });
        let v = self.post(&body)?.ok_or("respuesta MCP vacía")?;
        if let Some(e) = v.get("error") {
            return Err(format!("MCP {method}: {}", e["message"].as_str().unwrap_or("error")));
        }
        Ok(v["result"].clone())
    }

    fn notify(&mut self, method: &str) -> Result<(), String> {
        self.post(&json!({ "jsonrpc": "2.0", "method": method })).map(|_| ())
    }

    pub fn tools(&mut self) -> Result<Value, String> {
        let r = self.request("tools/list", json!({}))?;
        Ok(r["tools"].clone())
    }

    pub fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        self.request("tools/call", json!({ "name": tool, "arguments": args }))
    }

    pub fn close(self) {
        if let Some(s) = &self.session {
            let _ = self.agent.delete(&self.url).set("Mcp-Session-Id", s).call();
        }
    }
}

/// Puentes configurados: (nombre, url).
pub fn bridges() -> Vec<(String, String)> {
    let mut v = Vec::new();
    for (n, k, d) in [
        ("ida", "REVA_IDA_MCP_URL", None::<&str>),
        ("jeb", "REVA_JEB_MCP_URL", None),
        ("ghidra", "REVA_GHIDRA_MCP_URL", None),
    ] {
        if let Some(u) = std::env::var(k).ok().filter(|s| !s.is_empty()).or(d.map(str::to_string)) {
            v.push((n.to_string(), u));
        }
    }
    if let Ok(list) = std::env::var("REVA_MCP_BRIDGES") {
        for item in list.split(',') {
            if let Some((n, u)) = item.split_once('=') {
                v.push((n.trim().to_string(), u.trim().to_string()));
            }
        }
    }
    v
}

pub fn bridge_url(name: &str) -> Option<String> {
    bridges().into_iter().find(|(n, _)| n == name).map(|x| x.1)
}

/// Llama a una herramienta de un puente (o lista sus herramientas si `tool` es None).
pub fn bridge_call(bridge: &str, tool: Option<&str>, args: Value) -> Result<Value, String> {
    let url = if bridge.starts_with("http://") || bridge.starts_with("https://") {
        bridge.to_string()
    } else {
        bridge_url(bridge).ok_or_else(|| {
            format!("provider_missing: puente MCP '{bridge}' no configurado — define REVA_{}_MCP_URL o REVA_MCP_BRIDGES={bridge}=http://127.0.0.1:PUERTO/mcp", bridge.to_uppercase())
        })?
    };
    let token = std::env::var(format!("REVA_{}_MCP_TOKEN", bridge.to_uppercase())).ok();
    let mut c = Client::connect(&url, token.as_deref())?;
    let info = c.server_info.clone();
    let r = match tool {
        None => json!({ "bridge": bridge, "url": url, "server": info, "tools": c.tools()? }),
        Some(t) => {
            let res = c.call(t, args)?;
            json!({ "bridge": bridge, "url": url, "server": info, "tool": t, "result": res })
        }
    };
    c.close();
    Ok(r)
}
