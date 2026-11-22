//! Captura de procesos en vivo: ejecución acotada (tiempo y salida) con PTY
//! nativo o tuberías, interacciones guionizadas (expect/send), código de
//! salida, observaciones del sistema de ficheros, syscalls (strace en Linux)
//! y comparación de ejecuciones.

use crate::fsobs;
use regex::Regex;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Paso de interacción.
#[derive(Debug, Clone, Deserialize, Default)]
pub struct Step {
    /// Espera a que la salida (desde el último expect) case con esta regex.
    pub expect: Option<String>,
    /// Envía este texto tal cual.
    pub send: Option<String>,
    /// Envía este texto + salto de línea.
    pub send_line: Option<String>,
    /// Pausa.
    pub wait_ms: Option<u64>,
    /// Límite del expect (por defecto 10 s).
    pub timeout_ms: Option<u64>,
    /// Cierra la entrada (EOF / Ctrl-D en PTY).
    #[serde(default)]
    pub close_stdin: bool,
}

#[derive(Debug, Clone)]
pub struct RunSpec {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub env: Vec<(String, String)>,
    pub steps: Vec<Step>,
    pub timeout: Duration,
    pub max_output: usize,
    /// Carpetas a observar (por defecto, el directorio de trabajo).
    pub watch: Vec<PathBuf>,
    pub pty: bool,
    pub cols: u16,
    pub rows: u16,
    /// Envuelve con strace (Linux) para observar syscalls.
    pub trace_syscalls: bool,
}

impl RunSpec {
    pub fn new(program: &str) -> Self {
        RunSpec {
            program: program.to_string(),
            args: vec![],
            cwd: None,
            env: vec![],
            steps: vec![],
            timeout: Duration::from_secs(30),
            max_output: 4 << 20,
            watch: vec![],
            pty: true,
            cols: 120,
            rows: 40,
            trace_syscalls: false,
        }
    }
}

fn ansi() -> Option<&'static Regex> {
    static R: std::sync::OnceLock<Option<Regex>> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[()][0-9A-Za-z]|\x1b[=>78]").ok()
    })
    .as_ref()
}

/// Texto legible: sin secuencias ANSI y con saltos normalizados.
pub fn clean_text(b: &[u8]) -> String {
    let s = String::from_utf8_lossy(b);
    let s = match ansi() {
        Some(r) => r.replace_all(&s, "").into_owned(),
        None => s.into_owned(),
    };
    s.replace("\r\n", "\n").replace('\r', "\n")
}

fn sha(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

enum Child {
    Pty(Box<dyn portable_pty::Child + Send + Sync>),
    Std(std::process::Child),
}

struct Exit {
    code: Option<i64>,
    signal: Option<String>,
    success: bool,
}

impl Child {
    fn try_wait(&mut self) -> Option<Exit> {
        match self {
            Child::Pty(c) => c.try_wait().ok().flatten().map(|s| Exit {
                code: Some(i64::from(s.exit_code())),
                signal: s.signal().map(str::to_string),
                success: s.success(),
            }),
            Child::Std(c) => c.try_wait().ok().flatten().map(|s| {
                #[cfg(unix)]
                let signal = {
                    use std::os::unix::process::ExitStatusExt;
                    s.signal().map(|x| format!("signal {x}"))
                };
                #[cfg(not(unix))]
                let signal = None;
                Exit {
                    code: s.code().map(i64::from),
                    signal,
                    success: s.success(),
                }
            }),
        }
    }
    fn kill(&mut self) {
        match self {
            Child::Pty(c) => {
                let _ = c.kill();
            }
            Child::Std(c) => {
                let _ = c.kill();
            }
        }
    }
    fn pid(&self) -> Option<u32> {
        match self {
            Child::Pty(c) => c.process_id(),
            Child::Std(c) => Some(c.id()),
        }
    }
}

fn spawn_reader<R: Read + Send + 'static>(
    mut r: R,
    buf: Arc<Mutex<Vec<u8>>>,
    max: usize,
    total: Arc<Mutex<usize>>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        loop {
            match r.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if let Ok(mut t) = total.lock() {
                        *t += n;
                    }
                    if let Ok(mut b) = buf.lock() {
                        let room = max.saturating_sub(b.len());
                        b.extend_from_slice(chunk.get(..n.min(room)).unwrap_or(&[]));
                    }
                }
            }
        }
    })
}

fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

/// Ejecuta y captura.
pub fn capture(spec: &RunSpec) -> Result<Value, String> {
    let mut limitations: Vec<String> = Vec::new();
    let cwd = match &spec.cwd {
        Some(c) => c.clone(),
        None => std::env::current_dir().map_err(|e| e.to_string())?,
    };
    let watch: Vec<PathBuf> = if spec.watch.is_empty() {
        vec![cwd.clone()]
    } else {
        spec.watch.clone()
    };
    // strace (solo Linux)
    let mut program = spec.program.clone();
    let mut args = spec.args.clone();
    let mut strace_out: Option<PathBuf> = None;
    if spec.trace_syscalls {
        match (cfg!(target_os = "linux"), which("strace")) {
            (true, Some(st)) => {
                let out = std::env::temp_dir().join(format!(
                    "reva-strace-{}-{}.txt",
                    std::process::id(),
                    Instant::now().elapsed().as_nanos()
                ));
                let mut a = vec![
                    "-f".to_string(),
                    "-tt".into(),
                    "-s".into(),
                    "256".into(),
                    "-o".into(),
                    out.to_string_lossy().into_owned(),
                    "--".into(),
                    program.clone(),
                ];
                a.extend(args);
                args = a;
                program = st.to_string_lossy().into_owned();
                strace_out = Some(out);
            }
            (true, None) => limitations.push("strace no está instalado: sin observación de syscalls".into()),
            _ => limitations.push("observación de syscalls solo en Linux (strace); en macOS usa fs_usage/dtruss y en Windows Process Monitor".into()),
        }
    }

    let before = fsobs::snapshot(&watch);
    let buf = Arc::new(Mutex::new(Vec::<u8>::new()));
    let total = Arc::new(Mutex::new(0usize));
    let mut readers = Vec::new();
    let t0 = Instant::now();
    let (mut child, mut writer): (Child, Option<Box<dyn Write + Send>>) = if spec.pty {
        use portable_pty::{native_pty_system, CommandBuilder, PtySize};
        let sys = native_pty_system();
        let pair = sys
            .openpty(PtySize {
                rows: spec.rows,
                cols: spec.cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("no se pudo abrir un PTY: {e}"))?;
        let mut cmd = CommandBuilder::new(&program);
        cmd.args(&args);
        cmd.cwd(&cwd);
        cmd.env("TERM", "xterm-256color");
        for (k, v) in &spec.env {
            cmd.env(k, v);
        }
        let c = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| format!("no se pudo ejecutar {program}: {e}"))?;
        drop(pair.slave);
        let r = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        readers.push(spawn_reader(r, buf.clone(), spec.max_output, total.clone()));
        let w = pair.master.take_writer().map_err(|e| e.to_string())?;
        // el master debe seguir vivo mientras corre el proceso
        let master = pair.master;
        let w: Box<dyn Write + Send> = Box::new(KeepAlive { w, _m: master });
        (Child::Pty(c), Some(w))
    } else {
        use std::process::{Command, Stdio};
        let mut c = Command::new(&program)
            .args(&args)
            .current_dir(&cwd)
            .envs(spec.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("no se pudo ejecutar {program}: {e}"))?;
        if let Some(o) = c.stdout.take() {
            readers.push(spawn_reader(o, buf.clone(), spec.max_output, total.clone()));
        }
        if let Some(e) = c.stderr.take() {
            readers.push(spawn_reader(e, buf.clone(), spec.max_output, total.clone()));
        }
        let w = c.stdin.take().map(|s| Box::new(s) as Box<dyn Write + Send>);
        (Child::Std(c), w)
    };
    let pid = child.pid();
    let mut events: Vec<Value> = Vec::new();
    let ms = |t: Instant| t.duration_since(t0).as_millis() as u64;
    let mut cursor = 0usize;
    let mut exit: Option<Exit> = None;
    let mut timed_out = false;
    'steps: for (i, st) in spec.steps.iter().enumerate() {
        if let Some(pat) = &st.expect {
            let re = Regex::new(pat).map_err(|e| format!("invalid_request: regex del paso {i}: {e}"))?;
            let lim = Duration::from_millis(st.timeout_ms.unwrap_or(10_000));
            let ts = Instant::now();
            loop {
                let text = buf.lock().map(|b| clean_text(b.get(cursor..).unwrap_or(&[]))).unwrap_or_default();
                if let Some(m) = re.find(&text) {
                    events.push(json!({ "t_ms": ms(Instant::now()), "step": i, "kind": "expect_matched", "pattern": pat, "match": m.as_str() }));
                    // avanzar el cursor en bytes aproximando con la longitud limpia
                    let raw_len = buf.lock().map(|b| b.len()).unwrap_or(cursor);
                    cursor = raw_len;
                    break;
                }
                if let Some(e) = child.try_wait() {
                    exit = Some(e);
                    events.push(json!({ "t_ms": ms(Instant::now()), "step": i, "kind": "expect_failed", "pattern": pat, "reason": "el proceso terminó" }));
                    break 'steps;
                }
                if ts.elapsed() > lim || t0.elapsed() > spec.timeout {
                    events.push(json!({ "t_ms": ms(Instant::now()), "step": i, "kind": "expect_timeout", "pattern": pat }));
                    break 'steps;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        if let Some(w) = st.wait_ms {
            std::thread::sleep(Duration::from_millis(w.min(60_000)));
        }
        let mut payload = st.send.clone().unwrap_or_default();
        if let Some(l) = &st.send_line {
            payload.push_str(l);
            payload.push(if spec.pty { '\r' } else { '\n' });
        }
        if !payload.is_empty() {
            if let Some(wr) = writer.as_mut() {
                let ok = wr.write_all(payload.as_bytes()).and_then(|_| wr.flush()).is_ok();
                events.push(json!({ "t_ms": ms(Instant::now()), "step": i, "kind": "input", "bytes": payload.len(), "text": payload, "ok": ok }));
            }
        }
        if st.close_stdin {
            if spec.pty {
                if let Some(wr) = writer.as_mut() {
                    let _ = wr.write_all(&[4]);
                    let _ = wr.flush();
                }
            } else {
                writer = None;
            }
            events.push(json!({ "t_ms": ms(Instant::now()), "step": i, "kind": "eof" }));
        }
    }
    if !spec.pty && spec.steps.iter().all(|s| !s.close_stdin) {
        // sin PTY, cerrar stdin tras los pasos para que los programas que leen hasta EOF terminen
        writer = None;
    }
    if exit.is_none() {
        loop {
            if let Some(e) = child.try_wait() {
                exit = Some(e);
                break;
            }
            if t0.elapsed() > spec.timeout {
                timed_out = true;
                child.kill();
                std::thread::sleep(Duration::from_millis(100));
                exit = child.try_wait();
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    let duration = t0.elapsed();
    drop(writer);
    // dar tiempo a vaciar el PTY
    let tdrain = Instant::now();
    for r in readers {
        while !r.is_finished() && tdrain.elapsed() < Duration::from_millis(1500) {
            std::thread::sleep(Duration::from_millis(10));
        }
        if r.is_finished() {
            let _ = r.join();
        }
    }
    let raw = buf.lock().map(|b| b.clone()).unwrap_or_default();
    let total = total.lock().map(|t| *t).unwrap_or(raw.len());
    if total > raw.len() {
        limitations.push(format!(
            "salida recortada a {} de {} bytes",
            raw.len(),
            total
        ));
    }
    if timed_out {
        limitations.push(format!(
            "el proceso superó el límite de {}s y se terminó",
            spec.timeout.as_secs()
        ));
    }
    let after = fsobs::snapshot(&watch);
    let syscalls = strace_out.as_ref().and_then(|p| {
        let t = std::fs::read_to_string(p).ok()?;
        let _ = std::fs::remove_file(p);
        Some(reva_capture::process::parse_strace(&t))
    });
    if !spec.pty {
        limitations.push("sin PTY: stdout y stderr se mezclan en orden de llegada".into());
    }
    let output = clean_text(&raw);
    let ex = exit.unwrap_or(Exit {
        code: None,
        signal: None,
        success: false,
    });
    Ok(json!({
        "program": spec.program, "args": spec.args, "cwd": cwd.to_string_lossy(), "pid": pid,
        "pty": spec.pty, "platform": std::env::consts::OS,
        "exit": { "code": ex.code, "signal": ex.signal, "success": ex.success, "timed_out": timed_out },
        "duration_ms": duration.as_millis() as u64,
        "output": output, "output_bytes": total, "output_sha256": sha(&raw), "output_truncated": total > raw.len(),
        "events": events,
        "filesystem": fsobs::diff(&before, &after),
        "syscalls": syscalls,
        "limitations": limitations,
    }))
}

struct KeepAlive {
    w: Box<dyn Write + Send>,
    _m: Box<dyn portable_pty::MasterPty + Send>,
}
impl Write for KeepAlive {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.w.write(b)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.w.flush()
    }
}

/// Normaliza la salida para comparar: quita líneas que casen con `ignore`.
fn norm_lines<'a>(text: &'a str, ignore: &[Regex]) -> Vec<&'a str> {
    text.lines()
        .map(str::trim_end)
        .filter(|l| !ignore.iter().any(|r| r.is_match(l)))
        .collect()
}

fn paths(v: &Value, k: &str) -> std::collections::BTreeMap<String, Value> {
    v["filesystem"][k]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|e| Some((e["path"].as_str()?.to_string(), e.clone())))
                .collect()
        })
        .unwrap_or_default()
}

/// Compara dos capturas: salida, código de salida, ficheros y syscalls.
pub fn compare_runs(a: &Value, b: &Value, ignore: &[String]) -> Result<Value, String> {
    let ign: Vec<Regex> = ignore
        .iter()
        .map(|p| Regex::new(p).map_err(|e| format!("invalid_request: {e}")))
        .collect::<Result<_, _>>()?;
    let la = norm_lines(a["output"].as_str().unwrap_or(""), &ign);
    let lb = norm_lines(b["output"].as_str().unwrap_or(""), &ign);
    let first_diff = la.iter().zip(lb.iter()).position(|(x, y)| x != y).or(if la.len() != lb.len() {
        Some(la.len().min(lb.len()))
    } else {
        None
    });
    let mut count = std::collections::BTreeMap::<&str, i64>::new();
    for l in &la {
        *count.entry(l).or_default() += 1;
    }
    for l in &lb {
        *count.entry(l).or_default() -= 1;
    }
    let only_a: Vec<&str> = count.iter().filter(|(_, n)| **n > 0).map(|(l, _)| *l).take(200).collect();
    let only_b: Vec<&str> = count.iter().filter(|(_, n)| **n < 0).map(|(l, _)| *l).take(200).collect();
    let output_equal = first_diff.is_none();
    let exit_equal = a["exit"]["code"] == b["exit"]["code"] && a["exit"]["signal"] == b["exit"]["signal"];
    let mut fs = serde_json::Map::new();
    let mut fs_equal = true;
    for k in ["created", "modified", "deleted"] {
        let pa = paths(a, k);
        let pb = paths(b, k);
        let oa: Vec<&String> = pa.keys().filter(|p| !pb.contains_key(*p)).collect();
        let ob: Vec<&String> = pb.keys().filter(|p| !pa.contains_key(*p)).collect();
        let content: Vec<&String> = pa
            .iter()
            .filter(|(p, v)| pb.get(*p).is_some_and(|w| w["sha256"] != v["sha256"] || w["sha256_after"] != v["sha256_after"]))
            .map(|(p, _)| p)
            .collect();
        fs_equal &= oa.is_empty() && ob.is_empty() && content.is_empty();
        fs.insert(k.into(), json!({ "only_a": oa, "only_b": ob, "content_differs": content }));
    }
    let sys = |v: &Value, k: &str| -> std::collections::BTreeSet<String> {
        v["syscalls"][k]
            .as_array()
            .map(|x| x.iter().filter_map(|e| e["path"].as_str().or(e["endpoint"].as_str()).or(e.as_str()).map(str::to_string)).collect())
            .unwrap_or_default()
    };
    let (fa, fb) = (sys(a, "files"), sys(b, "files"));
    let (ca, cb) = (sys(a, "network"), sys(b, "network"));
    let verdict = if output_equal && exit_equal && fs_equal {
        "equivalent_observed"
    } else {
        "different"
    };
    Ok(json!({
        "verdict": verdict,
        "note": "equivalent_observed solo afirma igualdad en lo observado (salida normalizada, código de salida y ficheros vigilados), no equivalencia total",
        "exit": { "equal": exit_equal, "a": a["exit"], "b": b["exit"] },
        "output": { "equal": output_equal, "first_different_line": first_diff, "lines_a": la.len(), "lines_b": lb.len(), "only_in_a": only_a, "only_in_b": only_b, "ignored_patterns": ignore },
        "filesystem": { "equal": fs_equal, "detail": fs },
        "syscalls": {
            "files_only_a": fa.difference(&fb).take(200).collect::<Vec<_>>(), "files_only_b": fb.difference(&fa).take(200).collect::<Vec<_>>(),
            "connections_only_a": ca.difference(&cb).collect::<Vec<_>>(), "connections_only_b": cb.difference(&ca).collect::<Vec<_>>(),
        },
        "duration_ms": { "a": a["duration_ms"], "b": b["duration_ms"] },
    }))
}
