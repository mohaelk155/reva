//! Ejecución acotada de herramientas externas.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub struct Output {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub seconds: f32,
    pub timed_out: bool,
}

pub fn run(
    exe: &Path,
    args: &[String],
    cwd: Option<&Path>,
    env: &[(String, String)],
    timeout: Duration,
    max_out: usize,
) -> Result<Output, String> {
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(c) = cwd {
        cmd.current_dir(c);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("no se pudo ejecutar {}: {e}", exe.display()))?;
    let mut o = child.stdout.take().ok_or("sin stdout")?;
    let mut e = child.stderr.take().ok_or("sin stderr")?;
    let mo = max_out as u64;
    let ro = std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = o.by_ref().take(mo).read_to_end(&mut v);
        // vaciar el resto para que el proceso no se bloquee
        let _ = std::io::copy(&mut o, &mut std::io::sink());
        v
    });
    let re = std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = e.by_ref().take(1 << 20).read_to_end(&mut v);
        let _ = std::io::copy(&mut e, &mut std::io::sink());
        v
    });
    let t0 = Instant::now();
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if t0.elapsed() > timeout => {
                let _ = child.kill();
                timed_out = true;
                break child.wait().ok();
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(30)),
            Err(e) => return Err(e.to_string()),
        }
    };
    Ok(Output {
        code: status.and_then(|s| s.code()),
        stdout: String::from_utf8_lossy(&ro.join().unwrap_or_default()).into_owned(),
        stderr: String::from_utf8_lossy(&re.join().unwrap_or_default()).into_owned(),
        seconds: t0.elapsed().as_secs_f32(),
        timed_out,
    })
}

/// Busca un ejecutable en el PATH (con extensiones de Windows).
pub fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let exts: &[&str] = if cfg!(windows) {
        &["", ".exe", ".bat", ".cmd"]
    } else {
        &[""]
    };
    std::env::split_paths(&path)
        .flat_map(|d| exts.iter().map(move |x| d.join(format!("{name}{x}"))))
        .find(|p| p.is_file())
}

/// Directorio temporal único.
pub fn temp_dir(tag: &str) -> Result<PathBuf, String> {
    let d = std::env::temp_dir().join(format!(
        "reva-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    Ok(d)
}
