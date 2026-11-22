#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use reva_lab::{envbuild, exposure, patch, reconstruct, theos};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn fx(p: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures").join(p)
}
fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("reva-lab-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).ok();
    d
}
#[cfg(unix)]
fn cc(src: &str, out: &Path, extra: &[&str]) -> bool {
    std::process::Command::new("cc").args(extra).arg("-o").arg(out).arg(fx(&format!("src/{src}"))).status().map(|s| s.success()).unwrap_or(false)
}

#[cfg(unix)]
#[test]
fn keygen_oracle_and_differential() {
    let d = tmp("rc");
    let (orig, kg, reb) = (d.join("crackme"), d.join("keygen"), d.join("rebuilt"));
    if !(cc("crackme.c", &orig, &["-O1"]) && cc("keygen.c", &kg, &["-O1"])) {
        return;
    }
    let inputs: Vec<String> = (0..40).map(|i| format!("usuario{i}x{}", i * 7919 % 97)).collect();
    let o = reconstruct::oracle(&[orig.to_string_lossy().into()], &[kg.to_string_lossy().into()], &inputs, "{input}\n{generated}\n", Some("ACCESO CONCEDIDO"), Duration::from_secs(10)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(o["verdict"], "generator_validated", "{o:#}");
    assert_eq!(o["accepted"], 40);
    // reconstrucción completa: compila y compara por ejecución
    let build: Vec<String> = vec!["cc".into(), "-O2".into(), "-o".into(), reb.to_string_lossy().into(), fx("src/crackme_rebuilt.c").to_string_lossy().into()];
    let cases: Vec<reconstruct::Case> = serde_json::from_str(r#"[{"stdin":"kabra\n1\n"},{"stdin":"kabra\n999\n"},{"stdin":"\n0\n"},{"stdin":"x"}]"#).unwrap_or_default();
    let r = reconstruct::differential(&[orig.to_string_lossy().into()], &[reb.to_string_lossy().into()], Some(&build), &cases, &[], Duration::from_secs(10)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(r["verdict"], "all_cases_match", "{r:#}");
    // una reconstrucción mal hecha se detecta
    let r2 = reconstruct::differential(&[orig.to_string_lossy().into()], &["/bin/echo".into(), "CLAVE INCORRECTA".into()], None, &cases, &[], Duration::from_secs(10)).unwrap_or_default();
    assert_ne!(r2["verdict"], "all_cases_match");
    let _ = std::fs::remove_dir_all(&d);
}

#[cfg(unix)]
#[test]
fn byte_compare_matching_decomp() {
    let d = tmp("bc");
    let orig = d.join("crackme");
    if !cc("crackme.c", &orig, &["-O1", "-fno-inline"]) {
        return;
    }
    let obj = d.join("re.o");
    let compile: Vec<String> = vec!["cc".into(), "-O1".into(), "-fno-inline".into(), "-c".into(), "-o".into(), obj.to_string_lossy().into(), fx("src/crackme_rebuilt.c").to_string_lossy().into()];
    let r = reconstruct::byte_compare(&orig, "keygen", &compile, &obj, None).unwrap_or_else(|e| panic!("{e}"));
    assert!(r["similarity"].as_f64().unwrap_or(0.0) >= 0.95, "{r:#}");
    let _ = std::fs::remove_dir_all(&d);
}

#[cfg(unix)]
#[test]
fn patch_x64_and_arm64() {
    let d = tmp("pt");
    let orig = d.join("crackme");
    if !cc("crackme.c", &orig, &["-O1", "-fno-inline"]) {
        return;
    }
    // keygen() → devolver siempre 0 y probar que la clave 0 entra
    let b = std::fs::read(&orig).unwrap_or_default();
    let (_, va, _) = reconstruct::function_bytes(&b, "keygen").unwrap_or_else(|e| panic!("{e}"));
    let p = patch::Patch { address: Some(format!("{va:#x}")), asm: Some("return:0".into()), ..Default::default() };
    let out = d.join("crackme.patched");
    let r = patch::apply(&orig, &[p], Some(&out), None, false).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(r["patches"][0]["new"], "31c0c3", "{r:#}");
    assert!(r["patches"][0]["after"][0].as_str().unwrap_or("").contains("xor"));
    let o = std::process::Command::new(&out).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).current_dir(&d).spawn().and_then(|mut c| {
        use std::io::Write;
        if let Some(mut i) = c.stdin.take() { let _ = i.write_all(b"cualquiera\n0\n"); }
        c.wait_with_output()
    });
    let text = o.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    assert!(text.contains("ACCESO CONCEDIDO"), "{text}");
    // bytes esperados que no coinciden → error
    let bad = patch::Patch { address: Some(format!("{va:#x}")), bytes: Some("90".into()), expect: Some("deadbeef".into()), ..Default::default() };
    assert!(patch::apply(&orig, &[bad], Some(&d.join("x")), None, false).is_err());
    // ARM64 Mach-O
    let a = patch::assemble(patch::Arch::Arm64, "return:1", 0x1000).unwrap_or_default();
    assert_eq!(patch::hexencode(&a), "200080d2c0035fd6");
    let bl = patch::assemble(patch::Arch::Arm64, "call:0x2000", 0x1000).unwrap_or_default();
    assert_eq!(patch::hexencode(&bl), "00040094");
    let app = fx("App_arm64");
    let lay = patch::layout(&std::fs::read(&app).unwrap_or_default(), None).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(lay.arch, patch::Arch::Arm64);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn theos_project() {
    let spec: theos::TweakSpec = serde_json::from_value(serde_json::json!({
        "name": "KabraHook", "filter_bundles": ["com.example.app"], "scheme": "rootless",
        "hooks": [{ "class": "LoginVC", "methods": [
            { "selector": "validateUser:password:", "types": "B32@0:8@16@24", "force_return": "YES" },
            { "selector": "viewDidLoad", "types": "v16@0:8" },
            { "selector": "frameForIndex:", "types": "{CGRect={CGPoint=dd}{CGSize=dd}}24@0:8q16" },
            { "selector": "sharedInstance", "types": "@16@0:8", "class_method": true }
        ]}]
    })).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(theos::split_types("B32@0:8@16@24"), vec!["B", "@", ":", "@", "@"]);
    let d = tmp("th");
    let v = theos::write_project(&spec, &d).unwrap_or_else(|e| panic!("{e}"));
    let t = std::fs::read_to_string(d.join("Tweak.x")).unwrap_or_default();
    assert!(t.contains("- (BOOL)validateUser:(id)arg1 password:(id)arg2 {"), "{t}");
    assert!(t.contains("return (BOOL)YES;"));
    assert!(t.contains("- (void)viewDidLoad {"));
    assert!(t.contains("- (CGRect)frameForIndex:(long long)arg1 {"), "{t}");
    assert!(t.contains("+ (id)sharedInstance {"));
    let mk = std::fs::read_to_string(d.join("Makefile")).unwrap_or_default();
    assert!(mk.contains("THEOS_PACKAGE_SCHEME = rootless"));
    assert!(std::fs::read_to_string(d.join("control")).unwrap_or_default().contains("iphoneos-arm64"));
    assert_eq!(v["files"].as_array().map(Vec::len), Some(5));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn exposure_audit() {
    let d = tmp("ex");
    std::fs::write(d.join("app.js"), "const k='AKIAABCDEFGHIJKLMNOP';fetch('http://staging.api.example.com/x');\n//# sourceMappingURL=app.js.map\n").ok();
    std::fs::write(d.join("app.js.map"), r#"{"version":3,"sources":["src/a.ts"],"sourcesContent":["export const secret = 1"]}"#).ok();
    std::fs::write(d.join(".env"), "DB_PASSWORD=hunter2\n").ok();
    std::fs::create_dir_all(d.join(".git")).ok();
    std::fs::write(d.join(".git/config"), "[remote \"origin\"]\n\turl = git@github.com:kabra/secret.git\n").ok();
    let v = exposure::audit(&d).unwrap_or_else(|e| panic!("{e}"));
    let rules = v["by_rule"].as_object().cloned().unwrap_or_default();
    for r in ["aws_access_key", "staging_host", "source_map_ref", "source_map_sources", ".env", ".git/config"] {
        assert!(rules.contains_key(r), "falta {r}: {v:#}");
    }
    assert_eq!(v["verdict"], "exposes_sensitive_material");
    assert!(!v.to_string().contains("AKIAABCDEFGHIJKLMNOP"), "el secreto debe ir recortado");
    // un APK (zip) se recorre por dentro
    let apk = exposure::audit(&fx("artifacts/demo.apk")).unwrap_or_else(|e| panic!("{e}"));
    assert!(apk["files_scanned"].as_u64().unwrap_or(0) > 1);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn web_environment_from_har() {
    let d = tmp("env");
    let v = envbuild::from_web_session(&fx("artifacts/session.har"), &d, None).unwrap_or_else(|e| panic!("{e}"));
    assert!(v["recordings"].as_u64().unwrap_or(0) > 0, "{v:#}");
    for f in ["server.py", "recordings.json", "tools.json", "Dockerfile", "agent_env.json"] {
        assert!(d.join(f).is_file(), "{f}");
    }
    // el servidor responde con lo grabado
    let py = if cfg!(unix) { ["python3", "python"].iter().find(|p| std::process::Command::new(p).arg("--version").output().is_ok()).copied() } else { None };
    if let Some(py) = py {
        let port = 18000 + (std::process::id() % 1000) as u16;
        let mut child = std::process::Command::new(py).arg(d.join("server.py")).arg(port.to_string()).stdout(std::process::Stdio::null()).spawn().unwrap_or_else(|e| panic!("{e}"));
        std::thread::sleep(Duration::from_millis(800));
        let tools = std::net::TcpStream::connect(("127.0.0.1", port)).ok().map(|mut s| {
            use std::io::{Read, Write};
            let _ = write!(s, "GET /__reva/tools HTTP/1.0\r\nHost: x\r\n\r\n");
            let mut b = String::new();
            let _ = s.read_to_string(&mut b);
            b
        });
        let _ = child.kill();
        let _ = child.wait();
        assert!(tools.unwrap_or_default().contains("200"));
    }
    // mitmproxy también
    let m = envbuild::from_web_session(&fx("artifacts/flows.mitm"), &d.join("m"), None).unwrap_or_else(|e| panic!("{e}"));
    assert!(m["tool_names"].as_array().is_some_and(|t| t.iter().any(|x| x.as_str().is_some_and(|s| s.starts_with("post_v1_login")))), "{m:#}");
    // escritorio
    let dk = envbuild::desktop(&fx("artifacts/hello_weak.elf"), &d.join("desk"), None).unwrap_or_else(|e| panic!("{e}"));
    assert!(std::fs::read_to_string(d.join("desk/Dockerfile")).unwrap_or_default().contains("xvfb"));
    assert_eq!(dk["arch"], "amd64");
    let _ = std::fs::remove_dir_all(&d);
}
