//! Herramientas externas opcionales (TShark, sigrok-cli…): detección y
//! ejecución acotada. Nunca son obligatorias.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub fn which(name: &str, env: &str) -> Option<PathBuf> {
    if let Ok(p) = std::env::var(env) {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    let path = std::env::var_os("PATH")?;
    let exts: &[&str] = if cfg!(windows) {
        &[".exe", ".bat", ".cmd", ""]
    } else {
        &[""]
    };
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    if cfg!(windows) {
        dirs.push(PathBuf::from(r"C:\Program Files\Wireshark"));
        dirs.push(PathBuf::from(r"C:\Program Files\sigrok\sigrok-cli"));
    }
    dirs.into_iter()
        .flat_map(|d| exts.iter().map(move |e| d.join(format!("{name}{e}"))))
        .find(|p| p.is_file())
}

pub fn status(name: &str, env: &str, hint: &str) -> Value {
    match which(name, env) {
        Some(p) => json!({ "tool": name, "available": true, "path": p.to_string_lossy() }),
        None => {
            json!({ "tool": name, "available": false, "remediation": { "action": format!("install_{}", name.replace('-', "_")), "hint": hint } })
        }
    }
}

/// Ejecuta con límite de tiempo y de salida.
pub fn run(exe: &Path, args: &[&str], timeout: Duration, max_out: usize) -> Result<String, String> {
    let mut child = Command::new(exe)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("no se pudo ejecutar {}: {e}", exe.display()))?;
    let mut out = child.stdout.take().ok_or("sin stdout")?;
    let reader = std::thread::spawn(move || {
        use std::io::Read;
        let mut v = Vec::new();
        let _ = out.by_ref().take(max_out as u64).read_to_end(&mut v);
        v
    });
    let t0 = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if t0.elapsed() > timeout => {
                let _ = child.kill();
                return Err(format!(
                    "resource_constraint: superado el límite de {}s",
                    timeout.as_secs()
                ));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(e.to_string()),
        }
    }
    let v = reader
        .join()
        .map_err(|_| "error leyendo la salida".to_string())?;
    Ok(String::from_utf8_lossy(&v).into_owned())
}

/// Estadísticas de TShark (conversaciones y jerarquía de protocolos).
pub fn tshark_stats(file: &Path) -> Result<Value, String> {
    let exe = which("tshark", "REVA_TSHARK").ok_or("provider_missing: TShark no está instalado (Wireshark) — define REVA_TSHARK o añádelo al PATH")?;
    let f = file.to_string_lossy();
    let io = run(
        &exe,
        &["-r", &f, "-q", "-z", "io,phs"],
        Duration::from_secs(120),
        4 << 20,
    )?;
    let conv = run(
        &exe,
        &["-r", &f, "-q", "-z", "conv,tcp", "-z", "conv,udp"],
        Duration::from_secs(120),
        4 << 20,
    )?;
    Ok(json!({ "tool": exe.to_string_lossy(), "protocol_hierarchy": io, "conversations": conv }))
}

/// Decodificación con sigrok-cli (`-P <decoder>`).
pub fn sigrok_decode(file: &Path, decoder: &str) -> Result<Value, String> {
    let exe = which("sigrok-cli", "REVA_SIGROK").ok_or(
        "provider_missing: sigrok-cli no está instalado — define REVA_SIGROK o añádelo al PATH",
    )?;
    let f = file.to_string_lossy();
    let out = run(
        &exe,
        &["-i", &f, "-P", decoder],
        Duration::from_secs(120),
        8 << 20,
    )?;
    Ok(
        json!({ "tool": exe.to_string_lossy(), "decoder": decoder, "annotations": out.lines().take(20_000).collect::<Vec<_>>() }),
    )
}
