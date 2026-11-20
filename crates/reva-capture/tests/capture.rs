#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use reva_artifacts::Input;
use std::path::PathBuf;

fn p(n: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/artifacts")
        .join(n)
}
fn fx(n: &str) -> Input {
    Input::from_path(&p(n)).unwrap()
}

#[test]
fn pcap_and_pcapng() {
    for f in ["traffic.pcap", "traffic.pcapng"] {
        let i = fx(f);
        assert!(reva_capture::sniff_pcap(&i));
        let r = reva_capture::inspect_pcap(&i).unwrap();
        let d = &r.data;
        assert_eq!(d["packets"], 6, "{f}");
        assert_eq!(d["dns"][0]["name"], "api.reva.test");
        assert_eq!(d["dns"][0]["answers"][0], "93.184.216.34");
        assert_eq!(d["tls_sni"][0]["server_name"], "api.reva.test");
        assert_eq!(d["tls_sni"][0]["alpn"][0], "h2");
        assert_eq!(d["http_requests"][0]["host"], "legacy.reva.test");
        assert_eq!(d["http_requests"][0]["path"], "/v1/status?id=7");
        assert_eq!(d["protocols"]["dns"], 2);
        assert!(
            (d["duration_s"].as_f64().unwrap() - 5.0025).abs() < 0.01,
            "{f}: {}",
            d["duration_s"]
        );
        assert_eq!(d["conversation_total"], 3);
    }
}

#[test]
fn har_and_saz() {
    let r = reva_capture::inspect_har(&fx("session.har")).unwrap();
    let d = &r.data;
    assert_eq!(d["requests"], 4);
    let users = d["endpoints"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["path_template"] == "/v1/users/{id}")
        .unwrap();
    assert_eq!(users["count"], 2);
    assert_eq!(users["statuses"].as_array().unwrap().len(), 2);
    assert_eq!(users["query_keys"][0], "fields");
    assert!(d["credentials_seen"][0]["value"]
        .as_str()
        .unwrap()
        .contains("chars]"));
    assert!(!d["credentials_seen"][0]["value"]
        .as_str()
        .unwrap()
        .contains("abcdefghijklmnop"));
    assert_eq!(d["cleartext_http"][0], "http://cdn.reva.test/logo.png");
    let s = reva_capture::inspect_saz(&fx("fiddler.saz")).unwrap();
    assert_eq!(s.data["requests"], 2);
    assert!(s.data["hosts"]["auth.reva.test"].is_number());
    assert!(s.data["hosts"]["secure.reva.test:443"].is_number());
    assert_eq!(s.data["credentials_seen"][0]["header"], "Authorization");
}

#[test]
fn sigrok() {
    let r = reva_capture::inspect_sigrok(&fx("i2c_capture.sr")).unwrap();
    assert_eq!(r.data["samplerate"], "1 MHz");
    assert_eq!(r.data["samples"], 10000);
    assert_eq!(r.data["probes"].as_array().unwrap().len(), 2);
}

#[test]
fn apple_bundle_and_plists() {
    let b = reva_capture::apple::inspect_bundle(&p("RevaDemo.app")).unwrap();
    let s = &b["summary"];
    assert_eq!(s["bundle_id"], "com.reva.demo");
    assert_eq!(s["url_schemes"][0], "revademo");
    assert_eq!(s["ats_issues"].as_array().unwrap().len(), 2);
    assert!(s["permissions"]["NSCameraUsageDescription"].is_string());
    assert_eq!(b["provisioning"]["type"], "development");
    assert_eq!(b["provisioning"]["provisioned_devices"], 2);
    assert_eq!(b["executable"]["entitlements"]["get-task-allow"], true);
    assert!(b["frameworks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f == "Alamofire.framework"));
    assert!(b["localizations"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f == "es"));
    let pl = reva_capture::inspect_plist(&fx("RevaDemo.app/Info.plist")).unwrap();
    assert_eq!(pl.data["format"], "binary");
    let mp = reva_capture::inspect_provision(&fx("RevaDemo.app/embedded.mobileprovision")).unwrap();
    assert_eq!(mp.data["summary"]["team_id"][0], "ABCDE12345");
}

#[test]
fn process_captures() {
    let i = fx("trace.strace");
    assert!(reva_capture::sniff_strace(&i));
    let r = reva_capture::inspect_strace(&i).unwrap();
    assert!(r.data["network"]
        .as_array()
        .unwrap()
        .iter()
        .any(|n| n["endpoint"] == "connect 93.184.216.34:443"));
    assert_eq!(r.data["exec"][1]["path"], "/bin/sh");
    let f = r.data["files"].as_array().unwrap();
    assert!(f
        .iter()
        .any(|x| x["path"] == "/tmp/reva.log" && x["ops"][0] == "write"));
    assert!(f
        .iter()
        .any(|x| x["path"] == "/home/u/.config/reva/token" && x["ops"][0] == "read:fail"));
    assert_eq!(r.data["processes"], 2);
    let pm = fx("procmon.csv");
    assert!(reva_capture::sniff_procmon(&pm));
    let r = reva_capture::inspect_procmon(&pm).unwrap();
    assert_eq!(r.data["events"], 4);
    assert_eq!(r.data["persistence_keys"].as_array().unwrap().len(), 1);
    assert_eq!(
        r.data["process_create"][0],
        "C:\\Windows\\System32\\cmd.exe"
    );
    let plan = reva_capture::process::plan("revaapp", "linux", 30, &["files", "network"]);
    assert_eq!(plan["executed"], false);
    assert!(plan["steps"][0]["command"]
        .as_str()
        .unwrap()
        .contains("strace -f"));
    assert!(plan["steps"][0]["command"]
        .as_str()
        .unwrap()
        .contains("trace=file,network"));
}

#[test]
fn website_and_installation() {
    let w = reva_capture::site::inspect_website(&p("website")).unwrap();
    let pg = &w["pages"][0];
    assert_eq!(pg["third_party_without_sri"], 1);
    assert_eq!(pg["forms"][0]["action"], "https://login.reva.test/auth");
    assert_eq!(pg["inline_event_handlers"], 1);
    assert!(pg["csp_meta"].as_str().unwrap().contains("script-src"));
    assert!(w["javascript"]["endpoints"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["target"] == "https://api.reva.test/v3/orders"));
    assert!(w["javascript"]["endpoints"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["target"] == "/api/session"));
    let det = |i: &Input| -> Option<String> {
        if reva_web::sniff_asar(i) {
            return Some("asar".into());
        }
        reva_artifacts::detect(i)
            .map(str::to_string)
            .or_else(|| reva_artifacts::is_native(&i.bytes).then(|| "native".into()))
    };
    let inv = reva_capture::site::inspect_installation(&p("install_demo"), &det).unwrap();
    assert!(inv["stack"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s == "Electron"));
    assert!(inv["stack"].as_array().unwrap().iter().any(|s| s == "Go"));
    assert!(inv["stack"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s == "Python (PyInstaller)"));
    assert_eq!(inv["updaters"][0], "resources/app-update.yml");
    assert_eq!(
        inv["configs_with_secrets"][0]["path"],
        "config/settings.json"
    );
}

#[test]
fn robustness() {
    for f in [
        "traffic.pcap",
        "traffic.pcapng",
        "session.har",
        "fiddler.saz",
        "i2c_capture.sr",
    ] {
        let base = fx(f).bytes;
        let mut s = 5u64;
        for k in 0..90 {
            let mut b = base.clone();
            if k < 30 {
                b.truncate(base.len() * k / 30);
            } else {
                for _ in 0..6 {
                    s ^= s << 13;
                    s ^= s >> 7;
                    s ^= s << 17;
                    let q = (s as usize) % b.len();
                    b[q] = (s >> 33) as u8;
                }
            }
            let i = Input::from_bytes(f, b);
            let r = std::panic::catch_unwind(|| {
                for k in reva_capture::kinds() {
                    let _ = (k.sniff)(&i);
                    let _ = (k.inspect)(&i);
                }
            });
            assert!(r.is_ok(), "pánico con {f} variante {k}");
        }
    }
}
