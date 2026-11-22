//! Análisis de webs en vivo con un navegador de la familia Chrome (Chrome,
//! Chromium, Edge, Brave) por el Chrome DevTools Protocol: estructura de la
//! página, scripts, peticiones de red, cookies, consola, cabeceras de
//! seguridad, interacciones y captura de pantalla.

use base64::Engine;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket};

/// Paso de interacción con la página.
#[derive(Debug, Clone, Deserialize, Default)]
pub struct BrowserStep {
    pub click: Option<String>,
    /// Selector del campo a rellenar (con `text`).
    pub fill: Option<String>,
    pub text: Option<String>,
    /// Pulsa Enter en el campo de `fill` tras escribir.
    #[serde(default)]
    pub submit: bool,
    pub navigate: Option<String>,
    /// Espera a que exista el selector.
    pub wait_for: Option<String>,
    pub wait_ms: Option<u64>,
    /// Evalúa JavaScript y guarda el resultado.
    pub eval: Option<String>,
    pub screenshot: Option<String>,
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct BrowseSpec {
    pub url: String,
    pub steps: Vec<BrowserStep>,
    pub timeout: Duration,
    pub idle_ms: u64,
    pub screenshot: Option<PathBuf>,
    pub width: u32,
    pub height: u32,
    pub user_agent: Option<String>,
    pub proxy: Option<String>,
    /// Guarda el cuerpo de los scripts en esta carpeta.
    pub save_scripts: Option<PathBuf>,
    pub max_requests: usize,
}

impl BrowseSpec {
    pub fn new(url: &str) -> Self {
        BrowseSpec {
            url: url.to_string(),
            steps: vec![],
            timeout: Duration::from_secs(45),
            idle_ms: 800,
            screenshot: None,
            width: 1366,
            height: 900,
            user_agent: None,
            proxy: None,
            save_scripts: None,
            max_requests: 2000,
        }
    }
}

/// Ejecutables candidatos (REVA_CHROME primero).
pub fn find_chrome() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("REVA_CHROME") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    let names: &[&str] = if cfg!(windows) {
        &["chrome.exe", "msedge.exe", "brave.exe", "chromium.exe"]
    } else {
        &[
            "google-chrome",
            "google-chrome-stable",
            "chromium",
            "chromium-browser",
            "microsoft-edge",
            "brave-browser",
        ]
    };
    if let Some(path) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&path) {
            for n in names {
                let p = d.join(n);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    let fixed: Vec<PathBuf> = if cfg!(windows) {
        let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
        let pf86 = std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".into());
        let la = std::env::var("LOCALAPPDATA").unwrap_or_default();
        vec![
            PathBuf::from(&pf).join(r"Google\Chrome\Application\chrome.exe"),
            PathBuf::from(&pf86).join(r"Google\Chrome\Application\chrome.exe"),
            PathBuf::from(&la).join(r"Google\Chrome\Application\chrome.exe"),
            PathBuf::from(&pf86).join(r"Microsoft\Edge\Application\msedge.exe"),
            PathBuf::from(&pf).join(r"Microsoft\Edge\Application\msedge.exe"),
            PathBuf::from(&pf).join(r"BraveSoftware\Brave-Browser\Application\brave.exe"),
        ]
    } else if cfg!(target_os = "macos") {
        vec![
            PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"),
            PathBuf::from("/Applications/Chromium.app/Contents/MacOS/Chromium"),
            PathBuf::from("/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge"),
            PathBuf::from("/Applications/Brave Browser.app/Contents/MacOS/Brave Browser"),
        ]
    } else {
        vec![]
    };
    fixed.into_iter().find(|p| p.is_file())
}

struct Cdp {
    ws: WebSocket<TcpStream>,
    next: u64,
    events: Vec<Value>,
}

impl Cdp {
    fn send(&mut self, method: &str, params: Value) -> Result<u64, String> {
        self.next += 1;
        let id = self.next;
        let m = json!({ "id": id, "method": method, "params": params });
        self.ws
            .send(Message::text(m.to_string()))
            .map_err(|e| format!("CDP: {e}"))?;
        Ok(id)
    }
    fn read_one(&mut self) -> Result<Option<Value>, String> {
        match self.ws.read() {
            Ok(Message::Text(t)) => Ok(serde_json::from_str(t.as_str()).ok()),
            Ok(_) => Ok(None),
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                Ok(None)
            }
            Err(e) => Err(format!("CDP: {e}")),
        }
    }
    fn call(&mut self, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
        let id = self.send(method, params)?;
        let t0 = Instant::now();
        while t0.elapsed() < timeout {
            if let Some(v) = self.read_one()? {
                if v["id"].as_u64() == Some(id) {
                    if let Some(e) = v.get("error") {
                        return Err(format!("CDP {method}: {}", e["message"].as_str().unwrap_or("error")));
                    }
                    return Ok(v["result"].clone());
                }
                if v.get("method").is_some() {
                    self.events.push(v);
                }
            }
        }
        Err(format!("resource_constraint: CDP {method} sin respuesta"))
    }
    fn pump(&mut self, d: Duration) -> Result<(), String> {
        let t0 = Instant::now();
        while t0.elapsed() < d {
            if let Some(v) = self.read_one()? {
                if v.get("method").is_some() {
                    self.events.push(v);
                }
            }
        }
        Ok(())
    }
}

fn http_get(port: u16, path: &str) -> Result<Value, String> {
    let mut s = TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(Duration::from_secs(5))).map_err(|e| e.to_string())?;
    write!(s, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").map_err(|e| e.to_string())?;
    let mut b = Vec::new();
    let _ = s.read_to_end(&mut b);
    let t = String::from_utf8_lossy(&b);
    let body = t.split_once("\r\n\r\n").map_or("", |x| x.1);
    serde_json::from_str(body).map_err(|e| format!("respuesta de DevTools inválida: {e}"))
}

struct Browser {
    child: Child,
    dir: PathBuf,
}
impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn launch(exe: &Path, spec: &BrowseSpec) -> Result<(Browser, u16), String> {
    let dir = std::env::temp_dir().join(format!(
        "reva-chrome-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut args = vec![
        "--headless=new".to_string(),
        "--remote-debugging-port=0".into(),
        format!("--user-data-dir={}", dir.to_string_lossy()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-gpu".into(),
        "--disable-extensions".into(),
        "--disable-background-networking".into(),
        "--disable-sync".into(),
        "--mute-audio".into(),
        "--hide-scrollbars".into(),
        format!("--window-size={},{}", spec.width, spec.height),
    ];
    let root = cfg!(unix) && std::env::var("USER").map(|u| u == "root").unwrap_or(false);
    if root || std::env::var("REVA_CHROME_NO_SANDBOX").is_ok() {
        args.push("--no-sandbox".into());
    }
    if let Some(p) = &spec.proxy {
        args.push(format!("--proxy-server={p}"));
    }
    if let Some(ua) = &spec.user_agent {
        args.push(format!("--user-agent={ua}"));
    }
    args.push("about:blank".into());
    let child = Command::new(exe)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("no se pudo lanzar {}: {e}", exe.display()))?;
    let b = Browser { child, dir };
    let f = b.dir.join("DevToolsActivePort");
    let t0 = Instant::now();
    loop {
        if let Ok(t) = std::fs::read_to_string(&f) {
            if let Some(port) = t.lines().next().and_then(|l| l.trim().parse::<u16>().ok()) {
                return Ok((b, port));
            }
        }
        if t0.elapsed() > Duration::from_secs(20) {
            return Err("resource_constraint: el navegador no abrió el puerto de DevTools en 20s".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn host_of(u: &str) -> String {
    let rest = u.split_once("://").map_or(u, |x| x.1);
    rest.split(['/', '?', '#']).next().unwrap_or("").rsplit('@').next().unwrap_or("").to_string()
}

fn site_of(h: &str) -> String {
    let h = h.split(':').next().unwrap_or(h);
    let parts: Vec<&str> = h.split('.').collect();
    if parts.len() >= 2 && h.parse::<std::net::IpAddr>().is_err() {
        parts[parts.len().saturating_sub(2)..].join(".")
    } else {
        h.to_string()
    }
}

const STRUCTURE_JS: &str = r#"(() => { const q=(s)=>Array.from(document.querySelectorAll(s));
const abs=(u)=>{try{return new URL(u,location.href).href}catch(e){return u}};
const fw=[]; try{ if(window.React||document.querySelector('[data-reactroot],#root[data-reactroot],#__next'))fw.push('react'); if(window.__NEXT_DATA__)fw.push('next.js'); if(window.Vue||document.querySelector('[data-v-app]'))fw.push('vue'); if(window.__NUXT__)fw.push('nuxt'); const ng=document.querySelector('[ng-version]'); if(ng)fw.push('angular '+ng.getAttribute('ng-version')); if(window.jQuery)fw.push('jquery '+((window.jQuery.fn||{}).jquery||'')); if(window.Shopify)fw.push('shopify'); if(document.querySelector('link[href*="wp-content"],script[src*="wp-includes"]'))fw.push('wordpress'); if(document.querySelector('[class*="svelte-"]'))fw.push('svelte'); if(window.Ember)fw.push('ember'); if(window.angular)fw.push('angularjs'); if(window.gtag||window.dataLayer)fw.push('google-tag'); }catch(e){}
let ls=[];try{ls=Object.keys(localStorage)}catch(e){} let ss=[];try{ss=Object.keys(sessionStorage)}catch(e){}
let base=[]; try{const f=document.createElement('iframe'); f.style.display='none'; document.documentElement.appendChild(f); base=Object.keys(f.contentWindow); f.remove();}catch(e){}
const bs=new Set(base);
return JSON.stringify({title:document.title,url:location.href,lang:document.documentElement.lang||null,doctype:document.doctype?document.doctype.name:null,
meta:q('meta[name],meta[property],meta[http-equiv]').slice(0,80).map(m=>({name:m.getAttribute('name')||m.getAttribute('property')||m.getAttribute('http-equiv'),content:(m.content||'').slice(0,300)})),
headings:q('h1,h2,h3').slice(0,80).map(h=>({level:h.tagName.toLowerCase(),text:(h.innerText||'').trim().slice(0,160)})),
links:{count:q('a[href]').length,items:[...new Set(q('a[href]').map(a=>abs(a.getAttribute('href'))))].slice(0,400)},
forms:q('form').slice(0,50).map(f=>({action:abs(f.getAttribute('action')||location.href),method:(f.getAttribute('method')||'get').toLowerCase(),inputs:Array.from(f.elements).slice(0,80).map(e=>({tag:e.tagName.toLowerCase(),type:e.type||null,name:e.name||e.id||null,autocomplete:e.autocomplete||null,required:!!e.required}))})),
scripts:q('script').slice(0,400).map(s=>s.src?{src:abs(s.src),type:s.type||null,async:!!s.async,defer:!!s.defer,integrity:s.integrity||null,crossorigin:s.crossOrigin||null}:{inline:true,type:s.type||null,length:(s.textContent||'').length}),
stylesheets:q('link[rel=stylesheet]').slice(0,150).map(l=>abs(l.href)),
iframes:q('iframe').slice(0,60).map(f=>({src:abs(f.getAttribute('src')||''),sandbox:f.getAttribute('sandbox'),allow:f.getAttribute('allow')})),
buttons:q('button,[role=button],input[type=submit],input[type=button]').slice(0,150).map(b=>({text:(b.innerText||b.value||b.getAttribute('aria-label')||'').trim().slice(0,100),id:b.id||null})),
inputs_outside_forms:q('input:not(form input),textarea:not(form textarea)').slice(0,80).map(e=>({type:e.type||null,name:e.name||e.id||null})),
local_storage_keys:ls.slice(0,300),session_storage_keys:ss.slice(0,300),
service_worker_controlled:!!(navigator.serviceWorker&&navigator.serviceWorker.controller),
frameworks:fw,dom_nodes:document.getElementsByTagName('*').length,
custom_globals:Object.keys(window).filter(k=>!bs.has(k)).slice(0,300),
text_sample:(document.body?document.body.innerText:'').trim().slice(0,1500)})})()"#;

fn eval(c: &mut Cdp, expr: &str, timeout: Duration) -> Result<Value, String> {
    let r = c.call(
        "Runtime.evaluate",
        json!({ "expression": expr, "returnByValue": true, "awaitPromise": true }),
        timeout,
    )?;
    if let Some(ex) = r.get("exceptionDetails") {
        return Err(format!(
            "JavaScript: {}",
            ex["exception"]["description"].as_str().or(ex["text"].as_str()).unwrap_or("excepción")
        ));
    }
    Ok(r["result"]["value"].clone())
}

fn js_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

fn wait_loaded(c: &mut Cdp, from: usize, spec: &BrowseSpec, t0: Instant) -> Result<bool, String> {
    let mut loaded = false;
    let mut last_net = Instant::now();
    let mut seen = from;
    while t0.elapsed() < spec.timeout {
        c.pump(Duration::from_millis(100))?;
        for e in c.events.get(seen..).unwrap_or(&[]) {
            let m = e["method"].as_str().unwrap_or("");
            if m == "Page.loadEventFired" {
                loaded = true;
            }
            if m.starts_with("Network.") {
                last_net = Instant::now();
            }
        }
        seen = c.events.len();
        if loaded && last_net.elapsed() >= Duration::from_millis(spec.idle_ms) {
            return Ok(true);
        }
    }
    Ok(loaded)
}

fn screenshot(c: &mut Cdp, path: &Path) -> Result<Value, String> {
    let r = c.call(
        "Page.captureScreenshot",
        json!({ "format": "png" }),
        Duration::from_secs(20),
    )?;
    let b = base64::engine::general_purpose::STANDARD
        .decode(r["data"].as_str().unwrap_or(""))
        .map_err(|e| e.to_string())?;
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    std::fs::write(path, &b).map_err(|e| format!("{}: {e}", path.display()))?;
    use sha2::Digest;
    let h: String = sha2::Sha256::digest(&b).iter().map(|x| format!("{x:02x}")).collect();
    Ok(json!({ "path": path.to_string_lossy(), "bytes": b.len(), "sha256": h }))
}

/// Navega, interactúa y observa.
pub fn browse(spec: &BrowseSpec) -> Result<Value, String> {
    let exe = find_chrome().ok_or("provider_missing: no hay navegador de la familia Chrome (Chrome, Chromium, Edge o Brave) — instálalo o define REVA_CHROME")?;
    let t0 = Instant::now();
    let (_browser, port) = launch(&exe, spec)?;
    let version = http_get(port, "/json/version").unwrap_or(Value::Null);
    let list = http_get(port, "/json/list")?;
    let ws_url = list
        .as_array()
        .and_then(|a| a.iter().find(|t| t["type"] == "page"))
        .and_then(|t| t["webSocketDebuggerUrl"].as_str())
        .ok_or("no se encontró la pestaña de DevTools")?
        .to_string();
    let hostport = ws_url
        .trim_start_matches("ws://")
        .split('/')
        .next()
        .unwrap_or("")
        .to_string();
    let stream = TcpStream::connect(&hostport).map_err(|e| e.to_string())?;
    let (ws, _) = tungstenite::client(ws_url.as_str(), stream).map_err(|e| format!("CDP: {e}"))?;
    ws.get_ref()
        .set_read_timeout(Some(Duration::from_millis(50)))
        .map_err(|e| e.to_string())?;
    let mut c = Cdp {
        ws,
        next: 0,
        events: vec![],
    };
    let short = Duration::from_secs(15);
    for m in ["Page.enable", "Network.enable", "Runtime.enable", "Log.enable"] {
        c.call(m, json!({}), short)?;
    }
    let mut limitations: Vec<String> = Vec::new();
    let mut step_log: Vec<Value> = Vec::new();
    let start = c.events.len();
    let nav = c.call("Page.navigate", json!({ "url": spec.url }), short)?;
    if let Some(e) = nav["errorText"].as_str() {
        limitations.push(format!("la navegación falló: {e}"));
    }
    let loaded = wait_loaded(&mut c, start, spec, t0)?;
    if !loaded {
        limitations.push("la página no terminó de cargar dentro del límite".into());
    }
    let mut screenshots = Vec::new();
    for (i, st) in spec.steps.iter().enumerate() {
        let lim = Duration::from_millis(st.timeout_ms.unwrap_or(10_000));
        let mut res = json!({ "step": i });
        let r: Result<(), String> = (|| {
            if let Some(u) = &st.navigate {
                let from = c.events.len();
                c.call("Page.navigate", json!({ "url": u }), short)?;
                wait_loaded(&mut c, from, spec, Instant::now())?;
                res["navigated"] = json!(u);
            }
            if let Some(sel) = &st.wait_for {
                let ts = Instant::now();
                let expr = format!("!!document.querySelector({})", js_str(sel));
                loop {
                    if eval(&mut c, &expr, short)?.as_bool() == Some(true) {
                        res["found"] = json!(sel);
                        break;
                    }
                    if ts.elapsed() > lim {
                        return Err(format!("no apareció {sel}"));
                    }
                    c.pump(Duration::from_millis(150))?;
                }
            }
            if let Some(sel) = &st.fill {
                let text = st.text.clone().unwrap_or_default();
                let expr = format!("(()=>{{const e=document.querySelector({s}); if(!e) return false; e.focus(); const set=Object.getOwnPropertyDescriptor(Object.getPrototypeOf(e),'value'); if(set&&set.set) set.set.call(e,{t}); else e.value={t}; e.dispatchEvent(new Event('input',{{bubbles:true}})); e.dispatchEvent(new Event('change',{{bubbles:true}})); return true;}})()", s = js_str(sel), t = js_str(&text));
                if eval(&mut c, &expr, short)?.as_bool() != Some(true) {
                    return Err(format!("no existe {sel}"));
                }
                res["filled"] = json!(sel);
                if st.submit {
                    let expr = format!("(()=>{{const e=document.querySelector({s}); const f=e&&e.form; if(f){{ if(f.requestSubmit) f.requestSubmit(); else f.submit(); return true;}} e.dispatchEvent(new KeyboardEvent('keydown',{{key:'Enter',bubbles:true}})); return true;}})()", s = js_str(sel));
                    let from = c.events.len();
                    eval(&mut c, &expr, short)?;
                    wait_loaded(&mut c, from, spec, Instant::now())?;
                    res["submitted"] = json!(true);
                }
            }
            if let Some(sel) = &st.click {
                let expr = format!("(()=>{{const e=document.querySelector({s}); if(!e) return false; e.scrollIntoView(); e.click(); return true;}})()", s = js_str(sel));
                if eval(&mut c, &expr, short)?.as_bool() != Some(true) {
                    return Err(format!("no existe {sel}"));
                }
                res["clicked"] = json!(sel);
                c.pump(Duration::from_millis(spec.idle_ms))?;
            }
            if let Some(js) = &st.eval {
                res["eval"] = eval(&mut c, js, lim)?;
            }
            if let Some(w) = st.wait_ms {
                c.pump(Duration::from_millis(w.min(60_000)))?;
            }
            if let Some(p) = &st.screenshot {
                let s = screenshot(&mut c, Path::new(p))?;
                screenshots.push(s.clone());
                res["screenshot"] = s;
            }
            Ok(())
        })();
        if let Err(e) = r {
            res["error"] = json!(e);
        }
        step_log.push(res);
    }
    let structure: Value = eval(&mut c, STRUCTURE_JS, short)
        .ok()
        .and_then(|v| v.as_str().and_then(|s| serde_json::from_str(s).ok()))
        .unwrap_or(Value::Null);
    let page_url = structure["url"].as_str().unwrap_or(&spec.url).to_string();
    let cookies = c
        .call("Network.getCookies", json!({}), short)
        .map(|r| r["cookies"].clone())
        .unwrap_or(Value::Null);
    if let Some(p) = &spec.screenshot {
        match screenshot(&mut c, p) {
            Ok(s) => screenshots.push(s),
            Err(e) => limitations.push(format!("captura de pantalla: {e}")),
        }
    }
    // red
    let mut reqs: BTreeMap<String, Value> = BTreeMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut console = Vec::new();
    let mut exceptions = Vec::new();
    let mut websockets = Vec::new();
    let mut doc_headers: Option<Value> = None;
    for e in &c.events {
        let p = &e["params"];
        match e["method"].as_str().unwrap_or("") {
            "Network.requestWillBeSent" => {
                let id = p["requestId"].as_str().unwrap_or("").to_string();
                if let Some(rr) = p.get("redirectResponse") {
                    if let Some(mut prev) = reqs.remove(&id) {
                        prev["status"] = rr["status"].clone();
                        prev["redirected_to"] = p["request"]["url"].clone();
                        let k = format!("{id}@{}", order.len());
                        if let Some(slot) = order.iter_mut().find(|x| **x == id) {
                            slot.clone_from(&k);
                        }
                        reqs.insert(k, prev);
                    }
                }
                if reqs.len() < spec.max_requests {
                    order.push(id.clone());
                    reqs.insert(id, json!({
                        "url": p["request"]["url"], "method": p["request"]["method"], "type": p["type"],
                        "initiator": p["initiator"]["type"], "has_post_data": p["request"]["hasPostData"].as_bool().unwrap_or(false),
                    }));
                }
            }
            "Network.responseReceived" => {
                let id = p["requestId"].as_str().unwrap_or("");
                if let Some(r) = reqs.get_mut(id) {
                    let resp = &p["response"];
                    r["status"] = resp["status"].clone();
                    r["mime"] = resp["mimeType"].clone();
                    r["remote_ip"] = resp["remoteIPAddress"].clone();
                    r["protocol"] = resp["protocol"].clone();
                    r["from_cache"] = json!(resp["fromDiskCache"].as_bool().unwrap_or(false) || resp["fromServiceWorker"].as_bool().unwrap_or(false));
                    r["security"] = resp["securityState"].clone();
                    if p["type"] == "Document" && doc_headers.is_none() {
                        doc_headers = Some(resp["headers"].clone());
                    }
                }
            }
            "Network.loadingFinished" => {
                if let Some(r) = reqs.get_mut(p["requestId"].as_str().unwrap_or("")) {
                    r["bytes"] = p["encodedDataLength"].clone();
                }
            }
            "Network.loadingFailed" => {
                if let Some(r) = reqs.get_mut(p["requestId"].as_str().unwrap_or("")) {
                    r["failed"] = json!(true);
                    r["error"] = p["errorText"].clone();
                    r["blocked"] = p["blockedReason"].clone();
                }
            }
            "Network.webSocketCreated" => websockets.push(p["url"].clone()),
            "Runtime.consoleAPICalled" if console.len() < 300 => {
                let args: Vec<String> = p["args"]
                    .as_array()
                    .map(|a| a.iter().map(|x| x["value"].as_str().map(str::to_string).unwrap_or_else(|| x["description"].as_str().unwrap_or("").to_string())).collect())
                    .unwrap_or_default();
                console.push(json!({ "level": p["type"], "text": args.join(" ").chars().take(500).collect::<String>() }));
            }
            "Runtime.exceptionThrown" if exceptions.len() < 100 => {
                let d = &p["exceptionDetails"];
                exceptions.push(json!({ "text": d["exception"]["description"].as_str().or(d["text"].as_str()).unwrap_or("").chars().take(800).collect::<String>(), "url": d["url"], "line": d["lineNumber"] }));
            }
            "Log.entryAdded" if console.len() < 300 => {
                let en = &p["entry"];
                console.push(json!({ "level": en["level"], "source": en["source"], "text": en["text"].as_str().unwrap_or("").chars().take(500).collect::<String>(), "url": en["url"] }));
            }
            _ => {}
        }
    }
    let requests: Vec<Value> = order.iter().filter_map(|id| reqs.get(id).cloned()).collect();
    let page_host = host_of(&page_url);
    let page_site = site_of(&page_host);
    let mut by_type: BTreeMap<String, u64> = BTreeMap::new();
    let mut hosts: BTreeMap<String, (u64, bool)> = BTreeMap::new();
    let mut insecure = Vec::new();
    let https_page = page_url.starts_with("https://");
    for r in &requests {
        *by_type.entry(r["type"].as_str().unwrap_or("Other").to_string()).or_default() += 1;
        let u = r["url"].as_str().unwrap_or("");
        if u.starts_with("data:") || u.starts_with("blob:") {
            continue;
        }
        let h = host_of(u);
        let third = site_of(&h) != page_site;
        let e = hosts.entry(h).or_insert((0, third));
        e.0 += 1;
        if https_page && u.starts_with("http://") {
            insecure.push(u.to_string());
        }
    }
    let cookie_view: Vec<Value> = cookies
        .as_array()
        .map(|a| {
            a.iter()
                .map(|k| json!({ "name": k["name"], "domain": k["domain"], "path": k["path"], "secure": k["secure"], "http_only": k["httpOnly"], "same_site": k["sameSite"], "session": k["session"], "value_length": k["value"].as_str().map_or(0, str::len) }))
                .collect()
        })
        .unwrap_or_default();
    let mut findings = Vec::new();
    if let Some(h) = &doc_headers {
        let meta_csp = structure["meta"].as_array().and_then(|m| {
            m.iter()
                .find(|x| x["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case("content-security-policy")))
                .map(|x| x["content"].clone())
        });
        let get = |k: &str| {
            h.as_object()
                .and_then(|o| o.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v.clone()))
                .or_else(|| if k == "content-security-policy" { meta_csp.clone() } else { None })
        };
        for (k, why) in [
            ("content-security-policy", "sin Content-Security-Policy"),
            ("strict-transport-security", "sin HSTS"),
            ("x-content-type-options", "sin X-Content-Type-Options"),
        ] {
            if get(k).is_none() && (k != "strict-transport-security" || https_page) {
                findings.push(json!({ "severity": "low", "finding": why }));
            }
        }
        if get("x-frame-options").is_none() && !get("content-security-policy").and_then(|v| v.as_str().map(|s| s.contains("frame-ancestors"))).unwrap_or(false) {
            findings.push(json!({ "severity": "low", "finding": "sin protección contra framing (X-Frame-Options / frame-ancestors)" }));
        }
    }
    if !insecure.is_empty() {
        findings.push(json!({ "severity": "medium", "finding": "contenido mixto: peticiones http:// desde una página https", "count": insecure.len() }));
    }
    for k in &cookie_view {
        if https_page && k["secure"] == json!(false) {
            findings.push(json!({ "severity": "low", "finding": format!("cookie {} sin Secure", k["name"].as_str().unwrap_or("")) }));
        }
    }
    if let Some(sc) = structure["scripts"].as_array() {
        let ext_no_sri = sc.iter().filter(|s| s["src"].as_str().is_some_and(|u| site_of(&host_of(u)) != page_site) && s["integrity"].is_null()).count();
        if ext_no_sri > 0 {
            findings.push(json!({ "severity": "low", "finding": "scripts de terceros sin Subresource Integrity", "count": ext_no_sri }));
        }
    }
    if let Some(fs) = structure["forms"].as_array() {
        for f in fs {
            let pw = f["inputs"].as_array().is_some_and(|i| i.iter().any(|x| x["type"] == "password"));
            if pw && f["action"].as_str().is_some_and(|a| a.starts_with("http://")) {
                findings.push(json!({ "severity": "high", "finding": "formulario con contraseña que se envía por http://", "action": f["action"] }));
            }
        }
    }
    let mut saved_scripts = Vec::new();
    if let Some(dir) = &spec.save_scripts {
        let _ = std::fs::create_dir_all(dir);
        let ids: Vec<(String, String)> = order
            .iter()
            .filter_map(|id| {
                let r = reqs.get(id)?;
                (r["type"] == "Script" && r.get("failed").is_none()).then(|| (id.clone(), r["url"].as_str().unwrap_or("").to_string()))
            })
            .take(200)
            .collect();
        for (i, (id, url)) in ids.iter().enumerate() {
            if let Ok(b) = c.call("Network.getResponseBody", json!({ "requestId": id }), short) {
                let body = if b["base64Encoded"].as_bool() == Some(true) {
                    base64::engine::general_purpose::STANDARD.decode(b["body"].as_str().unwrap_or("")).unwrap_or_default()
                } else {
                    b["body"].as_str().unwrap_or("").as_bytes().to_vec()
                };
                let name: String = url.rsplit('/').next().unwrap_or("script").split(['?', '#']).next().unwrap_or("script").chars().filter(|c| c.is_ascii_alphanumeric() || "._-".contains(*c)).take(80).collect();
                let p = dir.join(format!("{i:03}_{}", if name.is_empty() { "script.js".into() } else { name }));
                if std::fs::write(&p, &body).is_ok() {
                    saved_scripts.push(json!({ "url": url, "path": p.to_string_lossy(), "bytes": body.len() }));
                }
            }
        }
    }
    let _ = c.call("Browser.close", json!({}), Duration::from_secs(3));
    let third: Vec<Value> = hosts
        .iter()
        .map(|(h, (n, t))| json!({ "host": h, "requests": n, "third_party": t }))
        .collect();
    Ok(json!({
        "url": spec.url, "final_url": page_url, "browser": { "path": exe.to_string_lossy(), "version": version["Browser"], "user_agent": version["User-Agent"] },
        "loaded": loaded, "duration_ms": t0.elapsed().as_millis() as u64,
        "page": structure,
        "network": { "requests": requests.len(), "by_type": by_type, "hosts": third, "websockets": websockets, "insecure_requests": insecure, "items": requests, "document_headers": doc_headers },
        "cookies": cookie_view,
        "console": console, "exceptions": exceptions,
        "steps": step_log, "screenshots": screenshots, "saved_scripts": saved_scripts,
        "findings": findings,
        "limitations": limitations,
    }))
}
