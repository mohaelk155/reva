//! Instalación y actualización de herramientas gestionadas en ~/.reva/tools:
//! descarga (con proxy del entorno), verificación SHA-256 cuando el origen la
//! publica, extracción segura y manifiesto.

use crate::exec;
use crate::registry::{self, Install, Tool};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .try_proxy_from_env(true)
        .timeout_connect(Duration::from_secs(30))
        .timeout_read(Duration::from_secs(120))
        .user_agent(concat!("reva/", env!("CARGO_PKG_VERSION")))
        .build()
}

/// Release más reciente de GitHub: (tag, [(nombre, url, sha256?)]).
/// (nombre, url, sha256 publicado)
pub type Asset = (String, String, Option<String>);

pub fn github_latest(repo: &str) -> Result<(String, Vec<Asset>), String> {
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let v: Value = agent()
        .get(&url)
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("GitHub ({repo}): {e}"))?
        .into_json()
        .map_err(|e| e.to_string())?;
    let tag = v["tag_name"].as_str().unwrap_or("latest").to_string();
    let assets = v["assets"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| {
                    Some((
                        x["name"].as_str()?.to_string(),
                        x["browser_download_url"].as_str()?.to_string(),
                        x["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).map(str::to_string),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    Ok((tag, assets))
}

/// Descarga a `dest` devolviendo el SHA-256.
pub fn download(url: &str, dest: &Path, max_bytes: u64) -> Result<String, String> {
    let resp = agent().get(url).call().map_err(|e| format!("descarga {url}: {e}"))?;
    let mut r = resp.into_reader().take(max_bytes);
    let mut f = std::fs::File::create(dest).map_err(|e| e.to_string())?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = r.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        let chunk = buf.get(..n).unwrap_or(&[]);
        h.update(chunk);
        f.write_all(chunk).map_err(|e| e.to_string())?;
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Extrae zip / tar.gz / tar.xz según la firma; si no es un archivo, copia.
pub fn extract(file: &Path, dest: &Path, name: &str) -> Result<(), String> {
    std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let mut head = [0u8; 6];
    {
        let mut f = std::fs::File::open(file).map_err(|e| e.to_string())?;
        let _ = f.read(&mut head);
    }
    if head.starts_with(b"PK\x03\x04") && !name.ends_with(".jar") {
        let f = std::fs::File::open(file).map_err(|e| e.to_string())?;
        let mut z = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
        for i in 0..z.len() {
            let mut e = z.by_index(i).map_err(|e| e.to_string())?;
            let Some(rel) = e.enclosed_name() else { continue };
            let out = dest.join(rel);
            if e.is_dir() {
                std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
                continue;
            }
            if let Some(p) = out.parent() {
                std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            let mut o = std::fs::File::create(&out).map_err(|e| e.to_string())?;
            std::io::copy(&mut e, &mut o).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            if let Some(m) = e.unix_mode() {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&out, std::fs::Permissions::from_mode(m & 0o777));
            }
        }
        return Ok(());
    }
    if head.starts_with(&[0x1f, 0x8b]) {
        let f = std::fs::File::open(file).map_err(|e| e.to_string())?;
        let mut a = tar::Archive::new(flate2::read::GzDecoder::new(f));
        return a.unpack(dest).map_err(|e| e.to_string());
    }
    if head.starts_with(&[0xfd, b'7', b'z', b'X', b'Z', 0]) {
        let f = std::fs::File::open(file).map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        lzma_rs::xz_decompress(&mut std::io::BufReader::new(f), &mut out).map_err(|e| e.to_string())?;
        let mut a = tar::Archive::new(std::io::Cursor::new(out));
        return a.unpack(dest).map_err(|e| e.to_string());
    }
    std::fs::copy(file, dest.join(name)).map_err(|e| e.to_string())?;
    Ok(())
}

fn arch() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else {
        "x64"
    }
}

fn write_jar_wrapper(dir: &Path, id: &str, jar: &str) -> Result<PathBuf, String> {
    let java = registry::get("java")
        .and_then(registry::locate)
        .map_or_else(|| "java".to_string(), |(p, _)| p.to_string_lossy().into_owned());
    if cfg!(windows) {
        let p = dir.join(format!("{id}.cmd"));
        std::fs::write(&p, format!("@echo off\r\n\"{java}\" -jar \"%~dp0{jar}\" %*\r\n")).map_err(|e| e.to_string())?;
        Ok(p)
    } else {
        let p = dir.join(id);
        std::fs::write(&p, format!("#!/bin/sh\nexec \"{java}\" -jar \"$(dirname \"$0\")/{jar}\" \"$@\"\n")).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755));
        }
        Ok(p)
    }
}

fn python() -> Option<PathBuf> {
    std::env::var("REVA_PYTHON")
        .ok()
        .map(PathBuf::from)
        .or_else(|| exec::which("python3"))
        .or_else(|| exec::which("python"))
        .or_else(|| exec::which("py"))
}

/// Plan de instalación sin descargar nada.
pub fn plan(t: &Tool) -> Value {
    let os = registry::os_key();
    match t.install {
        Install::GitHub(repo, assets) => {
            let pat = assets.iter().find(|(o, _)| *o == os || *o == "any").map(|x| x.1);
            json!({ "method": "github_release", "repo": repo, "asset_pattern": pat, "destination": registry::tools_dir().join(t.id).to_string_lossy(), "supported": pat.is_some() })
        }
        Install::Url(urls) => {
            let u = urls.iter().find(|(o, _)| *o == os).map(|x| x.1.replace("{arch}", arch()));
            json!({ "method": "download", "url": u, "destination": registry::tools_dir().join(t.id).to_string_lossy(), "supported": u.is_some() })
        }
        Install::Pip(p) => json!({ "method": "pip", "command": format!("python -m pip install --user {p}"), "supported": python().is_some() }),
        Install::Manual(u) => json!({ "method": "manual", "url": u, "supported": false, "hint": t.hint }),
    }
}

/// Instala (o actualiza) una herramienta gestionada.
pub fn install(id: &str, approve: bool, dry_run: bool) -> Result<Value, String> {
    let t = registry::get(id).ok_or_else(|| format!("invalid_request: herramienta desconocida: {id} (ver `reva tools list`)"))?;
    let p = plan(t);
    if dry_run {
        return Ok(json!({ "tool": id, "dry_run": true, "plan": p }));
    }
    let os = registry::os_key();
    let base = registry::tools_dir().join(t.id);
    let tmp = exec::temp_dir("dl")?;
    let result = (|| -> Result<Value, String> {
        let (version, url, name, expected): (String, String, String, Option<String>) = match t.install {
            Install::GitHub(repo, pats) => {
                let pat = pats
                    .iter()
                    .find(|(o, _)| *o == os || *o == "any")
                    .map(|x| x.1)
                    .ok_or_else(|| format!("capability_unavailable: {} no publica binarios para {os}", t.name))?;
                let re = regex::Regex::new(pat).map_err(|e| e.to_string())?;
                let (tag, assets) = github_latest(repo)?;
                let (n, u, d) = assets
                    .into_iter()
                    .find(|(n, _, _)| re.is_match(n))
                    .ok_or_else(|| format!("el release {tag} de {repo} no tiene un asset que case con {pat}"))?;
                (tag, u, n, d)
            }
            Install::Url(urls) => {
                let u = urls
                    .iter()
                    .find(|(o, _)| *o == os)
                    .map(|x| x.1.replace("{arch}", arch()))
                    .ok_or_else(|| format!("capability_unavailable: sin descarga para {os}"))?;
                let n = u.rsplit('/').next().unwrap_or("download").to_string();
                ("latest".into(), u, n, None)
            }
            Install::Pip(pkg) => {
                let py = python().ok_or("provider_missing: Python no está instalado")?;
                let o = exec::run(&py, &["-m".into(), "pip".into(), "install".into(), "--user".into(), "--upgrade".into(), pkg.into()], None, &[], Duration::from_secs(1800), 1 << 20)?;
                if o.code != Some(0) {
                    return Err(format!("pip falló: {}", o.stderr.lines().rev().take(5).collect::<Vec<_>>().join(" | ")));
                }
                return Ok(json!({ "tool": id, "method": "pip", "package": pkg, "installed": true, "located": registry::locate(t).map(|(p, _)| p.to_string_lossy().into_owned()) }));
            }
            Install::Manual(u) => {
                if !approve {
                    return Err(format!("capability_unavailable: {} requiere licencia o instalación manual: {u} — {}", t.name, t.hint));
                }
                return Ok(json!({ "tool": id, "method": "manual", "url": u, "approved": true, "next": "descarga el instalador desde la URL, instálalo y vuelve a ejecutar `reva doctor`", "hint": t.hint }));
            }
        };
        let file = tmp.join(&name);
        let sha = download(&url, &file, 4 << 30)?;
        let verified = expected.as_ref().map(|e| e.eq_ignore_ascii_case(&sha));
        if verified == Some(false) {
            return Err(format!("evidence_integrity_mismatch: SHA-256 de {name} no coincide (esperado {}, obtenido {sha})", expected.unwrap_or_default()));
        }
        let dest = base.join(version.trim_start_matches('v').replace(['/', '\\'], "_"));
        let _ = std::fs::remove_dir_all(&dest);
        extract(&file, &dest, &name)?;
        let mut exe = registry::find_in(&dest, t.executables, 4);
        if exe.is_none() && name.ends_with(".jar") {
            exe = Some(write_jar_wrapper(&dest, t.id, &name)?);
        }
        let exe = exe.ok_or_else(|| format!("instalado en {} pero no se encontró el ejecutable", dest.display()))?;
        let mut m = registry::manifest();
        m.insert(
            t.id.into(),
            json!({ "version": version, "dir": dest.to_string_lossy(), "executable": exe.to_string_lossy(), "source": url, "sha256": sha, "sha256_verified": verified, "installed_at": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) }),
        );
        registry::save_manifest(&m)?;
        Ok(json!({ "tool": id, "installed": true, "version": version, "executable": exe.to_string_lossy(), "sha256": sha, "sha256_verified": verified, "source": url }))
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    result
}

/// Desinstala una herramienta gestionada (solo lo que vive en ~/.reva/tools).
pub fn uninstall(id: &str) -> Result<Value, String> {
    let dir = registry::tools_dir().join(id);
    let mut m = registry::manifest();
    let had = m.remove(id).is_some();
    registry::save_manifest(&m)?;
    let removed = dir.is_dir() && std::fs::remove_dir_all(&dir).is_ok();
    Ok(json!({ "tool": id, "removed": removed || had }))
}
