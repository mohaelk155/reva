#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use reva_core::i18n::Lang;
use reva_mcp::server::Server;
use serde_json::{json, Value};
use std::path::PathBuf;

fn fx(n: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures").join(n).to_string_lossy().into_owned()
}
fn call(s: &mut Server, name: &str, args: Value) -> Value {
    reva_mcp::handle(s, &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } })).unwrap()["result"].clone()
}
fn ok(s: &mut Server, name: &str, args: Value) -> Value {
    let r = call(s, name, args.clone());
    assert!(r["isError"].is_null(), "{name} {args}: {}", r["content"][0]["text"]);
    let sc = &r["structuredContent"];
    assert!(sc["evidence_id"].as_str().unwrap().starts_with("ev_"));
    assert!(sc["coverage"]["status"].is_string());
    sc["normalized_result"].clone()
}
fn tmp(t: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("reva-mcp-{t}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

const NEW: &[&str] = &[
    "reva_capture_process", "reva_compare_process_runs", "reva_analyze_website_live", "reva_android_device", "reva_frida_trace", "reva_doctor",
    "reva_manage_tools", "reva_update", "reva_external_analyze", "reva_external_bridge", "reva_toolbox", "reva_extract_godot_pck", "reva_patch_binary",
    "reva_verify_reconstruction", "reva_generate_theos_tweak", "reva_audit_release_exposure", "reva_build_environment",
    "reva_inspect_linux_crash", "reva_inspect_dos_executable", "reva_inspect_ipa", "reva_inspect_deb_package", "reva_inspect_mitmproxy_flows", "reva_inspect_jeb_project",
];

#[test]
fn catalog_and_schema_profiles() {
    let s = Server::new(Lang::Es);
    let tl = s.tools_list();
    let names: Vec<&str> = tl.as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    for n in NEW {
        assert!(names.contains(n), "falta {n}");
    }
    let total = names.len();
    assert!(total >= 105, "{total}");
    let mut dedup = names.clone();
    dedup.sort();
    dedup.dedup();
    assert_eq!(dedup.len(), total, "nombres duplicados");
    // perfil compacto de salida (≤ 4096 bytes por herramienta)
    let schema = reva_mcp::server::output_schema("compact").unwrap();
    assert!(schema.to_string().len() <= 4096);
    assert!(reva_mcp::server::output_schema("off").is_none());
    // las respuestas de error también encajan (sin campos obligatorios)
    assert!(schema.get("required").is_none());
}

#[test]
fn new_artifact_inspectors() {
    let mut s = Server::new(Lang::Es);
    let c = ok(&mut s, "reva_inspect_linux_crash", json!({ "path": fx("artifacts/crash/segv.core") }));
    assert_eq!(c["kind"], "linux_core");
    let a = ok(&mut s, "reva_inspect_linux_crash", json!({ "path": fx("artifacts/crash/_usr_bin_demo.0.crash") }));
    assert_eq!(a["kind"], "apport_crash");
    assert_eq!(ok(&mut s, "reva_inspect_dos_executable", json!({ "path": fx("artifacts/dos/hola.exe") }))["kind"], "dos_mz");
    assert_eq!(ok(&mut s, "reva_inspect_ipa", json!({ "path": fx("artifacts/RevaDemo.ipa") }))["kind"], "ipa");
    let d = ok(&mut s, "reva_inspect_deb_package", json!({ "path": fx("artifacts/kabratweak_1.0.2_iphoneos-arm64.deb"), "detail": "complete" }));
    assert!(d.to_string().contains("applicationDidFinishLaunching"));
    assert_eq!(ok(&mut s, "reva_inspect_mitmproxy_flows", json!({ "path": fx("artifacts/flows.mitm") }))["kind"], "mitmproxy");
    assert_eq!(ok(&mut s, "reva_inspect_jeb_project", json!({ "path": fx("artifacts/crash/demo.jdb2") }))["kind"], "jeb_project");
    // también por detección automática y como sesión de artefacto
    let o = ok(&mut s, "reva_open_binary", json!({ "path": fx("artifacts/crash/segv.core") }));
    assert_eq!(o["format"], "linux_core");
    let out = tmp("pck");
    let g = ok(&mut s, "reva_extract_godot_pck", json!({ "path": fx("artifacts/game.pck"), "out": out.to_string_lossy() }));
    assert!(g["extracted"].as_u64().unwrap() >= 1);
}

#[cfg(unix)]
#[test]
fn process_capture_compare_and_exec_gate() {
    let mut s = Server::new(Lang::Es);
    let a = ok(&mut s, "reva_capture_process", json!({ "program": "/bin/sh", "args": ["-c", "echo hola > f.txt; echo listo; exit 3"], "save_as": "a" }));
    assert_eq!(a["exit"]["code"], 3);
    assert!(a["output"].as_str().unwrap().contains("listo"));
    assert!(a["filesystem"]["created"][0]["path"].as_str().unwrap().ends_with("f.txt"));
    ok(&mut s, "reva_capture_process", json!({ "program": "/bin/sh", "args": ["-c", "echo adios; exit 3"], "save_as": "b", "pty": false }));
    let c = ok(&mut s, "reva_compare_process_runs", json!({ "a": "a", "b": "b" }));
    assert_eq!(c["verdict"], "different");
    assert_eq!(c["exit"]["equal"], true);
    // el transporte HTTP sin --allow-exec no ejecuta programas
    s.allow_exec = false;
    let r = call(&mut s, "reva_capture_process", json!({ "program": "/bin/true" }));
    assert_eq!(r["isError"], true);
    assert_eq!(r["structuredContent"]["error"]["code"], "capability_unavailable");
    // pero la lista de herramientas (solo lectura) sí funciona
    ok(&mut s, "reva_manage_tools", json!({ "action": "list" }));
    ok(&mut s, "reva_doctor", json!({}));
}

#[test]
fn patch_theos_exposure_environment() {
    let mut s = Server::new(Lang::Es);
    let d = tmp("lab");
    let bin = d.join("crackme");
    let built = cfg!(unix) && std::process::Command::new("cc").args(["-O1", "-fno-inline", "-o"]).arg(&bin).arg(fx("src/crackme.c")).status().map(|x| x.success()).unwrap_or(false);
    if built {
        let o = ok(&mut s, "reva_open_binary", json!({ "path": bin.to_string_lossy() }));
        assert_eq!(o["format"], "native");
        let p = ok(&mut s, "reva_patch_binary", json!({ "path": bin.to_string_lossy(), "patches": [{ "offset": 0, "bytes": "7f454c46", "expect": "7f454c46" }] }));
        assert!(p["output"].as_str().unwrap().ends_with(".patched"));
        let v = ok(&mut s, "reva_verify_reconstruction", json!({ "mode": "differential", "original": [bin.to_string_lossy()], "candidate": [p["output"]], "cases": [{ "stdin": "a\n1\n" }] }));
        assert_eq!(v["verdict"], "all_cases_match");
    }
    // Theos a partir de una clase ObjC del fixture
    ok(&mut s, "reva_open_binary", json!({ "path": fx("App_arm64") }));
    let out = d.join("tweak");
    let t = ok(&mut s, "reva_generate_theos_tweak", json!({ "class": "AuthGateViewController", "out_dir": out.to_string_lossy(), "filter_bundles": ["com.reva.app"] }));
    assert!(!t["hooks"][0]["methods"].as_array().unwrap().is_empty(), "{t:#}");
    let x = std::fs::read_to_string(out.join("Tweak.x")).unwrap();
    assert!(x.contains("%hook AuthGateViewController"), "{x}");
    // exposición
    let e = ok(&mut s, "reva_audit_release_exposure", json!({ "path": fx("artifacts/electron_app") }));
    assert!(e["files_scanned"].as_u64().unwrap() > 0);
    // entorno web
    let env = ok(&mut s, "reva_build_environment", json!({ "kind": "web", "path": fx("artifacts/session.har"), "out_dir": d.join("env").to_string_lossy() }));
    assert!(env["recordings"].as_u64().unwrap() > 0);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn bridge_reva_to_reva_over_http_with_token() {
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    std::thread::spawn(move || {
        let mut cfg = reva_mcp::http::Config::new("127.0.0.1", port, Lang::Es);
        cfg.token = Some("secreto-de-prueba".into());
        let _ = reva_mcp::http::serve(cfg);
    });
    std::thread::sleep(std::time::Duration::from_millis(400));
    let url = format!("http://127.0.0.1:{port}/mcp");
    let mut s = Server::new(Lang::Es);
    // sin token: 401
    let r = call(&mut s, "reva_external_bridge", json!({ "bridge": url }));
    assert_eq!(r["isError"], true, "{r}");
    assert!(r["content"][0]["text"].as_str().unwrap().contains("401"));
    // con token (REVA_<NOMBRE>_MCP_TOKEN)
    std::env::set_var("REVA_MCP_BRIDGES", format!("otro={url}"));
    std::env::set_var("REVA_OTRO_MCP_TOKEN", "secreto-de-prueba");
    let l = ok(&mut s, "reva_external_bridge", json!({ "bridge": "otro", "detail": "complete" }));
    assert!(l["tools"].as_array().map_or(0, Vec::len) > 100, "{l:#}");
    assert_eq!(l["server"]["name"], "reva");
    let c = ok(&mut s, "reva_external_bridge", json!({ "bridge": "otro", "tool": "reva_inspect_dos_executable", "arguments": { "path": fx("artifacts/dos/hola.com") } }));
    assert_eq!(c["result"]["structuredContent"]["normalized_result"]["kind"], "dos_mz");
    // la ejecución está desactivada por defecto en HTTP
    let x = ok(&mut s, "reva_external_bridge", json!({ "bridge": "otro", "tool": "reva_capture_process", "arguments": { "program": "/bin/true" } }));
    assert_eq!(x["result"]["isError"], true);
}
