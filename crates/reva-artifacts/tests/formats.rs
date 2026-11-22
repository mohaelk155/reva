//! Un test por formato contra fixtures/artifacts (generados por
//! fixtures/src/gen_artifacts.py).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use reva_artifacts::{detect, inspect, Input, Report};
use serde_json::Value;
use std::path::PathBuf;

fn fx(name: &str) -> Input {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/artifacts")
        .join(name);
    Input::from_path(&p).unwrap()
}

fn run(name: &str, kind: &str) -> (Report, Value) {
    let r = inspect(&fx(name), Some(kind)).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(r.kind, kind);
    let d = r.data.clone();
    (r, d)
}

#[test]
fn detection() {
    for (f, k) in [
        ("demo.apk", "android_resources"),
        ("flutter_demo.apk", "flutter_apk"),
        ("Reva.Fixture.2.3.1.nupkg", "nuget"),
        ("tiny.gguf", "gguf"),
        ("tiny.safetensors", "safetensors"),
        ("global-metadata.dat", "il2cpp_metadata"),
        ("game.pck", "godot_pck"),
        ("game_embedded.elf", "godot_pck"),
        ("shortcut.lnk", "lnk"),
        ("crash.ips", "ips_crash"),
        ("revatest.beam", "beam"),
        ("sample.wasm", "wasm"),
        ("app.sqlite", "sqlite"),
        ("token.evm", "evm"),
        ("pyinstaller_app.elf", "pyinstaller"),
        ("deno_app.elf", "deno"),
        ("gpu_kernels.o", "gpu"),
        ("revatest.ko", "kernel_module"),
        ("go_hello.elf", "go_binary"),
        ("rust_audit.elf", "rust_binary"),
        ("win_signed.exe", "pe_certificates"),
        ("win_imports.exe", "pe_imports"),
    ] {
        assert_eq!(detect(&fx(f)), Some(k), "{f}");
    }
}

#[test]
fn apk_signatures() {
    let (_, d) = run("demo.apk", "apk_signature");
    let s: Vec<&str> = d["schemes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(s, ["v1", "v2", "v3"]);
    assert_eq!(d["v1_declares_v2"], true);
    assert_eq!(d["v3"][0]["min_sdk"], 28);
    assert!(d["signer_certificate"]["subject"]
        .as_str()
        .unwrap()
        .contains("Reva Test Signer"));
}

#[test]
fn android_manifest_and_resources() {
    let (_, d) = run("demo.apk", "android_resources");
    let m = &d["manifest"];
    assert_eq!(m["package"], "com.reva.demo");
    assert_eq!(m["versionName"], "1.4.2");
    assert_eq!(m["versionCode"], "42");
    assert_eq!(m["targetSdk"], "34");
    assert_eq!(m["application"]["debuggable"], "true");
    assert_eq!(m["permissions"].as_array().unwrap().len(), 2);
    let deep = m["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "com.reva.demo.DeepLink")
        .unwrap();
    assert_eq!(deep["exported"]["kind"], "inferred");
    assert_eq!(deep["exported"]["value"], true);
    let svc = m["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "service")
        .unwrap();
    assert_eq!(svc["exported"]["value"], false);
    assert!(d["manifest_xml"]
        .as_str()
        .unwrap()
        .contains("android:name=\"com.reva.demo.MainActivity\""));
    let r = &d["resources"];
    assert_eq!(r["packages"][0]["name"], "com.reva.demo");
    assert_eq!(r["locales"][0], "es");
    let app_name = r["default_strings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "app_name")
        .unwrap();
    assert_eq!(app_name["value"], "Reva Demo");
    // AXML suelto
    let (_, d2) = run("AndroidManifest.bin.xml", "android_resources");
    assert_eq!(d2["manifest"]["package"], "com.reva.demo");
}

#[test]
fn flutter() {
    let (_, d) = run("flutter_demo.apk", "flutter_apk");
    assert_eq!(d["snapshot_hash"], "a1b2c3d4e5f60718293a4b5c6d7e8f90");
    assert_eq!(d["build_mode"], "release");
    assert_eq!(d["snapshot_matches_engine"], true);
    assert!(d["dart_packages"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p == "revademo"));
    assert!(d["dart_version"].as_str().unwrap().starts_with("3.5.3"));
}

#[test]
fn nuget() {
    let (r, d) = run("Reva.Fixture.2.3.1.nupkg", "nuget");
    assert_eq!(d["metadata"]["id"], "Reva.Fixture");
    assert_eq!(d["metadata"]["version"], "2.3.1");
    assert_eq!(
        d["metadata"]["dependency_groups"].as_array().unwrap().len(),
        2
    );
    assert_eq!(d["metadata"]["repository"]["commit"], "abc123");
    assert_eq!(d["install_scripts"].as_array().unwrap().len(), 1);
    assert!(d["signature"]["certificates"][0]["subject"]
        .as_str()
        .unwrap()
        .contains("Reva"));
    assert!(r.summary.contains("firmado"));
}

#[test]
fn gguf_and_safetensors() {
    let (_, d) = run("tiny.gguf", "gguf");
    assert_eq!(d["architecture"], "llama");
    assert_eq!(d["tensor_count"], 3);
    assert_eq!(d["parameters"], "4352");
    assert_eq!(d["has_chat_template"], true);
    assert_eq!(d["metadata"]["llama.context_length"], 4096);
    assert_eq!(d["tensor_types"]["Q4_K"], 2);
    let (_, s) = run("tiny.safetensors", "safetensors");
    assert_eq!(s["parameters"], "20");
    assert_eq!(s["metadata"]["format"], "pt");
}

#[test]
fn il2cpp() {
    let (_, d) = run("global-metadata.dat", "il2cpp_metadata");
    assert_eq!(d["version"], 29);
    let names: Vec<&str> = d["images"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|i| i["name"].as_str())
        .collect();
    assert_eq!(
        names,
        [
            "mscorlib.dll",
            "Assembly-CSharp.dll",
            "UnityEngine.CoreModule.dll"
        ]
    );
    assert_eq!(d["type_definitions_total"], 2342);
    assert_eq!(d["string_literals_sample"][2], "https://api.example.com");
}

#[test]
fn godot() {
    for f in ["game.pck", "game_embedded.elf"] {
        let (_, d) = run(f, "godot_pck");
        assert_eq!(d["engine_version"], "4.2.1");
        assert_eq!(d["file_count"], 4);
        assert_eq!(d["scripts"][0], "res://scripts/player.gdc");
    }
    let (_, d) = run("game_embedded.elf", "godot_pck");
    assert_eq!(d["embedded"], true);
    // el md5 apunta al contenido real
    let i = fx("game_embedded.elf");
    let f = &d["files"][1];
    let off = f["offset"].as_u64().unwrap() as usize;
    let sz = f["size"].as_u64().unwrap() as usize;
    assert_eq!(&i.bytes[off..off + sz], b"[gd_scene format=3]\n");
}

#[test]
fn lnk() {
    let (_, d) = run("shortcut.lnk", "lnk");
    assert_eq!(
        d["link_info"]["local_base_path"],
        "C:\\Windows\\System32\\cmd.exe"
    );
    assert_eq!(d["arguments"], "/c powershell -enc SQBFAFgA");
    assert_eq!(d["working_dir"], "C:\\Users\\victima");
    assert_eq!(d["link_info"]["volume"]["serial"], "CAFEBABE");
    let t = d["extra_data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["block"] == "TrackerDataBlock")
        .unwrap();
    assert_eq!(t["machine_id"], "desktop-reva01");
    assert_eq!(t["mac_address"], "00:0c:29:ab:cd:ef");
}

#[test]
fn ips() {
    let (r, d) = run("crash.ips", "ips_crash");
    assert_eq!(d["crash_class"]["class"], "trap");
    assert_eq!(d["header"]["bundle_id"], "com.reva.demo");
    assert_eq!(d["registers"]["pc"], format!("{:#x}", 4365753132u64));
    let f0 = &d["threads"][0]["frames"][0];
    assert_eq!(f0["symbol"], "ViewModel.load()");
    assert_eq!(f0["address"], format!("{:#x}", 4365680640u64 + 72492));
    assert_eq!(
        r.locations[0].address.as_deref(),
        Some(format!("{:#x}", 4365680640u64 + 72492).as_str())
    );
}

#[test]
fn beam() {
    let (_, d) = run("revatest.beam", "beam");
    assert_eq!(d["module"], "revatest");
    assert_eq!(d["exports"][0]["function"], "hello");
    assert_eq!(d["exports"][0]["arity"], 1);
    assert_eq!(d["imports"][0]["module"], "io");
    assert_eq!(d["imports"][0]["function"], "format");
    assert_eq!(d["compile_info"][0]["tuple"][1], "8.5.1");
}

#[test]
fn wasm() {
    let (_, d) = run("sample.wasm", "wasm");
    assert_eq!(d["valid_structure"], true);
    assert_eq!(
        d["imports"][0]["wat"],
        "(import \"env\" \"log_i32\" (func (;0;) (type 0) (param i32)))"
    );
    let ex: Vec<&str> = d["exports"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["wat"].as_str())
        .collect();
    assert!(ex.contains(&"(export \"add\" (func 1))"));
    assert!(ex.contains(&"(export \"memory\" (memory 0))"));
    let wat = d["wat"].as_str().unwrap();
    assert!(wat.contains("(func $add (;1;) (type 1) (param i32 i32) (result i32)"));
    assert!(wat.contains("call $log_i32"));
    assert!(wat.contains("i32.load offset=1024\n"));
    assert!(d["functions"]
        .as_array()
        .unwrap()
        .iter()
        .all(|f| f["decoded_completely"] == true));
    // Corrupto: tamaño de sección mayor que el fichero → error de validación, sin pánico.
    let mut b = fx("sample.wasm").bytes;
    b.truncate(b.len() - 10);
    let r = inspect(&Input::from_bytes("x.wasm", b), Some("wasm")).unwrap();
    assert_eq!(r.data["valid_structure"], false);
}

#[test]
fn evm() {
    let (_, d) = run("token.evm", "evm");
    let f = d["functions"].as_array().unwrap();
    assert_eq!(f.len(), 3);
    assert_eq!(f[0]["selector"], "0x70a08231");
    assert_eq!(f[0]["known_signature"], "balanceOf(address)");
    assert_eq!(f[0]["mutability"]["value"], "view");
    assert_eq!(f[0]["args_min"], 1);
    assert_eq!(f[1]["mutability"]["value"], "nonpayable");
    assert_eq!(f[1]["args_min"], 2);
    assert_eq!(f[2]["mutability"]["value"], "payable");
    assert_eq!(d["metadata"]["solc_version"], "0.8.26");
    assert_eq!(f[0]["entry_offset"], "0x39");
}

#[test]
fn sqlite() {
    let (_, d) = run("app.sqlite", "sqlite");
    assert_eq!(d["header"]["user_version"], 7);
    let t: Vec<(&str, i64)> = d["tables"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            (
                t["name"].as_str().unwrap(),
                t["rows"].as_i64().unwrap_or(-1),
            )
        })
        .collect();
    assert!(t.contains(&("users", 3)));
    assert!(t.contains(&("events", 5)));
    assert!(d["schema"]
        .as_array()
        .unwrap()
        .iter()
        .any(|o| o["type"] == "view" && o["name"] == "recent"));
    // también desde memoria (sin ruta)
    let r = inspect(
        &Input::from_bytes("x.db", fx("app.sqlite").bytes),
        Some("sqlite"),
    )
    .unwrap();
    assert_eq!(r.data["tables"].as_array().unwrap().len(), 3);
}

#[test]
fn pyinstaller() {
    let (_, d) = run("pyinstaller_app.elf", "pyinstaller");
    assert_eq!(d["python_version"], "3.12");
    assert_eq!(d["entry_scripts"][2], "revaapp");
    assert_eq!(d["pyz_archives"][0]["magic_ok"], true);
    assert_eq!(d["python_library"], "libpython3.12.so.1.0");
}

#[test]
fn deno() {
    let (_, d) = run("deno_app.elf", "deno");
    assert_eq!(d["entrypoint"], "file:///home/dev/app/main.ts");
    assert_eq!(d["layout"], "trailer");
    assert_eq!(
        d["metadata"]["permissions"]["allow_net"][0],
        "api.example.com"
    );
    assert_eq!(d["deno_version"], "1.46.3");
    assert!(d["modules"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m == "https://jsr.io/@std/path/1.0.0/mod.ts"));
}

#[test]
fn gpu() {
    let (_, d) = run("gpu_kernels.o", "gpu");
    let sms: Vec<&str> = d["sm_architectures"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(sms, ["sm_75", "sm_86", "sm_90"]);
    let gfx: Vec<&str> = d["amdgpu_targets"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(gfx, ["gfx1100", "gfx90a"]);
    assert!(d["kernel_symbols"]
        .as_array()
        .unwrap()
        .iter()
        .any(|k| k == "_Z6vecAddPfS_S_i"));
    assert!(d["runtime_apis"]
        .as_array()
        .unwrap()
        .iter()
        .any(|k| k == "CUDA runtime"));
}

#[test]
fn kernel_module() {
    let (_, d) = run("revatest.ko", "kernel_module");
    assert_eq!(d["name"], "revatest");
    assert_eq!(d["license"], "GPL");
    assert_eq!(d["depends"][1], "hid");
    assert_eq!(d["versions"][1]["symbol"], "_printk");
    assert_eq!(d["versions"][1]["crc"], "0x92997ed8");
    assert_eq!(d["signature"]["present"], true);
    assert_eq!(d["signature"]["hash"], "sha256");
    assert_eq!(d["signature"]["id_type"], "PKCS#7");
}

#[test]
fn go_binary() {
    let (_, d) = run("go_hello.elf", "go_binary");
    assert!(d["go_version"].as_str().unwrap().starts_with("go1."));
    assert_eq!(d["module"]["path"], "example.com/revafixture");
    assert_eq!(d["module"]["settings"]["CGO_ENABLED"], "0");
    assert_eq!(d["cgo"], false);
    assert!(d["pclntab"]["functions"].as_u64().unwrap() > 500);
}

#[test]
fn rust_binary() {
    let (_, d) = run("rust_audit.elf", "rust_binary");
    assert_eq!(d["cargo_auditable"], true);
    assert_eq!(d["root_package"], "revafixture");
    assert_eq!(d["packages"][1]["name"], "serde");
    assert_eq!(
        d["rustc_commits"].as_array().unwrap()[0]
            .as_str()
            .unwrap()
            .len(),
        40
    );
}

#[test]
fn pe_certificates_and_imports() {
    let (_, d) = run("win_signed.exe", "pe_certificates");
    assert_eq!(d["signed"], true);
    assert_eq!(d["entries"][0]["type"], "PKCS_SIGNED_DATA");
    assert_eq!(
        d["entries"][0]["signed_data"]["certificates"][0]["serial"],
        "1234"
    );
    let (_, s) = run("win_imports.exe", "pe_certificates");
    assert_eq!(s["signed"], false);
    let (_, i) = run("win_imports.exe", "pe_imports");
    let h = i["imphash"].as_str().unwrap();
    assert_eq!(h.len(), 32);
    let dlls: Vec<String> = i["dlls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["dll"].as_str().unwrap().to_ascii_lowercase())
        .collect();
    assert!(dlls.contains(&"ws2_32.dll".to_string()));
    assert!(dlls.contains(&"user32.dll".to_string()));
    // imphash estable (mismo binario → mismo hash)
    let (_, i2) = run("win_signed.exe", "pe_imports");
    assert_eq!(i2["imphash"], i["imphash"]);
}

#[test]
fn dwarf() {
    let (_, d) = run("hello_hardened.elf", "dwarf_units");
    let u = &d["units"][0];
    assert!(u["name"].as_str().unwrap().ends_with("hello.c"));
    assert_eq!(u["language"]["name"], "C11");
    assert!(u["producer"].as_str().unwrap().contains("GNU C"));
    let (r, d) = run("hello_weak.elf", "dwarf_units");
    assert!(d["units"].as_array().unwrap().is_empty());
    assert!(r.limitations.iter().any(|l| l.code == "no_debug_info"));
}

#[test]
fn elf_deps_notes_hardening() {
    let (_, d) = run("hello_hardened.elf", "elf_dependencies");
    assert_eq!(d["needed"][0], "libc.so.6");
    assert_eq!(d["runpath"][0], "$ORIGIN/lib");
    assert!(d["imports"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["name"] == "__printf_chk" && i["version"] == "GLIBC_2.3.4"));
    let (_, n) = run("hello_hardened.elf", "elf_notes");
    assert_eq!(
        n["notes"][0]["decoded"]["build_id"].as_str().unwrap().len(),
        40
    );
    let st = |d: &Value, name: &str| {
        d["protections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == name)
            .unwrap()["status"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let (_, h) = run("hello_hardened.elf", "binary_hardening");
    assert_eq!(st(&h, "PIE"), "enabled");
    assert_eq!(st(&h, "RELRO"), "full");
    assert_eq!(st(&h, "stack_canary"), "enabled");
    assert_eq!(st(&h, "FORTIFY_SOURCE"), "enabled");
    let (_, w) = run("hello_weak.elf", "binary_hardening");
    assert_eq!(st(&w, "PIE"), "disabled");
    assert_eq!(st(&w, "NX"), "disabled");
    assert_eq!(st(&w, "RELRO"), "disabled");
    let (_, p) = run("win_signed.exe", "binary_hardening");
    assert_eq!(st(&p, "DEP (NX_COMPAT)"), "enabled");
    assert_eq!(st(&p, "HIGH_ENTROPY_VA"), "enabled");
}

#[test]
fn linux_core_dump() {
    let i = reva_artifacts::Input::from_path(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/artifacts/crash/segv.core")).unwrap_or_else(|e| panic!("{e}"));
    assert!(!reva_artifacts::is_native(&i.bytes), "un core no es un binario nativo");
    let r = reva_artifacts::inspect(&i, None).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(r.kind, "linux_core");
    assert_eq!(r.data["signal"]["name"], "SIGSEGV");
    assert_eq!(r.data["process"]["command"], "segv");
    assert_eq!(r.data["siginfo"]["fault_address"], "0x0");
    assert!(r.data["crashing_thread"]["pc_module"]["module"].as_str() == Some("segv"), "{:#}", r.data["crashing_thread"]);
    assert!(r.data["crashing_thread"]["registers"]["rip"].as_str().is_some());
    assert!(r.data["modules"].as_array().is_some_and(|m| m.iter().any(|x| x.as_str().is_some_and(|s| s.contains("libc")))));
}

#[test]
fn apport_dos_jeb() {
    let p = |f: &str| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/artifacts").join(f);
    let a = reva_artifacts::inspect(&reva_artifacts::Input::from_path(&p("crash/_usr_bin_demo.0.crash")).unwrap_or_else(|e| panic!("{e}")), None).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(a.kind, "apport_crash");
    assert_eq!(a.data["stacktrace_top"][0], "parse (s=0x55 \"boom!\") at segv.c:3");
    let d = reva_artifacts::inspect(&reva_artifacts::Input::from_path(&p("dos/hola.exe")).unwrap_or_else(|e| panic!("{e}")), None).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(d.kind, "dos_mz");
    let calls = d.data["interrupt_calls"].as_array().cloned().unwrap_or_default();
    assert_eq!(calls.len(), 2, "{:#}", d.data);
    assert_eq!(calls[0]["ah"], "09h");
    assert_eq!(calls[1]["ah"], "4Ch");
    assert_eq!(d.data["entry_disassembly"].as_array().map(Vec::len), Some(7));
    let c = reva_artifacts::inspect(&reva_artifacts::Input::from_path(&p("dos/hola.com")).unwrap_or_else(|e| panic!("{e}")), None).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(c.data["format"], "COM");
    assert_eq!(c.data["entry_disassembly"].as_array().map(Vec::len), Some(4));
    let j = reva_artifacts::inspect(&reva_artifacts::Input::from_path(&p("crash/demo.jdb2")).unwrap_or_else(|e| panic!("{e}")), None).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(j.kind, "jeb_project");
    // un PE de verdad sigue siendo nativo
    let pe = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/Native_x64.dll")).unwrap_or_default();
    assert!(reva_artifacts::is_native(&pe));
}

#[test]
fn godot_extract() {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/artifacts/game.pck");
    let i = reva_artifacts::Input::from_path(&p).unwrap_or_else(|e| panic!("{e}"));
    let out = std::env::temp_dir().join(format!("reva-pck-{}", std::process::id()));
    let v = reva_artifacts::godot::extract(&i, &out).unwrap_or_else(|e| panic!("{e}"));
    assert!(v["extracted"].as_u64().unwrap_or(0) >= 1, "{v:#}");
    assert!(v["files"].as_array().is_some_and(|f| f.iter().all(|x| x["md5_ok"] != false)), "{v:#}");
    let _ = std::fs::remove_dir_all(&out);
}
