//! Consola y scripts Python compatibles con IDAPython.
//!
//! Python corre en un **proceso aparte** (el Python que tengas instalado, con tus
//! paquetes de pip) y habla con Reva por líneas JSON en stdin/stdout. Ventajas
//! frente a incrustar el intérprete: Reva no depende de ninguna DLL de Python,
//! un script que se cuelga o revienta no tira la app (se detiene matando el
//! proceso) y funciona igual en Windows, macOS y Linux.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};

pub type R<T> = Result<T, String>;

/// Ficheros del paquete Python (se escriben en una carpeta temporal la primera vez).
const FILES: &[(&str, &str)] = &[
    ("reva_boot.py", include_str!("../python/reva_boot.py")),
    (
        "reva/__init__.py",
        include_str!("../python/reva/__init__.py"),
    ),
    ("reva/_chan.py", include_str!("../python/reva/_chan.py")),
    ("idc.py", include_str!("../python/idc.py")),
    ("idautils.py", include_str!("../python/idautils.py")),
    ("idaapi.py", include_str!("../python/idaapi.py")),
    ("ida_auto.py", include_str!("../python/ida_auto.py")),
    ("ida_bytes.py", include_str!("../python/ida_bytes.py")),
    ("ida_entry.py", include_str!("../python/ida_entry.py")),
    ("ida_funcs.py", include_str!("../python/ida_funcs.py")),
    ("ida_idaapi.py", include_str!("../python/ida_idaapi.py")),
    ("ida_hexrays.py", include_str!("../python/ida_hexrays.py")),
    ("ida_kernwin.py", include_str!("../python/ida_kernwin.py")),
    ("ida_lines.py", include_str!("../python/ida_lines.py")),
    ("ida_nalt.py", include_str!("../python/ida_nalt.py")),
    ("ida_name.py", include_str!("../python/ida_name.py")),
    ("ida_segment.py", include_str!("../python/ida_segment.py")),
    ("ida_ua.py", include_str!("../python/ida_ua.py")),
    ("ida_xref.py", include_str!("../python/ida_xref.py")),
];

/// Escribe el paquete en `<tmp>/reva-python-<hash>/` (idempotente) y devuelve la carpeta.
pub fn install_package() -> R<PathBuf> {
    // FNV-1a del contenido: cada versión del paquete va en su propia carpeta.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for (n, c) in FILES {
        for b in n.bytes().chain(c.bytes()) {
            h = (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
        }
    }
    let dir = std::env::temp_dir().join(format!("reva-python-{h:016x}"));
    for (name, content) in FILES {
        let p = dir.join(name);
        if std::fs::read_to_string(&p).ok().as_deref() == Some(content) {
            continue;
        }
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&p, content).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    Ok(dir)
}

/// Intérpretes a probar, en orden. `REVA_PYTHON` tiene prioridad.
pub fn candidates() -> Vec<Vec<String>> {
    let mut v = Vec::new();
    if let Ok(p) = std::env::var("REVA_PYTHON") {
        if !p.trim().is_empty() {
            v.push(vec![p.trim().to_string()]);
        }
    }
    if cfg!(windows) {
        v.push(vec!["py".into(), "-3".into()]);
        v.push(vec!["python".into()]);
        v.push(vec!["python3".into()]);
    } else {
        v.push(vec!["python3".into()]);
        v.push(vec!["python".into()]);
    }
    v
}

/// Resultado de una ejecución.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ExecResult {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Hubo llamadas que modificaron la sesión (renombres, comentarios).
    pub mutated: bool,
    pub calls: usize,
    pub ms: f64,
}

/// Qué ejecutar.
pub enum Job<'a> {
    /// Código de la consola (estado persistente; la última expresión se imprime).
    Repl { code: &'a str },
    /// Fichero `.py` (espacio de nombres nuevo, `sys.argv`, `__file__`).
    File { path: &'a Path, args: &'a [String] },
}

/// Proceso Python vivo.
pub struct PyHost {
    child: Arc<Mutex<Child>>,
    stdin: ChildStdin,
    out: BufReader<ChildStdout>,
    stderr_tail: Arc<Mutex<String>>,
    pub python: String,
    pub version: String,
}

/// Proceso recién lanzado: hijo, stdin, stdout y cola de stderr.
type Spawned = (
    Child,
    ChildStdin,
    BufReader<ChildStdout>,
    Arc<Mutex<String>>,
);

fn spawn(cmd: &[String], boot: &Path) -> R<Spawned> {
    let (exe, pre) = cmd.split_first().ok_or("intérprete vacío")?;
    let mut c = Command::new(exe);
    c.args(pre).arg("-u").arg("-X").arg("utf8").arg(boot);
    c.env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONUNBUFFERED", "1")
        .env("PYTHONDONTWRITEBYTECODE", "1");
    c.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = c.spawn().map_err(|e| format!("{}: {e}", cmd.join(" ")))?;
    let stdin = child.stdin.take().ok_or("sin stdin")?;
    let stdout = child.stdout.take().ok_or("sin stdout")?;
    let tail = Arc::new(Mutex::new(String::new()));
    if let Some(err) = child.stderr.take() {
        let t = tail.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                if let Ok(mut s) = t.lock() {
                    s.push_str(&line);
                    s.push('\n');
                    if s.len() > 8000 {
                        let cut = s.len() - 4000;
                        let idx = (cut..s.len())
                            .find(|&i| s.is_char_boundary(i))
                            .unwrap_or(s.len());
                        s.drain(..idx);
                    }
                }
            }
        });
    }
    Ok((child, stdin, BufReader::new(stdout), tail))
}

impl PyHost {
    /// Busca un Python que funcione y arranca el proceso.
    pub fn start() -> R<PyHost> {
        let dir = install_package()?;
        let boot = dir.join("reva_boot.py");
        let mut errors = Vec::new();
        for cmd in candidates() {
            let (child, stdin, mut out, tail) = match spawn(&cmd, &boot) {
                Ok(x) => x,
                Err(e) => {
                    errors.push(e);
                    continue;
                }
            };
            let child = Arc::new(Mutex::new(child));
            let mut line = String::new();
            let hello = out
                .read_line(&mut line)
                .ok()
                .filter(|&n| n > 0)
                .and_then(|_| serde_json::from_str::<Value>(&line).ok());
            match hello {
                Some(h) if h.get("t").and_then(Value::as_str) == Some("hello") => {
                    let version = h
                        .get("version")
                        .and_then(Value::as_str)
                        .unwrap_or("?")
                        .to_string();
                    let python = h
                        .get("executable")
                        .and_then(Value::as_str)
                        .unwrap_or(&cmd.join(" "))
                        .to_string();
                    return Ok(PyHost {
                        child,
                        stdin,
                        out,
                        stderr_tail: tail,
                        python,
                        version,
                    });
                }
                _ => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    let msg = tail
                        .lock()
                        .map(|t| t.trim().to_string())
                        .unwrap_or_default();
                    if let Ok(mut c) = child.lock() {
                        let _ = c.kill();
                        let _ = c.wait();
                    }
                    errors.push(format!(
                        "{}: {}",
                        cmd.join(" "),
                        if msg.is_empty() {
                            "no respondió".into()
                        } else {
                            msg
                        }
                    ));
                }
            }
        }
        Err(format!(
            "No se pudo arrancar Python 3. Instálalo desde python.org (marca \"Add to PATH\") o define REVA_PYTHON con la ruta del intérprete.\nIntentos:\n  {}",
            errors.join("\n  ")
        ))
    }

    /// Para detener un script en marcha desde otro hilo.
    pub fn killer(&self) -> Arc<Mutex<Child>> {
        self.child.clone()
    }

    pub fn is_alive(&self) -> bool {
        self.child
            .lock()
            .map(|mut c| matches!(c.try_wait(), Ok(None)))
            .unwrap_or(false)
    }

    /// Ejecuta un trabajo. `dispatch(método, parámetros)` atiende las llamadas al
    /// motor; `output(texto, es_error)` recibe lo que imprime el script.
    pub fn exec(
        &mut self,
        job: Job<'_>,
        dispatch: &mut dyn FnMut(&str, &Value) -> R<Value>,
        output: &mut dyn FnMut(&str, bool),
    ) -> R<ExecResult> {
        let t0 = std::time::Instant::now();
        let msg = match job {
            Job::Repl { code } => {
                json!({"t": "exec", "mode": "repl", "code": code, "name": "<consola>"})
            }
            Job::File { path, args } => {
                let code = std::fs::read_to_string(path)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                json!({"t": "exec", "mode": "file", "code": code, "path": path.display().to_string(), "args": args})
            }
        };
        self.send(&msg)?;
        let mut mutated = false;
        let mut calls = 0usize;
        let mut line = String::new();
        loop {
            line.clear();
            let n = self.out.read_line(&mut line).map_err(|e| e.to_string())?;
            if n == 0 {
                if let Ok(mut c) = self.child.lock() {
                    let _ = c.wait();
                }
                let tail = self
                    .stderr_tail
                    .lock()
                    .map(|t| t.trim().to_string())
                    .unwrap_or_default();
                return Err(if tail.is_empty() {
                    "Python se detuvo (script detenido o proceso cerrado); se reinicia en la próxima ejecución".into()
                } else {
                    format!("El proceso Python terminó:\n{tail}")
                });
            }
            let Ok(m) = serde_json::from_str::<Value>(&line) else {
                output(&line, false);
                continue;
            };
            match m.get("t").and_then(Value::as_str) {
                Some("out") => output(m.get("s").and_then(Value::as_str).unwrap_or(""), false),
                Some("err") => output(m.get("s").and_then(Value::as_str).unwrap_or(""), true),
                Some("call") => {
                    calls += 1;
                    let id = m.get("id").cloned().unwrap_or(Value::Null);
                    let method = m.get("m").and_then(Value::as_str).unwrap_or("");
                    let params = m.get("p").cloned().unwrap_or(Value::Null);
                    if crate::rpc::is_mutation(method) {
                        mutated = true;
                    }
                    let reply = match dispatch(method, &params) {
                        Ok(v) => json!({"id": id, "ok": v}),
                        Err(e) => json!({"id": id, "err": e}),
                    };
                    self.send(&reply)?;
                }
                Some("done") => {
                    let error = m.get("err").and_then(Value::as_str).map(str::to_string);
                    return Ok(ExecResult {
                        ok: error.is_none(),
                        error,
                        mutated,
                        calls,
                        ms: t0.elapsed().as_secs_f64() * 1000.0,
                    });
                }
                _ => {}
            }
        }
    }

    fn send(&mut self, v: &Value) -> R<()> {
        let mut s = v.to_string();
        s.push('\n');
        self.stdin
            .write_all(s.as_bytes())
            .and_then(|_| self.stdin.flush())
            .map_err(|e| format!("Python no responde: {e}"))
    }
}

impl Drop for PyHost {
    fn drop(&mut self) {
        if let Ok(mut c) = self.child.lock() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}
