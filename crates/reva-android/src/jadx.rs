//! JADX headless (opcional): detección y ejecución con límite de tiempo.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Ejecutable de JADX: REVA_JADX o `jadx`/`jadx.bat` en el PATH.
pub fn find() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("REVA_JADX") {
        let p = PathBuf::from(p);
        if p.exists() {
            return Some(p);
        }
    }
    let names: &[&str] = if cfg!(windows) {
        &["jadx.bat", "jadx.cmd", "jadx.exe"]
    } else {
        &["jadx"]
    };
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .flat_map(|d| names.iter().map(move |n| d.join(n)))
        .find(|p| p.is_file())
}

pub fn status() -> Value {
    match find() {
        Some(p) => json!({ "available": true, "path": p.to_string_lossy() }),
        None => {
            json!({ "available": false, "remediation": { "action": "install_jadx", "hint": "descarga jadx (github.com/skylot/jadx), añade bin/ al PATH o define REVA_JADX=<ruta a jadx>" } })
        }
    }
}

/// Descompila a `out_dir` (sin recursos). Devuelve nº de ficheros .java.
pub fn decompile(apk: &Path, out_dir: &Path, timeout: Duration) -> Result<Value, String> {
    let exe = find().ok_or("provider_missing: JADX no está instalado (REVA_JADX o PATH)")?;
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let mut child = Command::new(&exe)
        .arg("--no-res")
        .arg("--show-bad-code")
        .arg("-d")
        .arg(out_dir)
        .arg(apk)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("no se pudo ejecutar jadx: {e}"))?;
    let t0 = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if t0.elapsed() > timeout => {
                let _ = child.kill();
                return Err(format!(
                    "resource_constraint: jadx superó el límite de {}s",
                    timeout.as_secs()
                ));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(e.to_string()),
        }
    }
    let mut n = 0usize;
    let mut stack = vec![out_dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).map_err(|e| e.to_string())?.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "java") {
                n += 1;
            }
        }
    }
    Ok(
        json!({ "output": out_dir.to_string_lossy(), "java_files": n, "seconds": t0.elapsed().as_secs_f32() }),
    )
}
