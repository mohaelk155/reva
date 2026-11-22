#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

#[cfg(unix)]
use reva_live::process::{capture, compare_runs, RunSpec, Step};
#[cfg(unix)]
use std::time::Duration;

#[cfg(unix)]
fn crackme() -> Option<String> {
    let p = std::env::temp_dir().join("reva-test-crackme");
    let src = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/src/crackme.c");
    let ok = std::process::Command::new("cc").args(["-O1", "-o"]).arg(&p).arg(src).status().map(|s| s.success()).unwrap_or(false);
    ok.then(|| p.to_string_lossy().into_owned())
}

#[cfg(unix)]
fn run(bin: &str, key: &str, pty: bool, dir: &std::path::Path) -> serde_json::Value {
    let mut s = RunSpec::new(bin);
    s.pty = pty;
    s.cwd = Some(dir.to_path_buf());
    s.timeout = Duration::from_secs(10);
    s.steps = vec![
        Step { expect: Some("Nombre:".into()), send_line: Some("kabra".into()), ..Default::default() },
        Step { expect: Some("Clave:".into()), send_line: Some(key.into()), ..Default::default() },
    ];
    match capture(&s) {
        Ok(v) => v,
        Err(e) => panic!("{e}"),
    }
}

#[cfg(unix)]
#[test]
fn pty_interaction_exit_and_files() {
    let Some(bin) = crackme() else { return };
    let dir = std::env::temp_dir().join(format!("reva-live-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).ok();
    let a = run(&bin, "1", true, &dir);
    assert_eq!(a["exit"]["code"], 1, "{a:#}");
    assert!(a["output"].as_str().unwrap_or("").contains("CLAVE INCORRECTA"));
    assert_eq!(a["events"].as_array().map(|e| e.iter().filter(|x| x["kind"] == "expect_matched").count()), Some(2));
    let created = a["filesystem"]["created"].as_array().cloned().unwrap_or_default();
    assert!(created.iter().any(|c| c["path"].as_str().unwrap_or("").ends_with("intentos.log")), "{a:#}");
    // segunda ejecución sin PTY: el fichero ya existe → modificado
    let b = run(&bin, "2", false, &dir);
    assert_eq!(b["exit"]["code"], 1);
    assert!(b["filesystem"]["modified"].as_array().is_some_and(|m| !m.is_empty()));
    let c = compare_runs(&a, &b, &[]).unwrap_or_default();
    assert_eq!(c["verdict"], "different");
    assert_eq!(c["exit"]["equal"], true);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn timeout_kills() {
    let mut s = RunSpec::new("sleep");
    s.args = vec!["30".into()];
    s.timeout = Duration::from_millis(600);
    s.cwd = Some(std::env::temp_dir());
    s.watch = vec![std::env::temp_dir().join("reva-nonexistent-dir")];
    let v = capture(&s).unwrap_or_default();
    assert_eq!(v["exit"]["timed_out"], true, "{v:#}");
}

#[test]
fn adb_parsers() {
    let d = reva_live::adb::parse_devices("List of devices attached\nemulator-5554  device product:sdk model:Pixel_7 device:emu transport_id:1\n192.168.1.5:5555 unauthorized\n");
    assert_eq!(d[0]["model"], "Pixel_7");
    assert_eq!(d[0]["transport"], "emulator");
    assert_eq!(d[1]["state"], "unauthorized");
    let p = reva_live::adb::parse_packages("package:/data/app/~~x==/com.example.app-1/base.apk=com.example.app uid:10123\n");
    assert_eq!(p[0]["package"], "com.example.app");
    assert_eq!(p[0]["uid"], 10123);
    let g = reva_live::adb::parse_getprop("[ro.product.model]: [Pixel 7]\n[ro.debuggable]: [1]\n");
    assert_eq!(g.get("ro.debuggable").map(String::as_str), Some("1"));
    let dp = reva_live::adb::parse_dumpsys_package("Packages:\n  Package [com.x] (abc):\n    versionCode=42 minSdk=24 targetSdk=34\n    versionName=1.2.3\n    pkgFlags=[ HAS_CODE ALLOW_BACKUP DEBUGGABLE ]\n    requested permissions:\n      android.permission.INTERNET\n      android.permission.CAMERA\n    install permissions:\n      android.permission.INTERNET: granted=true\n    runtime permissions:\n      android.permission.CAMERA: granted=false\n");
    assert_eq!(dp["version_code"], "42");
    assert_eq!(dp["target_sdk"], "34");
    assert_eq!(dp["debuggable"], true);
    assert_eq!(dp["requested_permissions"].as_array().map(Vec::len), Some(2));
    assert_eq!(dp["granted_permissions"], serde_json::json!(["android.permission.INTERNET"]));
    let n = reva_live::adb::parse_proc_net("  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid\n   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000 10123\n", "tcp");
    assert_eq!(n[0]["local"], "127.0.0.1:8080");
    assert_eq!(n[0]["state"], "LISTEN");
}

#[test]
fn frida_script_generation() {
    let h = reva_live::frida::Hooks { objc: vec!["-[LoginVC validate:password:]".into()], java: vec!["com.app.Auth.check".into()], native: vec!["libc.so!open".into()], addresses: vec!["app+0x1234".into()], ..Default::default() };
    let s = reva_live::frida::script(&h);
    assert!(s.contains("\"- validate:password:\""));
    assert!(s.contains("i < 2"));
    assert!(s.contains("Java.use(\"com.app.Auth\")"));
    assert!(s.contains("resolveNative(\"libc.so!open\")"));
}

#[cfg(unix)]
#[test]
fn frida_trace_native_if_available() {
    if reva_live::frida::find_python_with_frida().is_none() {
        return;
    }
    let Some(bin) = crackme() else { return };
    let t = reva_live::frida::Target { spawn: vec![bin], stdin: Some("kabra\n7\n".into()), ..Default::default() };
    let h = reva_live::frida::Hooks { native: vec!["fopen".into(), "puts".into()], ..Default::default() };
    let v = reva_live::frida::trace(&t, &h, None, 3).unwrap_or_default();
    assert!(v["events"].as_array().is_some_and(|e| e.iter().any(|x| x["arg0_string"] == "intentos.log")), "{v:#}");
    assert!(v["process_output"].as_str().unwrap_or("").contains("CLAVE INCORRECTA"));
}

#[cfg(unix)]
#[test]
fn browser_if_available() {
    if reva_live::browser::find_chrome().is_none() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("reva-site-{}", std::process::id()));
    std::fs::create_dir_all(&dir).ok();
    std::fs::write(dir.join("index.html"), "<html><head><title>Hola</title></head><body><h1>Login</h1><form action='/l' method='post'><input name='u'><input type='password' name='p'></form><script>localStorage.setItem('token','x');console.log('listo')</script></body></html>").ok();
    let url = format!("file://{}/index.html", dir.display());
    let mut s = reva_live::browser::BrowseSpec::new(&url);
    s.timeout = std::time::Duration::from_secs(30);
    s.steps = serde_json::from_str(r#"[{"fill":"input[name=u]","text":"kabra"},{"eval":"document.querySelector('input[name=u]').value"}]"#).unwrap_or_default();
    let v = reva_live::browser::browse(&s).unwrap_or_default();
    assert_eq!(v["page"]["title"], "Hola", "{v:#}");
    assert_eq!(v["page"]["forms"][0]["method"], "post");
    assert_eq!(v["steps"][1]["eval"], "kabra");
    assert!(v["page"]["local_storage_keys"].as_array().is_some_and(|k| k.iter().any(|x| x == "token")));
    assert!(v["console"].as_array().is_some_and(|c| c.iter().any(|x| x["text"] == "listo")));
    let _ = std::fs::remove_dir_all(&dir);
}
