//! Frida: generación de scripts de traza (ObjC, Java, exports nativos,
//! direcciones) y ejecución acotada con un driver en Python que recoge los
//! mensajes como JSON. Local, USB (`-U`) o remoto.

use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Qué trazar.
#[derive(Debug, Clone, Deserialize, Default)]
pub struct Hooks {
    /// "-[Clase selector:]" o "+[Clase sel]" o "Clase selector:"
    #[serde(default)]
    pub objc: Vec<String>,
    /// "com.pkg.Clase.metodo" (todas las sobrecargas)
    #[serde(default)]
    pub java: Vec<String>,
    /// "open", "libc.so!connect", "libssl.so!SSL_write"
    #[serde(default)]
    pub native: Vec<String>,
    /// "modulo+0x1234" o "0x7fff…"
    #[serde(default)]
    pub addresses: Vec<String>,
    /// Muestra la pila de llamadas en cada entrada.
    #[serde(default)]
    pub backtrace: bool,
    /// Máximo de eventos por hook.
    pub max_events: Option<u32>,
}

fn js(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// Genera el script JavaScript de Frida.
pub fn script(h: &Hooks) -> String {
    let max = h.max_events.unwrap_or(200);
    let mut s = String::new();
    s.push_str(&format!(
        "'use strict';\nconst MAX = {max}; const counts = {{}}; const BT = {};\n",
        h.backtrace
    ));
    s.push_str(r#"function emit(hook, kind, data) { counts[hook] = (counts[hook] || 0) + 1; if (counts[hook] > MAX) return; send(Object.assign({ hook: hook, kind: kind, ts: Date.now(), tid: Process.getCurrentThreadId() }, data)); }
function bt(ctx) { if (!BT) return undefined; try { return Thread.backtrace(ctx, Backtracer.ACCURATE).slice(0, 12).map(a => DebugSymbol.fromAddress(a).toString()); } catch (e) { return undefined; } }
function str(p) { try { if (p.isNull()) return null; const o = new ObjC.Object(p); return o.toString().slice(0, 300); } catch (e) { return p.toString(); } }
function cstr(p) { try { if (p.isNull()) return null; const s = p.readCString(); return s === null ? null : s.slice(0, 256); } catch (e) { return null; } }
function resolveNative(spec) { let mod = null, name = spec; const i = spec.indexOf('!'); if (i >= 0) { mod = spec.slice(0, i); name = spec.slice(i + 1); }
  try { if (mod) { const m = Process.getModuleByName(mod); return m.getExportByName(name); } } catch (e) {}
  try { return Module.getGlobalExportByName(name); } catch (e) {}
  try { return Module.findExportByName(mod, name); } catch (e) {} return null; }
"#);
    for o in &h.objc {
        let o = o.trim();
        let (cls, sel, plus) = if let Some(inner) = o.strip_prefix("-[").or_else(|| o.strip_prefix("+[")) {
            let inner = inner.trim_end_matches(']');
            let (c, sel) = inner.split_once(' ').unwrap_or((inner, ""));
            (c.to_string(), sel.to_string(), o.starts_with('+'))
        } else {
            let (c, sel) = o.split_once(' ').unwrap_or((o, ""));
            (c.to_string(), sel.to_string(), false)
        };
        let nargs = sel.matches(':').count();
        let key = format!("{}{}", if plus { "+ " } else { "- " }, sel);
        s.push_str(&format!(
            r#"if (ObjC.available) {{ try {{ const c = ObjC.classes[{c}]; const m = c && c[{k}]; if (!m) send({{ hook: {o}, kind: 'missing' }}); else Interceptor.attach(m.implementation, {{
  onEnter(args) {{ this.a = []; for (let i = 0; i < {n}; i++) this.a.push(str(args[i + 2])); emit({o}, 'enter', {{ self: str(args[0]), args: this.a, backtrace: bt(this.context) }}); }},
  onLeave(ret) {{ emit({o}, 'leave', {{ ret: str(ret) }}); }} }}); }} catch (e) {{ send({{ hook: {o}, kind: 'error', error: e.toString() }}); }} }} else send({{ hook: {o}, kind: 'missing', error: 'ObjC no disponible' }});
"#,
            c = js(&cls),
            k = js(&key),
            o = js(o),
            n = nargs
        ));
    }
    for j in &h.java {
        let (cls, m) = j.rsplit_once('.').unwrap_or((j.as_str(), ""));
        s.push_str(&format!(
            r#"if (typeof Java !== 'undefined' && Java.available) Java.perform(() => {{ try {{ const C = Java.use({c}); C[{m}].overloads.forEach(ov => {{ ov.implementation = function () {{ const a = Array.prototype.slice.call(arguments).map(x => {{ try {{ return String(x).slice(0, 300); }} catch (e) {{ return '?'; }} }});
  emit({h}, 'enter', {{ signature: ov.argumentTypes.map(t => t.className).join(','), args: a }}); const r = ov.apply(this, arguments); emit({h}, 'leave', {{ ret: (r === undefined || r === null) ? null : String(r).slice(0, 300) }}); return r; }}; }}); }} catch (e) {{ send({{ hook: {h}, kind: 'error', error: e.toString() }}); }} }}); else send({{ hook: {h}, kind: 'missing', error: 'Java no disponible' }});
"#,
            c = js(cls),
            m = js(m),
            h = js(j)
        ));
    }
    for n in &h.native {
        s.push_str(&format!(
            r#"(() => {{ const p = resolveNative({n}); if (!p) {{ send({{ hook: {n}, kind: 'missing' }}); return; }} Interceptor.attach(p, {{
  onEnter(args) {{ const a = []; for (let i = 0; i < 4; i++) a.push(args[i].toString()); const s0 = cstr(args[0]); emit({n}, 'enter', {{ args: a, arg0_string: (s0 && /^[\x20-\x7e]{{2,}}$/.test(s0)) ? s0 : undefined, backtrace: bt(this.context) }}); }},
  onLeave(ret) {{ emit({n}, 'leave', {{ ret: ret.toString() }}); }} }}); }})();
"#,
            n = js(n)
        ));
    }
    for a in &h.addresses {
        s.push_str(&format!(
            r#"(() => {{ const spec = {a}; let p; try {{ const i = spec.indexOf('+'); p = i > 0 ? Process.getModuleByName(spec.slice(0, i)).base.add(ptr(spec.slice(i + 1))) : ptr(spec); }} catch (e) {{ send({{ hook: spec, kind: 'missing', error: e.toString() }}); return; }}
  Interceptor.attach(p, {{ onEnter(args) {{ const a = []; for (let i = 0; i < 4; i++) a.push(args[i].toString()); emit(spec, 'enter', {{ args: a, backtrace: bt(this.context) }}); }}, onLeave(ret) {{ emit(spec, 'leave', {{ ret: ret.toString() }}); }} }}); }})();
"#,
            a = js(a)
        ));
    }
    s.push_str("send({ kind: 'ready', arch: Process.arch, platform: Process.platform, pid: Process.id });\n");
    s
}

const DRIVER: &str = r#"
import sys, json, time, frida
cfg = json.loads(sys.argv[1])
out = []
def on_message(m, data):
    if m.get('type') == 'send':
        out.append({'type': 'send', 'payload': m.get('payload')})
    else:
        out.append({'type': m.get('type'), 'description': m.get('description'), 'stack': m.get('stack')})
dev = frida.get_local_device()
if cfg.get('usb'): dev = frida.get_usb_device(timeout=10)
if cfg.get('remote'): dev = frida.get_device_manager().add_remote_device(cfg['remote'])
pid = None
spawned = False
if cfg.get('spawn'):
    argv = cfg['spawn']
    stdout = []
    dev.on('output', lambda p, fd, data: stdout.append(data.decode('utf-8', 'replace')))
    pid = dev.spawn(argv, stdio='pipe'); spawned = True
    if cfg.get('stdin'):
        pass
elif cfg.get('pid'):
    pid = int(cfg['pid'])
else:
    pid = dev.get_process(cfg['name']).pid
session = dev.attach(pid)
script = session.create_script(open(cfg['script'], encoding='utf-8').read())
script.on('message', on_message)
script.load()
if spawned:
    dev.resume(pid)
    if cfg.get('stdin'):
        try: dev.input(pid, cfg['stdin'].encode('utf-8'))
        except Exception as e: out.append({'type': 'error', 'description': 'stdin: ' + str(e)})
end = time.time() + cfg.get('seconds', 10)
detached = []
session.on('detached', lambda reason, crash: detached.append(str(reason)))
while time.time() < end and not detached:
    time.sleep(0.05)
try:
    session.detach()
except Exception:
    pass
if spawned and cfg.get('kill', True):
    try: dev.kill(pid)
    except Exception: pass
print('\n@@REVA@@' + json.dumps({'pid': pid, 'device': dev.name, 'messages': out, 'detached': detached, 'output': ''.join(globals().get('stdout', []))[:200000]}))
"#;

pub fn find_python_with_frida() -> Option<PathBuf> {
    let cands: Vec<String> = std::env::var("REVA_PYTHON")
        .ok()
        .into_iter()
        .chain(["python3", "python", "py"].iter().map(|s| s.to_string()))
        .collect();
    for c in cands {
        let ok = Command::new(&c)
            .args(["-c", "import frida"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            return Some(PathBuf::from(c));
        }
    }
    None
}

pub fn frida_version() -> Option<String> {
    let py = find_python_with_frida()?;
    let o = Command::new(py)
        .args(["-c", "import frida; print(frida.__version__)"])
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

#[derive(Debug, Clone, Default)]
pub struct Target {
    pub spawn: Vec<String>,
    pub pid: Option<u32>,
    pub name: Option<String>,
    pub usb: bool,
    pub remote: Option<String>,
    /// Entrada estándar para el proceso lanzado.
    pub stdin: Option<String>,
}

/// Ejecuta el script durante `seconds` y devuelve los eventos.
pub fn trace(target: &Target, hooks: &Hooks, extra_script: Option<&str>, seconds: u64) -> Result<Value, String> {
    let py = find_python_with_frida().ok_or("provider_missing: Frida no está instalado — `pip install frida-tools` (y frida-server en el dispositivo para -U)")?;
    let mut src = script(hooks);
    if let Some(x) = extra_script {
        src.push('\n');
        src.push_str(x);
    }
    let dir = std::env::temp_dir();
    let tag = format!("{}-{}", std::process::id(), Instant::now().elapsed().as_nanos());
    let sp = dir.join(format!("reva-frida-{tag}.js"));
    let dp = dir.join(format!("reva-frida-{tag}.py"));
    std::fs::write(&sp, &src).map_err(|e| e.to_string())?;
    std::fs::write(&dp, DRIVER).map_err(|e| e.to_string())?;
    let secs = seconds.clamp(1, 600);
    let cfg = json!({
        "spawn": if target.spawn.is_empty() { Value::Null } else { json!(target.spawn) },
        "pid": target.pid, "name": target.name, "usb": target.usb, "remote": target.remote, "stdin": target.stdin,
        "script": sp.to_string_lossy(), "seconds": secs,
    });
    if target.spawn.is_empty() && target.pid.is_none() && target.name.is_none() {
        return Err("invalid_request: indica spawn, pid o name".into());
    }
    let t0 = Instant::now();
    let mut child = Command::new(&py)
        .arg(&dp)
        .arg(cfg.to_string())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut out = child.stdout.take().ok_or("sin stdout")?;
    let mut err = child.stderr.take().ok_or("sin stderr")?;
    let ro = std::thread::spawn(move || {
        use std::io::Read;
        let mut v = Vec::new();
        let _ = out.by_ref().take(64 << 20).read_to_end(&mut v);
        v
    });
    let re = std::thread::spawn(move || {
        use std::io::Read;
        let mut v = Vec::new();
        let _ = err.by_ref().take(1 << 20).read_to_end(&mut v);
        v
    });
    let limit = Duration::from_secs(secs + 30);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if t0.elapsed() > limit => {
                let _ = child.kill();
                break;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(e.to_string()),
        }
    }
    let o = String::from_utf8_lossy(&ro.join().unwrap_or_default()).into_owned();
    let e = String::from_utf8_lossy(&re.join().unwrap_or_default()).into_owned();
    let _ = std::fs::remove_file(&dp);
    let _ = std::fs::remove_file(&sp);
    let parsed: Value = o
        .rsplit_once("@@REVA@@")
        .and_then(|(_, j)| serde_json::from_str(j.trim()).ok())
        .ok_or_else(|| format!("Frida falló: {}", e.lines().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(" | ")))?;
    let msgs = parsed["messages"].as_array().cloned().unwrap_or_default();
    let mut by_hook: std::collections::BTreeMap<String, u64> = std::collections::BTreeMap::new();
    let mut missing = Vec::new();
    let mut errors = Vec::new();
    let mut events = Vec::new();
    let mut info = Value::Null;
    for m in &msgs {
        let p = &m["payload"];
        if m["type"] != "send" {
            errors.push(m.clone());
            continue;
        }
        match p["kind"].as_str() {
            Some("ready") => info = p.clone(),
            Some("missing") => missing.push(p.clone()),
            Some("error") => errors.push(p.clone()),
            _ => {
                if let Some(h) = p["hook"].as_str() {
                    *by_hook.entry(h.to_string()).or_default() += 1;
                }
                events.push(p.clone());
            }
        }
    }
    Ok(json!({
        "pid": parsed["pid"], "device": parsed["device"], "process": info, "detached": parsed["detached"], "process_output": parsed["output"],
        "duration_ms": t0.elapsed().as_millis() as u64,
        "hooks_hit": by_hook, "missing_hooks": missing, "errors": errors,
        "events": events, "script": src,
    }))
}
