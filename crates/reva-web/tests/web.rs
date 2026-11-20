#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use reva_artifacts::Input;
use std::path::PathBuf;

fn fx(n: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/artifacts")
        .join(n)
}

#[test]
fn electron_app_directory() {
    let r = reva_web::analyze_path(&fx("electron_app")).unwrap();
    let d = &r.data;
    assert_eq!(d["electron_version"], "31.2.0");
    assert_eq!(d["packages"][0]["name"], "reva-electron-demo");
    let ch: Vec<&str> = d["ipc"]["main"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|x| x["channel"].as_str())
        .collect();
    assert!(ch.contains(&"auth:login") && ch.contains(&"shell:open") && ch.contains(&"fs:read"));
    assert_eq!(d["ipc"]["context_bridge"][0]["api_key"], "api");
    let unhandled: Vec<&str> = d["ipc"]["renderer_channels_without_main_handler"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|x| x.as_str())
        .collect();
    assert!(unhandled.contains(&"dev:eval"));
    assert!(unhandled.contains(&"app:ready"));
    let ins: Vec<&str> = d["insecure_settings"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|x| x["setting"].as_str())
        .collect();
    assert!(
        ins.contains(&"nodeIntegration:true")
            && ins.contains(&"contextIsolation:false")
            && ins.contains(&"sandbox:false")
    );
    let routes: Vec<(String, String)> = d["routes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| {
            (
                x["method"].as_str().unwrap().to_string(),
                x["path"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert!(routes.contains(&("GET".into(), "/health".into())));
    assert!(routes.contains(&("POST".into(), "/api/v1/upload".into())));
    assert!(routes.contains(&("DELETE".into(), "/api/v1/items/:id".into())));
    assert!(d["endpoints"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["client"] == "axios" && e["method"] == "GET"));
    assert!(d["urls"]["wss://socket.reva-electron.test/live"].is_array());
    let ext: Vec<&str> = d["imports"]["external"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|x| x["module"].as_str())
        .collect();
    assert!(ext.contains(&"electron-store") && ext.contains(&"express"));
    assert!(d["imports"]["external"]
        .as_array()
        .unwrap()
        .iter()
        .any(|x| x["module"] == "electron-store" && x["bundled"] == true));
    let maps = d["source_maps"].as_array().unwrap();
    assert!(maps
        .iter()
        .any(|m| m["sources"].as_array().is_some_and(|s| s.len() == 2)
            && m["sources_with_content"] == 1));
    assert!(maps.iter().any(|m| m["resolved"]
        .as_str()
        .is_some_and(|s| s.ends_with("bundle.min.js.map"))));
    let addon = &d["native_addons"][0];
    assert_eq!(addon["napi"], true);
    let f = &d["electron_fuses"]["fuses"];
    assert_eq!(f["RunAsNode"], "enabled");
    assert_eq!(f["EnableEmbeddedAsarIntegrityValidation"], "disabled");
    assert_eq!(f["OnlyLoadAppFromAsar"], "removed");
    assert!(r
        .limitations
        .iter()
        .any(|l| l.message.contains("RunAsNode")));
    assert!(d["risky_calls"]
        .as_array()
        .unwrap()
        .iter()
        .any(|x| x["pattern"]
            .as_str()
            .unwrap()
            .starts_with("shell.openExternal")));
    assert!(r.locations.iter().any(|l| l
        .fact
        .as_deref()
        .is_some_and(|f| f.contains("auth:login") && f.contains("línea 10"))));
}

#[test]
fn asar_file() {
    let p = fx("electron_app/resources/app.asar");
    let r = reva_web::inspect_asar(&Input::from_path(&p).unwrap()).unwrap();
    assert_eq!(r.data["asar"]["entries"], 9);
    assert_eq!(r.data["asar"]["unpacked"], 1);
    assert_eq!(r.data["asar"]["with_integrity"], 8);
    assert!(r.limitations.iter().any(|l| l.code == "asar_unpacked"));
    // robustez
    let b = std::fs::read(&p).unwrap();
    for k in 0..b.len() {
        let mut v = b.clone();
        v.truncate(k);
        let _ = reva_web::asar::parse(&v);
        let mut w = b.clone();
        w[k] ^= 0x5a;
        let i = Input::from_bytes("x.asar", w);
        let _ = reva_web::inspect_asar(&i);
    }
}
