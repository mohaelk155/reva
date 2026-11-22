#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use reva_core::i18n::Lang;
use reva_mcp::server::Server;
use serde_json::{json, Value};
use std::path::PathBuf;

fn fx(n: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(n)
        .to_string_lossy()
        .into_owned()
}

fn call(s: &mut Server, name: &str, args: Value) -> Value {
    let r = reva_mcp::handle(s, &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } })).unwrap();
    r["result"].clone()
}

fn ok(s: &mut Server, name: &str, args: Value) -> Value {
    let r = call(s, name, args.clone());
    assert!(
        r["isError"].is_null(),
        "{name} {args}: {}",
        r["content"][0]["text"]
    );
    let sc = &r["structuredContent"];
    for k in [
        "evidence_id",
        "normalized_result",
        "analysis_profile",
        "coverage",
        "locations",
        "limitations",
        "relationship_coverage",
    ] {
        assert!(sc.get(k).is_some(), "{name}: falta {k}");
    }
    assert!(sc["evidence_id"].as_str().unwrap().starts_with("ev_"));
    assert!(sc["coverage"]["status"].is_string());
    assert!(r["content"][0]["text"].is_string());
    r
}

fn err_code(s: &mut Server, name: &str, args: Value) -> String {
    let r = call(s, name, args);
    assert_eq!(r["isError"], true, "{name} debería fallar");
    assert!(r["structuredContent"]["error"]["remediation"]["action"].is_string());
    r["structuredContent"]["error"]["code"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn native_tools_follow_the_contract() {
    let mut s = Server::new(Lang::Es);
    s.db = None;
    let a = ok(
        &mut s,
        "reva_open_binary",
        json!({ "path": fx("App_arm64") }),
    );
    let sid = a["structuredContent"]["normalized_result"]["session_id"]
        .as_str()
        .unwrap()
        .to_string();
    let b = ok(
        &mut s,
        "reva_open_binary",
        json!({ "path": fx("Audit_arm64") }),
    );
    let sa = b["structuredContent"]["normalized_result"]["session_id"]
        .as_str()
        .unwrap()
        .to_string();
    let c = ok(
        &mut s,
        "reva_open_binary",
        json!({ "path": fx("Audit_v2_arm64") }),
    );
    let sb = c["structuredContent"]["normalized_result"]["session_id"]
        .as_str()
        .unwrap()
        .to_string();
    let x = json!({ "session_id": sid });
    let with = |extra: Value| {
        let mut v = x.clone();
        for (k, val) in extra.as_object().unwrap() {
            v[k] = val.clone();
        }
        v
    };
    for (t, args) in [
        ("reva_binary_session", json!({})),
        ("reva_inspect_binary_layout", x.clone()),
        ("reva_list_procedures", with(json!({ "limit": 3 }))),
        ("reva_search_procedures", with(json!({ "query": "auth" }))),
        ("reva_list_strings", with(json!({ "limit": 5 }))),
        ("reva_search_strings", with(json!({ "query": "api" }))),
        ("reva_list_names", with(json!({ "limit": 5 }))),
        ("reva_inspect_sections", x.clone()),
        ("reva_inspect_imports", x.clone()),
        ("reva_analyze_function", with(json!({ "target": "_main" }))),
        (
            "reva_disassemble",
            with(json!({ "target": "_main", "limit": 10 })),
        ),
        (
            "reva_read_function_instructions",
            with(json!({ "target": "_main", "limit": 10 })),
        ),
        (
            "reva_procedure_callers",
            with(json!({ "target": "_abort" })),
        ),
        ("reva_procedure_callees", with(json!({ "target": "_main" }))),
        (
            "reva_get_call_graph",
            with(json!({ "root": "_main", "depth": 2 })),
        ),
        (
            "reva_trace_call_path",
            with(json!({ "from": "_main", "to": "-[AuthGateViewController lockOut]" })),
        ),
        ("reva_build_call_path", with(json!({ "target": "_abort" }))),
        ("reva_trace_feature", with(json!({ "query": "validate" }))),
        (
            "reva_trace_native_values",
            with(json!({ "target": "_printf", "emulate": false })),
        ),
        (
            "reva_trace_native_ui_action",
            with(json!({ "action": "lockOut" })),
        ),
        (
            "reva_inspect_analysis_view",
            with(json!({ "view": "classes" })),
        ),
        (
            "reva_inspect_analysis_view",
            with(json!({ "view": "coverage" })),
        ),
        ("reva_audit_residual_unknowns", x.clone()),
        (
            "reva_compare_functions",
            json!({ "session_a": sa, "function_a": "_xor_decrypt", "session_b": sb, "function_b": "_xor_decrypt" }),
        ),
        (
            "reva_match_native_functions",
            json!({ "session_a": sa, "session_b": sb, "limit": 5 }),
        ),
        (
            "reva_find_changed_behavior",
            json!({ "session_a": sa, "session_b": sb }),
        ),
        ("reva_capabilities", json!({})),
        ("reva_providers", json!({})),
        ("reva_guided_workflows", json!({ "goal": "firmware" })),
        (
            "reva_plan_process_capture",
            json!({ "target": "app", "platform": "windows" }),
        ),
    ] {
        ok(&mut s, t, args);
    }
    // instrucción concreta
    let f = ok(
        &mut s,
        "reva_analyze_function",
        with(json!({ "target": "_main" })),
    );
    let addr = f["structuredContent"]["normalized_result"]["address"]
        .as_str()
        .unwrap()
        .to_string();
    ok(
        &mut s,
        "reva_inspect_native_instruction",
        with(json!({ "address": addr })),
    );
    // paginación
    let p = ok(
        &mut s,
        "reva_list_procedures",
        with(json!({ "limit": 4, "offset": 0 })),
    );
    let cov = &p["structuredContent"]["coverage"];
    assert_eq!(cov["status"], "partial");
    assert_eq!(cov["next_offset"], 4);
    assert_eq!(cov["exhausted"], false);
    let last = ok(
        &mut s,
        "reva_list_procedures",
        with(json!({ "limit": 1000, "offset": 4 })),
    );
    assert_eq!(last["structuredContent"]["coverage"]["exhausted"], true);
    // detail summary → parent completo en el ledger
    let g = ok(&mut s, "reva_capabilities", json!({}));
    let parent = g["structuredContent"]["parent_evidence_id"]
        .as_str()
        .expect("summary con parent")
        .to_string();
    let bundle = ok(
        &mut s,
        "reva_get_evidence_bundle",
        json!({ "evidence_ids": [parent], "detail": "complete" }),
    );
    assert_eq!(
        bundle["structuredContent"]["normalized_result"]["evidence"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        bundle["structuredContent"]["normalized_result"]["integrity_ok"],
        true
    );
    // identidad canónica: la misma operación da el mismo id
    let i1 = ok(&mut s, "reva_list_names", with(json!({ "limit": 5 })))["structuredContent"]
        ["evidence_id"]
        .clone();
    let i2 = ok(&mut s, "reva_list_names", with(json!({ "limit": 5 })))["structuredContent"]
        ["evidence_id"]
        .clone();
    assert_eq!(i1, i2);
    // cerrar
    ok(&mut s, "reva_close_binary", json!({ "session_id": sid }));
    assert_eq!(
        err_code(&mut s, "reva_list_procedures", json!({ "session_id": sid })),
        "invalid_request"
    );
}

#[test]
fn artifact_tools_and_errors() {
    let mut s = Server::new(Lang::Es);
    s.db = None;
    let a = |p: &str| json!({ "path": fx(&format!("artifacts/{p}")) });
    for (t, args) in [
        ("reva_inspect_artifact", a("ClrLoader.dll")),
        ("reva_inspect_plist", a("RevaDemo.app/Info.plist")),
        ("reva_inspect_plist", a("RevaDemo.app")),
        (
            "reva_inspect_plist",
            a("RevaDemo.app/embedded.mobileprovision"),
        ),
        ("reva_inspect_apk_signature", a("demo.apk")),
        ("reva_analyze_android_apk", a("demo.apk")),
        (
            "reva_analyze_android_apk",
            json!({ "path": fx("artifacts/demo.apk"), "method": "Net;->post" }),
        ),
        ("reva_inspect_wasm_artifact", a("sample.wasm")),
        ("reva_inspect_model_artifact", a("tiny.gguf")),
        ("reva_inspect_model_artifact", a("tiny.safetensors")),
        ("reva_inspect_il2cpp_metadata", a("global-metadata.dat")),
        ("reva_inspect_godot_pck", a("game.pck")),
        ("reva_inspect_go_binary", a("go_hello.elf")),
        ("reva_inspect_rust_binary", a("rust_audit.elf")),
        ("reva_inspect_pe_imports", a("win_imports.exe")),
        ("reva_inspect_pe_certificates", a("win_signed.exe")),
        ("reva_inspect_lnk", a("shortcut.lnk")),
        ("reva_inspect_dwarf_units", a("hello_hardened.elf")),
        ("reva_inspect_elf_dependencies", a("hello_hardened.elf")),
        ("reva_inspect_binary_hardening", a("hello_hardened.elf")),
        ("reva_inspect_ips_crash", a("crash.ips")),
        ("reva_inspect_kernel_module", a("revatest.ko")),
        ("reva_inspect_beam", a("revatest.beam")),
        ("reva_inspect_nuget_package", a("Reva.Fixture.2.3.1.nupkg")),
        ("reva_inspect_evm_bytecode", a("token.evm")),
        ("reva_inspect_sqlite", a("app.sqlite")),
        ("reva_inspect_pyinstaller", a("pyinstaller_app.elf")),
        ("reva_inspect_deno_binary", a("deno_app.elf")),
        ("reva_inspect_flutter_apk", a("flutter_demo.apk")),
        ("reva_inspect_network_capture", a("session.har")),
        ("reva_inspect_network_capture", a("trace.strace")),
        ("reva_inspect_pcap", a("traffic.pcapng")),
        ("reva_analyze_javascript_application", a("electron_app")),
        (
            "reva_inspect_dotnet_assembly",
            json!({ "path": fx("artifacts/ClrLoader.dll"), "method": "ClrLoader::CreateAppDomain" }),
        ),
        ("reva_inspect_firmware", a("router_fw.bin")),
        (
            "reva_compare_artifacts",
            json!({ "path_a": fx("artifacts/traffic.pcap"), "path_b": fx("artifacts/traffic.pcapng") }),
        ),
    ] {
        ok(&mut s, t, args);
    }
    // sesiones de artefacto
    let o = ok(&mut s, "reva_open_binary", a("demo.apk"));
    assert_eq!(
        o["structuredContent"]["normalized_result"]["format"],
        "android_apk"
    );
    ok(&mut s, "reva_inspect_artifact", json!({}));
    assert_eq!(
        err_code(&mut s, "reva_list_procedures", json!({})),
        "capability_unavailable"
    );
    // errores tipados
    assert_eq!(
        err_code(&mut s, "reva_inspect_pe_imports", a("no-existe.exe")),
        "invalid_request"
    );
    assert_eq!(
        err_code(&mut s, "reva_inspect_model_artifact", a("sample.wasm")),
        "invalid_request"
    );
    assert_eq!(
        err_code(
            &mut s,
            "reva_providers",
            json!({ "provider": "ida", "path": fx("App_arm64") })
        ),
        "provider_missing"
    );
    let bad = std::env::temp_dir().join(format!("reva-bad-bundle-{}.json", std::process::id()));
    std::fs::write(&bad, json!({ "evidence": [{ "evidence_id": "ev_000000000000000000000000", "schema": "reva.evidence/1", "operation": "x", "normalized_result": 1, "raw_result": null, "analysis_profile": { "name": "a", "version": "1", "provider": "reva" }, "coverage": { "status": "complete", "exhausted": true }, "locations": [], "limitations": [], "relationship_coverage": { "callers": "unknown", "callees": "unknown", "references": "unknown" } }] }).to_string()).unwrap();
    assert_eq!(
        err_code(
            &mut s,
            "reva_export_evidence_bundle",
            json!({ "verify_path": bad.to_string_lossy() })
        ),
        "evidence_integrity_mismatch"
    );
    let _ = std::fs::remove_file(&bad);
}

#[test]
fn legacy_tools_keep_their_text() {
    let mut s = Server::new(Lang::Es);
    s.db = None;
    let r = call(&mut s, "reva_open", json!({ "path": fx("App_arm64") }));
    let text = r["content"][0]["text"].as_str().unwrap();
    let v: Value = serde_json::from_str(text).unwrap();
    assert_eq!(v["file"], "App_arm64");
    assert!(r["structuredContent"]["evidence_id"].is_string());
    for t in [
        "reva_info",
        "reva_functions",
        "reva_strings",
        "reva_classes",
        "reva_swift",
        "reva_audit",
    ] {
        let r = call(&mut s, t, json!({}));
        assert!(r["isError"].is_null(), "{t}");
        assert!(
            serde_json::from_str::<Value>(r["content"][0]["text"].as_str().unwrap()).is_ok(),
            "{t}: el texto sigue siendo JSON"
        );
    }
    let r = call(&mut s, "reva_function", json!({ "target": "_nope" }));
    assert_eq!(r["isError"], true);
    assert_eq!(r["content"][0]["text"], "no existe: _nope");
}

#[test]
fn prompts_and_protocol() {
    let mut s = Server::new(Lang::En);
    let init = reva_mcp::handle(
        &mut s,
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
    )
    .unwrap();
    assert!(init["result"]["capabilities"]["prompts"].is_object());
    assert!(reva_mcp::handle(
        &mut s,
        &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })
    )
    .is_none());
    let l = reva_mcp::handle(
        &mut s,
        &json!({ "jsonrpc": "2.0", "id": 2, "method": "prompts/list" }),
    )
    .unwrap();
    assert_eq!(l["result"]["prompts"].as_array().unwrap().len(), 6);
    let g = reva_mcp::handle(&mut s, &json!({ "jsonrpc": "2.0", "id": 3, "method": "prompts/get", "params": { "name": "trace_crash", "arguments": { "crash_report": "/tmp/a.ips" } } })).unwrap();
    assert!(g["result"]["messages"][0]["content"]["text"]
        .as_str()
        .unwrap()
        .contains("/tmp/a.ips"));
    let e = reva_mcp::handle(&mut s, &json!({ "jsonrpc": "2.0", "id": 4, "method": "prompts/get", "params": { "name": "trace_crash", "arguments": {} } })).unwrap();
    assert!(e["error"].is_object());
    let t = reva_mcp::handle(
        &mut s,
        &json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/list" }),
    )
    .unwrap();
    let tools = t["result"]["tools"].as_array().unwrap();
    let d = tools
        .iter()
        .find(|x| x["name"] == "reva_trace_feature")
        .unwrap();
    assert!(d["description"]
        .as_str()
        .unwrap()
        .starts_with("Traces a feature"));
    assert!(d["inputSchema"]["properties"]["detail"].is_object());
}

fn http_req(
    port: u16,
    method: &str,
    body: &str,
    headers: &[(&str, &str)],
) -> (u16, String, String) {
    use std::io::{Read, Write};
    let mut c = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    let mut h = format!("{method} /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\n", body.len());
    for (k, v) in headers {
        h.push_str(&format!("{k}: {v}\r\n"));
    }
    h.push_str("\r\n");
    c.write_all(h.as_bytes()).unwrap();
    c.write_all(body.as_bytes()).unwrap();
    let mut out = String::new();
    c.read_to_string(&mut out).unwrap();
    let code: u16 = out.split(' ').nth(1).unwrap().parse().unwrap();
    let sid = out
        .lines()
        .find_map(|l| l.strip_prefix("Mcp-Session-Id: "))
        .unwrap_or("")
        .to_string();
    let body = out.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    (code, sid, body)
}

#[test]
fn http_transport() {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    std::thread::spawn(move || {
        let _ = reva_mcp::http::serve(reva_mcp::http::Config {
            host: "127.0.0.1".into(),
            port,
            allowed_hosts: vec![],
            lang: Lang::Es,
            file: None,
            arch: None,
            token: None,
            allow_exec: false,
        });
    });
    std::thread::sleep(std::time::Duration::from_millis(300));
    let (c, sid, b) = http_req(
        port,
        "POST",
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }).to_string(),
        &[],
    );
    assert_eq!(c, 200, "{b}");
    assert!(sid.starts_with("mcp-"));
    let (c, _, _) = http_req(
        port,
        "POST",
        &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }).to_string(),
        &[("Mcp-Session-Id", &sid)],
    );
    assert_eq!(c, 202);
    let (c, _, b) = http_req(port, "POST", &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "reva_open_binary", "arguments": { "path": fx("App_arm64") } } }).to_string(), &[("Mcp-Session-Id", &sid)]);
    assert_eq!(c, 200);
    assert!(b.contains("evidence_id"));
    // otra sesión MCP no ve la sesión del primer cliente
    let (_, sid2, _) = http_req(
        port,
        "POST",
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }).to_string(),
        &[],
    );
    assert_ne!(sid, sid2);
    let (_, _, b2) = http_req(port, "POST", &json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "reva_inspect_binary_layout", "arguments": {} } }).to_string(), &[("Mcp-Session-Id", &sid2)]);
    assert!(b2.contains("isError"));
    // sin cabecera de sesión → 400; GET → 405; Host ajeno → 403
    assert_eq!(
        http_req(
            port,
            "POST",
            &json!({ "jsonrpc": "2.0", "id": 9, "method": "ping" }).to_string(),
            &[]
        )
        .0,
        400
    );
    assert_eq!(
        http_req(port, "GET", "", &[("Mcp-Session-Id", &sid)]).0,
        405
    );
    {
        use std::io::{Read, Write};
        let mut c = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.write_all(b"POST /mcp HTTP/1.1\r\nHost: evil.example:80\r\nContent-Length: 2\r\n\r\n{}")
            .unwrap();
        let mut o = String::new();
        c.read_to_string(&mut o).unwrap();
        assert!(o.starts_with("HTTP/1.1 403"));
    }
    assert_eq!(
        http_req(
            port,
            "POST",
            "{}",
            &[("Mcp-Session-Id", &sid), ("Origin", "http://evil.example")]
        )
        .0,
        403
    );
    // DELETE cierra
    assert_eq!(
        http_req(port, "DELETE", "", &[("Mcp-Session-Id", &sid)]).0,
        204
    );
    assert_eq!(
        http_req(
            port,
            "POST",
            &json!({ "jsonrpc": "2.0", "id": 4, "method": "ping" }).to_string(),
            &[("Mcp-Session-Id", &sid)]
        )
        .0,
        404
    );
    // fuera de loopback sin --allowed-hosts → error de configuración
    assert!(reva_mcp::http::validate_config(&reva_mcp::http::Config {
        host: "0.0.0.0".into(),
        port: 1,
        allowed_hosts: vec![],
        lang: Lang::Es,
        file: None,
        arch: None,
        token: None,
        allow_exec: false,
    })
    .is_err());
}
