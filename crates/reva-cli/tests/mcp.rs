//! El servidor MCP responde al protocolo y sus herramientas funcionan.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::expect_used
)]

use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn mcp_server_speaks_the_protocol() {
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/Audit_arm64");
    let mut child = Command::new(env!("CARGO_BIN_EXE_reva"))
        .args(["mcp", fixture])
        .env("REVA_DB", "off")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let msgs = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"reva_emulate","arguments":{"target":"0x10000464c","call_site":true}}}"#,
        r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"reva_function","arguments":{"target":"no_existe"}}}"#,
        r#"{"jsonrpc":"2.0","id":5,"method":"nada"}"#,
    ];
    {
        let mut stdin = child.stdin.take().unwrap();
        for m in msgs {
            writeln!(stdin, "{m}").unwrap();
        }
    }
    let out = child.wait_with_output().unwrap();
    let lines: Vec<serde_json::Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 5, "la notificación no tiene respuesta");
    assert_eq!(lines[0]["result"]["serverInfo"]["name"], "reva");
    assert!(lines[1]["result"]["tools"].as_array().unwrap().len() >= 12);
    assert!(lines[2]["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("https://secret.example.com"));
    assert_eq!(lines[3]["result"]["isError"], true);
    assert_eq!(lines[4]["error"]["code"], -32601);
}
