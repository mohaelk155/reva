//! Dispositivos Android por adb: dispositivos conectados, propiedades y
//! estado de seguridad, paquetes, detalle de un paquete, extracción del APK,
//! procesos, conexiones y logcat. Solo lectura salvo `pull`.

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub fn find_adb() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("REVA_ADB") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    let exe = if cfg!(windows) { "adb.exe" } else { "adb" };
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    for v in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Ok(h) = std::env::var(v) {
            dirs.push(PathBuf::from(h).join("platform-tools"));
        }
    }
    if let Ok(la) = std::env::var("LOCALAPPDATA") {
        dirs.push(PathBuf::from(la).join(r"Android\Sdk\platform-tools"));
    }
    if let Ok(h) = std::env::var("HOME") {
        dirs.push(PathBuf::from(&h).join("Library/Android/sdk/platform-tools"));
        dirs.push(PathBuf::from(&h).join("Android/Sdk/platform-tools"));
    }
    dirs.into_iter().map(|d| d.join(exe)).find(|p| p.is_file())
}

fn adb() -> Result<PathBuf, String> {
    find_adb().ok_or_else(|| "provider_missing: adb no está instalado (Android platform-tools) — define REVA_ADB o añádelo al PATH".to_string())
}

fn run(serial: Option<&str>, args: &[&str], timeout: Duration) -> Result<String, String> {
    let exe = adb()?;
    let mut a: Vec<&str> = Vec::new();
    if let Some(s) = serial {
        a.push("-s");
        a.push(s);
    }
    a.extend_from_slice(args);
    let mut child = Command::new(&exe)
        .args(&a)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("no se pudo ejecutar adb: {e}"))?;
    let mut out = child.stdout.take().ok_or("sin stdout")?;
    let mut err = child.stderr.take().ok_or("sin stderr")?;
    let ro = std::thread::spawn(move || {
        use std::io::Read;
        let mut v = Vec::new();
        let _ = out.by_ref().take(32 << 20).read_to_end(&mut v);
        v
    });
    let re = std::thread::spawn(move || {
        use std::io::Read;
        let mut v = Vec::new();
        let _ = err.by_ref().take(1 << 20).read_to_end(&mut v);
        v
    });
    let t0 = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if t0.elapsed() > timeout => {
                let _ = child.kill();
                return Err(format!("resource_constraint: adb superó {}s", timeout.as_secs()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(30)),
            Err(e) => return Err(e.to_string()),
        }
    };
    let o = String::from_utf8_lossy(&ro.join().unwrap_or_default()).into_owned();
    let e = String::from_utf8_lossy(&re.join().unwrap_or_default()).into_owned();
    if !status.success() && o.trim().is_empty() {
        return Err(format!("adb: {}", e.trim()));
    }
    Ok(o.replace("\r\n", "\n"))
}

fn shell(serial: Option<&str>, cmd: &str) -> Result<String, String> {
    run(serial, &["shell", cmd], Duration::from_secs(60))
}

/// `adb devices -l`
pub fn parse_devices(t: &str) -> Value {
    let mut v = Vec::new();
    for l in t.lines().skip_while(|l| !l.starts_with("List of devices")).skip(1) {
        let mut it = l.split_whitespace();
        let (Some(serial), Some(state)) = (it.next(), it.next()) else {
            continue;
        };
        let mut d = json!({ "serial": serial, "state": state });
        for kv in it {
            if let Some((k, val)) = kv.split_once(':') {
                d[k] = json!(val);
            }
        }
        d["transport"] = json!(if serial.contains(':') { "tcp" } else if serial.starts_with("emulator-") { "emulator" } else { "usb" });
        v.push(d);
    }
    json!(v)
}

/// `getprop` → mapa.
pub fn parse_getprop(t: &str) -> BTreeMap<String, String> {
    t.lines()
        .filter_map(|l| {
            let (k, v) = l.split_once("]: [")?;
            Some((k.trim_start_matches('[').to_string(), v.trim_end_matches(']').to_string()))
        })
        .collect()
}

/// `pm list packages -f -U [-3]`
pub fn parse_packages(t: &str) -> Value {
    let mut v = Vec::new();
    for l in t.lines() {
        let Some(rest) = l.strip_prefix("package:") else {
            continue;
        };
        let (main, uid) = match rest.rsplit_once(" uid:") {
            Some((m, u)) => (m, u.trim().parse::<u64>().ok()),
            None => (rest, None),
        };
        let (path, name) = match main.rsplit_once(".apk=") {
            Some((p, n)) => (Some(format!("{p}.apk")), n.to_string()),
            None => (None, main.to_string()),
        };
        v.push(json!({ "package": name, "apk": path, "uid": uid }));
    }
    json!(v)
}

/// `dumpsys package <pkg>`: versión, SDKs, permisos, flags, fechas.
pub fn parse_dumpsys_package(t: &str) -> Value {
    let mut out = json!({});
    let field = |k: &str| -> Option<String> {
        t.lines().find_map(|l| {
            let l = l.trim();
            l.strip_prefix(k).map(|v| v.split_whitespace().next().unwrap_or("").to_string())
        })
    };
    for (k, key) in [
        ("versionName=", "version_name"),
        ("versionCode=", "version_code"),
        ("minSdk=", "min_sdk"),
        ("targetSdk=", "target_sdk"),
        ("firstInstallTime=", "first_install"),
        ("lastUpdateTime=", "last_update"),
        ("installerPackageName=", "installer"),
        ("codePath=", "code_path"),
        ("dataDir=", "data_dir"),
        ("primaryCpuAbi=", "abi"),
    ] {
        if let Some(v) = field(k) {
            out[key] = json!(v);
        }
    }
    // versionCode=12 minSdk=21 targetSdk=33 vienen en la misma línea
    for l in t.lines() {
        for tok in l.split_whitespace() {
            for (k, key) in [("minSdk=", "min_sdk"), ("targetSdk=", "target_sdk"), ("versionCode=", "version_code")] {
                if let Some(v) = tok.strip_prefix(k) {
                    out[key] = json!(v);
                }
            }
        }
    }
    let mut flags = Vec::new();
    for l in t.lines() {
        let l = l.trim();
        if let Some(f) = l.strip_prefix("pkgFlags=[").or_else(|| l.strip_prefix("flags=[ ")) {
            flags.extend(f.trim_end_matches(']').split_whitespace().map(str::to_string));
        }
    }
    flags.sort();
    flags.dedup();
    out["debuggable"] = json!(flags.iter().any(|f| f == "DEBUGGABLE"));
    out["allow_backup"] = json!(flags.iter().any(|f| f == "ALLOW_BACKUP"));
    out["flags"] = json!(flags);
    let mut granted = Vec::new();
    let mut requested = Vec::new();
    let mut section = "";
    for l in t.lines() {
        let tl = l.trim();
        if tl.starts_with("requested permissions:") {
            section = "req";
            continue;
        }
        if tl.starts_with("install permissions:") || tl.starts_with("runtime permissions:") {
            section = "grant";
            continue;
        }
        if tl.ends_with(':') && !tl.contains("granted=") {
            section = "";
            continue;
        }
        match section {
            "req" if tl.contains('.') && !tl.contains(' ') => requested.push(tl.to_string()),
            "grant" => {
                if let Some((p, rest)) = tl.split_once(": granted=") {
                    if rest.starts_with("true") {
                        granted.push(p.to_string());
                    }
                }
            }
            _ => {}
        }
    }
    requested.sort();
    requested.dedup();
    granted.sort();
    granted.dedup();
    out["requested_permissions"] = json!(requested);
    out["granted_permissions"] = json!(granted);
    out
}

pub fn devices() -> Result<Value, String> {
    let t = run(None, &["devices", "-l"], Duration::from_secs(15))?;
    Ok(parse_devices(&t))
}

/// Propiedades y estado de seguridad del dispositivo.
pub fn device_info(serial: Option<&str>) -> Result<Value, String> {
    let props = parse_getprop(&shell(serial, "getprop")?);
    let g = |k: &str| props.get(k).cloned();
    let id = shell(serial, "id").unwrap_or_default();
    let selinux = shell(serial, "getenforce").unwrap_or_default();
    let su = shell(serial, "command -v su || which su").unwrap_or_default();
    Ok(json!({
        "model": g("ro.product.model"), "manufacturer": g("ro.product.manufacturer"), "device": g("ro.product.device"),
        "android": g("ro.build.version.release"), "sdk": g("ro.build.version.sdk"), "security_patch": g("ro.build.version.security_patch"),
        "fingerprint": g("ro.build.fingerprint"), "abis": g("ro.product.cpu.abilist"), "build_type": g("ro.build.type"), "build_tags": g("ro.build.tags"),
        "security": {
            "ro.debuggable": g("ro.debuggable"), "ro.secure": g("ro.secure"), "adb_root": id.contains("uid=0"),
            "su_binary": su.trim().lines().next().filter(|s| !s.is_empty()), "selinux": selinux.trim(),
            "verified_boot": g("ro.boot.verifiedbootstate"), "bootloader_locked": g("ro.boot.flash.locked"),
            "emulator": g("ro.kernel.qemu").as_deref() == Some("1") || g("ro.hardware").is_some_and(|h| h.contains("goldfish") || h.contains("ranchu")),
        },
        "properties": props.len(),
    }))
}

pub fn packages(serial: Option<&str>, third_party: bool, filter: Option<&str>) -> Result<Value, String> {
    let cmd = if third_party { "pm list packages -f -U -3" } else { "pm list packages -f -U" };
    let mut v = parse_packages(&shell(serial, cmd)?);
    if let (Some(f), Some(a)) = (filter, v.as_array_mut()) {
        let f = f.to_lowercase();
        a.retain(|p| p["package"].as_str().is_some_and(|n| n.to_lowercase().contains(&f)));
    }
    Ok(v)
}

/// Detalle de un paquete y, con `pull_to`, extracción de sus APK.
pub fn package(serial: Option<&str>, name: &str, pull_to: Option<&Path>) -> Result<Value, String> {
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_') {
        return Err("invalid_request: nombre de paquete inválido".into());
    }
    let mut d = parse_dumpsys_package(&shell(serial, &format!("dumpsys package {name}"))?);
    let paths: Vec<String> = shell(serial, &format!("pm path {name}"))?
        .lines()
        .filter_map(|l| l.strip_prefix("package:").map(|s| s.trim().to_string()))
        .collect();
    if paths.is_empty() {
        return Err(format!("invalid_request: el paquete {name} no está instalado"));
    }
    d["package"] = json!(name);
    d["apks"] = json!(paths);
    let pid = shell(serial, &format!("pidof {name}")).unwrap_or_default();
    d["running_pid"] = json!(pid.split_whitespace().next());
    if let Some(dir) = pull_to {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let mut pulled = Vec::new();
        for p in &paths {
            let file = p.rsplit('/').next().unwrap_or("base.apk");
            let local = dir.join(format!("{name}__{file}"));
            let l = local.to_string_lossy().into_owned();
            run(serial, &["pull", p, &l], Duration::from_secs(600))?;
            pulled.push(json!({ "remote": p, "local": l, "bytes": std::fs::metadata(&local).map(|m| m.len()).ok() }));
        }
        d["pulled"] = json!(pulled);
    }
    Ok(d)
}

pub fn processes(serial: Option<&str>) -> Result<Value, String> {
    let t = shell(serial, "ps -A -o PID,PPID,USER,NAME 2>/dev/null || ps")?;
    let mut v = Vec::new();
    for l in t.lines().skip(1) {
        let c: Vec<&str> = l.split_whitespace().collect();
        if c.len() >= 4 {
            v.push(json!({ "pid": c[0], "ppid": c[1], "user": c[2], "name": c[3..].join(" ") }));
        }
    }
    Ok(json!(v))
}

/// /proc/net/tcp(6): conexiones en hex → texto.
pub fn parse_proc_net(t: &str, proto: &str) -> Vec<Value> {
    fn addr(h: &str) -> String {
        let (ip, port) = h.split_once(':').unwrap_or((h, "0"));
        let port = u16::from_str_radix(port, 16).unwrap_or(0);
        if ip.len() == 8 {
            let n = u32::from_str_radix(ip, 16).unwrap_or(0).to_le_bytes();
            format!("{}.{}.{}.{}:{port}", n[0], n[1], n[2], n[3])
        } else {
            format!("[{ip}]:{port}")
        }
    }
    const ST: [&str; 12] = ["?", "ESTABLISHED", "SYN_SENT", "SYN_RECV", "FIN_WAIT1", "FIN_WAIT2", "TIME_WAIT", "CLOSE", "CLOSE_WAIT", "LAST_ACK", "LISTEN", "CLOSING"];
    t.lines()
        .skip(1)
        .filter_map(|l| {
            let c: Vec<&str> = l.split_whitespace().collect();
            let st = usize::from_str_radix(c.get(3)?, 16).ok()?;
            Some(json!({ "proto": proto, "local": addr(c.get(1)?), "remote": addr(c.get(2)?), "state": ST.get(st).copied().unwrap_or("?"), "uid": c.get(7) }))
        })
        .collect()
}

pub fn connections(serial: Option<&str>) -> Result<Value, String> {
    let mut v = Vec::new();
    for (f, p) in [("/proc/net/tcp", "tcp"), ("/proc/net/tcp6", "tcp6"), ("/proc/net/udp", "udp")] {
        if let Ok(t) = shell(serial, &format!("cat {f}")) {
            v.extend(parse_proc_net(&t, p));
        }
    }
    Ok(json!(v))
}

pub fn logcat(serial: Option<&str>, lines: usize, package: Option<&str>) -> Result<Value, String> {
    let n = lines.clamp(1, 20_000).to_string();
    let mut args = vec!["logcat", "-d", "-v", "threadtime", "-t", &n];
    let pid;
    if let Some(p) = package {
        pid = shell(serial, &format!("pidof {p}")).unwrap_or_default().trim().to_string();
        if !pid.is_empty() {
            args.push("--pid");
            args.push(&pid);
        }
    }
    let t = run(serial, &args, Duration::from_secs(60))?;
    Ok(json!({ "lines": t.lines().map(str::to_string).collect::<Vec<_>>() }))
}
