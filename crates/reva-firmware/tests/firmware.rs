#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::path::PathBuf;

fn fx(n: &str) -> Vec<u8> {
    std::fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/artifacts")
            .join(n),
    )
    .unwrap()
}

#[test]
fn regions_and_entropy() {
    let b = fx("router_fw.bin");
    let r = reva_firmware::analyze(&b);
    let regs = r.data["regions"].as_array().unwrap();
    let kinds: Vec<&str> = regs.iter().map(|x| x["kind"].as_str().unwrap()).collect();
    for k in ["uimage", "fdt", "gzip", "squashfs", "xz", "pem"] {
        assert!(kinds.contains(&k), "falta {k}: {kinds:?}");
    }
    let u = regs.iter().find(|x| x["kind"] == "uimage").unwrap();
    assert_eq!(u["offset"], 0);
    assert_eq!(u["details"]["arch"], "arm");
    assert_eq!(u["details"]["compression"], "gzip");
    assert_eq!(u["details"]["name"], "Linux-5.10.0-reva");
    let sq = regs.iter().find(|x| x["kind"] == "squashfs").unwrap();
    assert_eq!(sq["offset"], 0x8000);
    assert_eq!(sq["size"], 0x6000);
    assert_eq!(sq["details"]["compression"], "xz");
    // la región uImage tiene tamaño conocido y no genera falsos gzip dentro
    assert_eq!(kinds.iter().filter(|k| **k == "gzip").count(), 1);
    assert!(regs
        .iter()
        .any(|x| x["kind"] == "pem" && x["details"]["private_key"] == true));
    assert!(r.data["entropy"]["high_entropy_blocks"].as_u64().unwrap() >= 1);
    assert!(r.data["handoff"]
        .as_array()
        .unwrap()
        .iter()
        .any(|h| h["tool"] == "unsquashfs"));
}

#[test]
fn extraction_is_recursive_and_safe() {
    let b = fx("router_fw.bin");
    let dir = std::env::temp_dir().join(format!("reva-fw-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let v = reva_firmware::extract(&b, &dir).unwrap();
    let ex: Vec<reva_firmware::Extracted> =
        serde_json::from_value::<Vec<serde_json::Value>>(v["extracted"].clone())
            .unwrap()
            .into_iter()
            .map(|x| reva_firmware::Extracted {
                path: x["path"].as_str().unwrap().into(),
                from_offset: 0,
                kind: x["kind"].as_str().unwrap().into(),
                size: x["size"].as_u64().unwrap(),
            })
            .collect();
    let paths: Vec<String> = ex.iter().map(|e| e.path.replace('\\', "/")).collect();
    assert!(paths.iter().any(|p| p.ends_with("/etc/shadow")));
    assert!(paths.iter().any(|p| p.ends_with("/bin/busybox")));
    assert!(paths.iter().any(|p| p.ends_with("uimage.d/payload")));
    assert!(
        !paths.iter().any(|p| p.contains("escape.txt")),
        "path traversal en cpio"
    );
    assert!(!dir.parent().unwrap().join("escape.txt").exists());
    // xz descomprimido
    let xz = ex.iter().find(|e| e.kind == "xz_decompressed").unwrap();
    assert!(std::fs::read_to_string(&xz.path)
        .unwrap()
        .contains("wifi_password"));
    // payload del uImage descomprimido = ELF del kernel
    let p = ex.iter().find(|e| e.kind == "uimage_payload").unwrap();
    assert!(std::fs::read(&p.path)
        .unwrap()
        .starts_with(b"\x7fELF-kernel"));
    let tri = reva_firmware::triage_extracted(&ex);
    assert!(tri.iter().any(|t| t["kind"] == "password_hash"
        && t["user"] == "root"
        && t["algorithm"] == "md5crypt"));
    assert!(tri
        .iter()
        .any(|t| t["kind"] == "empty_password" && t["user"] == "admin"));
    assert!(
        tri.iter()
            .any(|t| t["kind"] == "service_started"
                && t["line"].as_str().unwrap().contains("telnetd"))
    );
    assert!(v["handoff"]
        .as_array()
        .unwrap()
        .iter()
        .any(|h| h["kind"] == "squashfs" && h["command"].as_str().unwrap().contains("unsquashfs")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn robustness() {
    let base = fx("router_fw.bin");
    let mut s = 99u64;
    for k in 0..120 {
        let mut b = base.clone();
        if k < 40 {
            b.truncate(base.len() * k / 40);
        } else {
            for _ in 0..32 {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                let p = (s as usize) % b.len();
                b[p] = (s >> 40) as u8;
            }
        }
        let r = std::panic::catch_unwind(|| reva_firmware::analyze(&b));
        assert!(r.is_ok(), "pánico en variante {k}");
    }
}
