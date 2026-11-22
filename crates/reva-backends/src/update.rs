//! `reva update`: actualiza Reva (desde el repositorio de código si se
//! ejecuta desde una copia de trabajo, o desde REVA_UPDATE_URL) y las
//! herramientas gestionadas en ~/.reva/tools.

use crate::{exec, install, registry};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Raíz del código fuente de Reva (REVA_SOURCE o subiendo desde el ejecutable).
pub fn source_root() -> Option<PathBuf> {
    if let Ok(s) = std::env::var("REVA_SOURCE") {
        return Some(PathBuf::from(s));
    }
    let exe = std::env::current_exe().ok()?;
    exe.ancestors().find(|d| {
        std::fs::read_to_string(d.join("Cargo.toml")).is_ok_and(|t| t.contains("crates/reva-cli"))
    }).map(Path::to_path_buf)
}

fn self_update(check_only: bool) -> Value {
    if let Some(root) = source_root() {
        let git = exec::which("git");
        let has_git = root.join(".git").exists();
        if !has_git || git.is_none() {
            return json!({ "method": "source", "root": root.to_string_lossy(), "updated": false, "reason": "la copia no es un repositorio git (o falta git): copia la nueva versión encima y ejecuta scripts/build-windows.cmd o scripts/build-linux.sh" });
        }
        let git = git.unwrap_or_default();
        let fetch = exec::run(&git, &["fetch".into(), "--quiet".into()], Some(&root), &[], Duration::from_secs(120), 1 << 20);
        let status = exec::run(&git, &["status".into(), "-sb".into()], Some(&root), &[], Duration::from_secs(30), 1 << 20).map(|o| o.stdout).unwrap_or_default();
        let behind = status.lines().next().is_some_and(|l| l.contains("behind"));
        if check_only || !behind {
            return json!({ "method": "git", "root": root.to_string_lossy(), "fetch_ok": fetch.map(|o| o.code == Some(0)).unwrap_or(false), "update_available": behind, "status": status.lines().next(), "updated": false });
        }
        let pull = exec::run(&git, &["pull".into(), "--ff-only".into()], Some(&root), &[], Duration::from_secs(300), 1 << 20);
        let cargo = exec::which("cargo");
        let build = cargo.and_then(|c| exec::run(&c, &["build".into(), "--release".into(), "-p".into(), "reva-cli".into()], Some(&root), &[], Duration::from_secs(3600), 1 << 20).ok());
        return json!({ "method": "git", "root": root.to_string_lossy(), "pull_ok": pull.as_ref().map(|o| o.code == Some(0)).unwrap_or(false),
            "build_ok": build.as_ref().map(|o| o.code == Some(0)), "updated": pull.map(|o| o.code == Some(0)).unwrap_or(false),
            "note": if build.is_none() { "sin cargo: recompila con scripts/build-windows.cmd" } else { "binario recompilado en target/release" } });
    }
    let Ok(url) = std::env::var("REVA_UPDATE_URL") else {
        return json!({ "method": "none", "updated": false, "reason": "define REVA_UPDATE_URL (manifiesto JSON de releases) o ejecuta Reva desde su repositorio" });
    };
    let key = format!("{}-{}", registry::os_key(), std::env::consts::ARCH);
    let r = (|| -> Result<Value, String> {
        let v: Value = ureq::AgentBuilder::new().try_proxy_from_env(true).build().get(&url).call().map_err(|e| e.to_string())?.into_json().map_err(|e| e.to_string())?;
        let latest = v["version"].as_str().unwrap_or("").to_string();
        let current = env!("CARGO_PKG_VERSION");
        let asset = v["assets"][&key].clone();
        if latest.is_empty() || latest == current || check_only {
            return Ok(json!({ "method": "manifest", "current": current, "latest": latest, "update_available": !latest.is_empty() && latest != current, "updated": false }));
        }
        let dl = asset["url"].as_str().ok_or(format!("el manifiesto no tiene binario para {key}"))?;
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let tmp = exe.with_extension("download");
        let sha = install::download(dl, &tmp, 1 << 30)?;
        if let Some(exp) = asset["sha256"].as_str() {
            if !exp.eq_ignore_ascii_case(&sha) {
                let _ = std::fs::remove_file(&tmp);
                return Err(format!("evidence_integrity_mismatch: SHA-256 {sha} ≠ {exp}"));
            }
        }
        let old = exe.with_extension("old");
        let _ = std::fs::remove_file(&old);
        std::fs::rename(&exe, &old).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &exe).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755));
        }
        Ok(json!({ "method": "manifest", "current": current, "latest": latest, "updated": true, "sha256": sha }))
    })();
    r.unwrap_or_else(|e| json!({ "method": "manifest", "updated": false, "error": e }))
}

/// Actualiza Reva y, con `tools`, las herramientas gestionadas.
pub fn update(check_only: bool, tools: bool) -> Value {
    let mut out = json!({ "reva": self_update(check_only) });
    if tools {
        let m = registry::manifest();
        let mut v = Vec::new();
        for (id, info) in &m {
            let Some(t) = registry::get(id) else { continue };
            let installed = info["version"].as_str().unwrap_or("").to_string();
            let latest = match t.install {
                registry::Install::GitHub(repo, _) => install::github_latest(repo).map(|x| x.0).ok(),
                _ => None,
            };
            let newer = latest.as_ref().is_some_and(|l| *l != installed);
            let mut e = json!({ "tool": id, "installed": installed, "latest": latest, "update_available": newer });
            if newer && !check_only {
                e["result"] = install::install(id, false, false).unwrap_or_else(|err| json!({ "error": err }));
            }
            v.push(e);
        }
        out["tools"] = json!(v);
    }
    out
}
