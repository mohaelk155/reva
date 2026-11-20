#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use reva_android::{analyze, dex_files, find_methods, method_detail};
use reva_artifacts::Input;
use std::path::PathBuf;

fn fx(n: &str) -> Input {
    Input::from_path(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/artifacts")
            .join(n),
    )
    .unwrap()
}

#[test]
fn apk_full_analysis() {
    let r = analyze(&fx("demo.apk"), None).unwrap();
    let d = &r.data;
    assert_eq!(d["manifest"]["package"], "com.reva.demo");
    assert_eq!(d["counts"]["classes"], 2);
    assert_eq!(d["counts"]["app_classes"], 2);
    assert_eq!(d["counts"]["methods"], 6);
    assert_eq!(d["dex"][0]["version"], "035");
    let crypto = &d["sensitive_apis"]["crypto"][0];
    assert_eq!(
        crypto["api"],
        "Ljavax/crypto/Cipher;->getInstance(Ljava/lang/String;)Ljavax/crypto/Cipher;"
    );
    assert_eq!(
        crypto["caller"],
        "Lcom/reva/demo/MainActivity;->onCreate(Landroid/os/Bundle;)V"
    );
    assert!(d["sensitive_apis"]["network"].is_array());
    assert!(d["sensitive_apis"]["anti_debug"].is_array());
    assert_eq!(
        d["jni"]["native_methods"][0]["jni_symbol"],
        "Java_com_reva_demo_MainActivity_nativeCheck"
    );
    assert_eq!(d["jni"]["load_library"][0]["name"], "native-lib");
    assert_eq!(d["jni"]["load_library"][0]["present"], false);
    assert!(d["urls"]
        .as_array()
        .unwrap()
        .iter()
        .any(|u| u == "https://api.reva.demo/v1/login"));
    assert_eq!(d["secrets"][0]["kind"], "google_api_key");
    assert!(d["root_detection_strings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s == "su"));
    assert_eq!(d["signature"]["schemes"][1], "v2");
}

#[test]
fn methods_and_disassembly() {
    let i = fx("demo.apk");
    let dx = dex_files(&i.bytes).unwrap();
    let f = find_methods(&dx, "com.reva.demo.Net.post", 10);
    assert_eq!(f.len(), 1);
    let m = method_detail(&dx, &f[0], 100);
    assert_eq!(m["calls"][0], "Ljava/net/URL;-><init>(Ljava/lang/String;)V");
    assert_eq!(m["strings"][1], "su");
    let t = m["text"].as_str().unwrap();
    assert!(t.contains("new-instance v0, Ljava/net/URL;"));
    assert!(t.contains("invoke-direct {v0, v2}, Ljava/net/URL;-><init>(Ljava/lang/String;)V"));
    // switch con payload: el recorrido no se desalinea
    let p = find_methods(&dx, "Net;->pick", 10);
    let pm = method_detail(&dx, &p[0], 100);
    assert_eq!(pm["complete"], true);
    assert!(pm["text"]
        .as_str()
        .unwrap()
        .contains("packed-switch v1, +8"));
    // native sin cuerpo
    let n = find_methods(&dx, "nativeCheck", 10);
    let nm = method_detail(&dx, &n[0], 10);
    assert!(nm["note"].as_str().unwrap().contains("native"));
    let edges = reva_android::call_edges(&dx, 1000);
    assert!(edges
        .iter()
        .any(|(a, b)| a.contains("onCreate") && b.contains("Net;->post")));
}

#[test]
fn lone_dex_and_robustness() {
    let r = analyze(&fx("classes.dex"), Some("Lcom/reva")).unwrap();
    assert_eq!(r.data["counts"]["methods"], 6);
    let base = fx("classes.dex").bytes;
    let mut seed = 77u64;
    for k in 0..400 {
        let mut b = base.clone();
        if k < 60 {
            b.truncate(base.len() * k / 60);
        } else {
            for _ in 0..8 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let p = (seed as usize) % b.len();
                b[p] = (seed >> 32) as u8;
            }
        }
        let inp = Input::from_bytes("x.dex", b.clone());
        let ok = std::panic::catch_unwind(|| {
            let _ = analyze(&inp, None);
            if let Ok(dx) = dex_files(&inp.bytes) {
                for f in find_methods(&dx, "", 100) {
                    let _ = method_detail(&dx, &f, 100);
                }
                let _ = reva_android::call_edges(&dx, 1000);
            }
        });
        assert!(ok.is_ok(), "pánico en variante {k}");
    }
}
