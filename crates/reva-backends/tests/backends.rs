#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use reva_backends::{doctor, install, providers, registry};
use std::io::Write;

#[cfg(unix)]
fn fake_ghidra(dir: &std::path::Path) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let support = dir.join("ghidra_11.4_PUBLIC").join("support");
    std::fs::create_dir_all(&support).ok();
    std::fs::create_dir_all(dir.join("ghidra_11.4_PUBLIC/Ghidra")).ok();
    std::fs::write(dir.join("ghidra_11.4_PUBLIC/Ghidra/application.properties"), "application.version=11.4\n").ok();
    let p = support.join("analyzeHeadless");
    // simula analyzeHeadless: comprueba el script y escribe la exportación en el argumento tras RevaExport.java
    std::fs::write(&p, r#"#!/bin/sh
proj="$1"; shift
while [ "$1" != "-postScript" ]; do shift; done
shift; script="$1"; out="$2"; target="$3"
grep -q "class RevaExport extends GhidraScript" "$proj/$script" || exit 3
printf '{"program":{"name":"x","language":"x86:LE:64:default"},"functions":[{"name":"entry","entry":"00401000","size":12}],"function_count":1,"imports":[],"exports":[],"strings":[],"decompiled":[{"name":"%s","c":"void entry(void){ return; }"}]}' "$target" > "$out"
"#).ok();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).ok();
    p
}

#[cfg(unix)]
#[test]
fn ghidra_headless_plumbing_and_cache() {
    let dir = std::env::temp_dir().join(format!("reva-bk-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).ok();
    let exe = fake_ghidra(&dir);
    std::env::set_var("REVA_GHIDRA", &exe);
    std::env::set_var("REVA_HOME", dir.join("home"));
    let bin = dir.join("t.elf");
    std::fs::write(&bin, doctor::SMOKE_ELF).ok();
    let mut r = providers::Request::new("ghidra", &bin);
    r.target = Some("entry".into());
    let v = providers::analyze(&r).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(v["provider"], "ghidra");
    assert_eq!(v["decompiled"][0]["name"], "entry");
    assert_eq!(v["cached"], false);
    let v2 = providers::analyze(&r).unwrap_or_default();
    assert_eq!(v2["cached"], true);
    let t = registry::get("ghidra").map(registry::describe).unwrap_or_default();
    assert_eq!(t["available"], true);
    assert_eq!(t["source"], "env");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn extract_zip_and_targz_safely() {
    let dir = std::env::temp_dir().join(format!("reva-ex-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).ok();
    let zp = dir.join("a.zip");
    {
        let f = std::fs::File::create(&zp).unwrap_or_else(|e| panic!("{e}"));
        let mut z = zip::ZipWriter::new(f);
        let o: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
        z.start_file("tool-1.0/bin/wasm2wat", o).ok();
        z.write_all(b"#!/bin/sh\necho 1.0\n").ok();
        z.start_file("../evil.txt", o).ok();
        z.write_all(b"x").ok();
        z.finish().ok();
    }
    install::extract(&zp, &dir.join("out"), "a.zip").unwrap_or_else(|e| panic!("{e}"));
    assert!(dir.join("out/tool-1.0/bin/wasm2wat").is_file());
    assert!(!dir.join("evil.txt").exists());
    let found = registry::find_in(&dir.join("out"), &["bin/wasm2wat"], 3);
    assert!(found.is_some());
    // tar.gz
    let tp = dir.join("b.tar.gz");
    {
        let f = std::fs::File::create(&tp).unwrap_or_else(|e| panic!("{e}"));
        let gz = flate2::write::GzEncoder::new(f, flate2::Compression::fast());
        let mut t = tar::Builder::new(gz);
        let data = b"hola";
        let mut h = tar::Header::new_gnu();
        h.set_size(4);
        h.set_mode(0o755);
        h.set_cksum();
        t.append_data(&mut h, "jdk-21/bin/java", &data[..]).ok();
        t.into_inner().and_then(|g| g.finish()).ok();
    }
    install::extract(&tp, &dir.join("out2"), "b.tar.gz").unwrap_or_else(|e| panic!("{e}"));
    assert!(dir.join("out2/jdk-21/bin/java").is_file());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn install_plans_and_manual_tools() {
    let p = install::install("ghidra", false, true).unwrap_or_default();
    assert_eq!(p["plan"]["method"], "github_release");
    let e = install::install("ida", false, false).err().unwrap_or_default();
    assert!(e.starts_with("capability_unavailable"), "{e}");
    let a = install::install("hopper", true, false).unwrap_or_default();
    assert_eq!(a["approved"], true);
    assert!(install::install("nope", false, true).is_err());
}

#[test]
fn doctor_reports_everything() {
    let d = doctor::doctor(false, serde_json::json!({}));
    assert!(d["tools"].as_array().is_some_and(|t| t.len() == registry::TOOLS.len()));
    assert!(d["reva"]["home_writable"].is_boolean());
    assert!(d["agents"].as_array().is_some_and(|a| a.len() >= 5));
}
