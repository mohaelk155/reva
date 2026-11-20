#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use reva_artifacts::Input;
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
fn clrloader_metadata() {
    let b = fx("ClrLoader.dll");
    let img = reva_dotnet::open(&b).unwrap();
    let (v, limits) = reva_dotnet::describe(&img, 1000);
    assert_eq!(v["assembly"]["name"], "ClrLoader");
    assert_eq!(
        v["attributes"]["target_framework"],
        ".NETFramework,Version=v4.6.1"
    );
    assert_eq!(v["assembly_refs"][0]["name"], "mscorlib");
    assert_eq!(
        v["assembly_refs"][0]["public_key_token"],
        "b77a5c561934e089"
    );
    assert_eq!(v["unmanaged_exports"], true);
    assert!(limits.iter().any(|l| l.contains("VTableFixups")));
    assert_eq!(v["table_rows"]["MethodDef"], 23);
    assert_eq!(v["table_rows"]["TypeDef"], 6);
    assert!(v["types"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["name"] == "ClrLoader.DomainSetup/EntryPoint" && t["kind"] == "delegate"));
    assert!(v["user_strings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s == "Creating AppDomain "));
}

#[test]
fn clrloader_il() {
    let b = fx("ClrLoader.dll");
    let img = reva_dotnet::open(&b).unwrap();
    let rows = reva_dotnet::find_methods(&img, "ClrLoader::CreateAppDomain");
    assert_eq!(rows.len(), 1);
    let il = reva_dotnet::method_il(&img, rows[0], 1000).unwrap();
    let text = il["text"].as_str().unwrap();
    assert!(text.contains("IL_0059: call static System.AppDomain System.AppDomain::CreateDomain(string, System.Security.Policy.Evidence, System.AppDomainSetup)"));
    assert!(text.contains("IL_0030: brtrue.s IL_0098"));
    assert!(text.ends_with("IL_009d: ret\n"));
    assert!(il["strings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s == "Located domain {0}"));
    // por token
    let t = reva_dotnet::find_methods(&img, "0x06000004");
    assert_eq!(t, rows);
}

#[test]
fn python_runtime_pinvoke_and_scale() {
    let b = fx("Python.Runtime.dll");
    let t0 = std::time::Instant::now();
    let img = reva_dotnet::open(&b).unwrap();
    let (v, _) = reva_dotnet::describe(&img, 100_000);
    assert_eq!(v["methods"].as_array().unwrap().len(), 3920);
    assert_eq!(v["pinvoke"].as_array().unwrap().len(), 16);
    assert_eq!(v["flags"]["strong_name_signed"], true);
    assert_eq!(v["assembly"]["public_key_token"], "5000fea6cba702dd");
    let p = v["pinvoke"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["entry_point"] == "dlopen")
        .unwrap();
    assert_eq!(p["module"], "libdl.so");
    assert_eq!(p["signature"], "static nint dlopen(string, int)");
    assert!(v["native_dependencies"]
        .as_array()
        .unwrap()
        .iter()
        .any(|n| n == "kernel32.dll"));
    assert_eq!(v["resources"][0]["name"], "clr.py");
    let edges = reva_dotnet::call_edges(&img, 100_000);
    assert!(edges.len() > 5000);
    assert!(
        t0.elapsed().as_secs() < 5,
        "demasiado lento: {:?}",
        t0.elapsed()
    );
}

#[test]
fn single_file_bundle() {
    let r =
        reva_dotnet::bundle::inspect(&Input::from_bytes("app.exe", fx("dotnet_singlefile.exe")))
            .unwrap();
    assert_eq!(r.data["version"], "6.0");
    assert_eq!(r.data["bundle_id"], "RevaBundleId");
    assert_eq!(r.data["files"].as_array().unwrap().len(), 5);
    assert_eq!(r.data["target_framework"], "net8.0");
    assert_eq!(r.data["main_assembly_guess"], "RevaApp.dll");
    // el ensamblado embebido es un .NET válido
    let f = &r.data["files"][0];
    let b = fx("dotnet_singlefile.exe");
    let o = f["offset"].as_u64().unwrap() as usize;
    let n = f["size"].as_u64().unwrap() as usize;
    assert!(reva_dotnet::is_dotnet(&b[o..o + n]));
    // y no es un ensamblado en sí
    assert!(!reva_dotnet::is_dotnet(&b));
}

#[test]
fn robustness() {
    let base = fx("ClrLoader.dll");
    let mut seed = 0x1234_5678_u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut variants: Vec<Vec<u8>> = (1..40)
        .map(|k| base[..base.len() * k / 40].to_vec())
        .collect();
    for _ in 0..200 {
        let mut b = base.clone();
        for _ in 0..16 {
            let k = (next() as usize) % b.len();
            b[k] = next() as u8;
        }
        variants.push(b);
    }
    for v in variants {
        let r = std::panic::catch_unwind(|| {
            if let Ok(img) = reva_dotnet::open(&v) {
                let _ = reva_dotnet::describe(&img, 1000);
                for r in 1..=img.md.rows(0x06) {
                    let _ = reva_dotnet::method_il(&img, r, 1000);
                }
                let _ = reva_dotnet::call_edges(&img, 1000);
            }
        });
        assert!(r.is_ok());
    }
}
