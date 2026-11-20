//! Decompilador ARM64 → pseudo-C sobre los fixtures.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::expect_used
)]

use reva_analysis::analyze;
use reva_macho::objc::parse_objc;
use reva_macho::MachFile;
use std::path::PathBuf;

fn load(name: &str) -> Vec<u8> {
    std::fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures")
            .join(name),
    )
    .unwrap()
}

fn dec(file: &str, func: &str) -> String {
    let data = load(file);
    let f = MachFile::open(&data).unwrap();
    let img = f.image(None).unwrap();
    let a = analyze(&img, &parse_objc(&img));
    let va = a.resolve(func).unwrap_or_else(|| panic!("{func}"));
    reva_decomp::decompile(&img, &a, va).unwrap().text()
}

#[test]
fn xor_loop_becomes_do_while() {
    let c = dec("Native_arm64.so", "xor_decrypt");
    assert!(
        c.contains("void __fastcall xor_decrypt(__int64 a1, __int64 a2, __int64 a3, __int64 a4)"),
        "{c}"
    );
    assert!(c.contains("if ((int)a3 >= 1) {"), "{c}");
    assert!(c.contains("*(_BYTE *)v9 = *(_BYTE *)v1 ^ a4;"), "{c}");
    assert!(c.contains("} while (v8 != 0);"), "{c}");
    assert!(!c.contains("goto"), "{c}");
}

#[test]
fn calls_strings_and_varargs() {
    let c = dec("Native_arm64.so", "check_license");
    assert!(c.contains("xor_decrypt(&var_50, &kHidden, 26, 90);"), "{c}");
    assert!(c.contains("strlen(a1)"), "{c}");
    assert!(
        c.contains("printf(\"%s %s %s\\n\", &var_50, kEndpoint, v0);"),
        "{c}"
    );
    assert!(c.contains("op_mul(16, 3)"), "{c}");
    // Mach-O: argumentos variádicos en la pila → vuelven a ser argumentos.
    let c = dec("App_arm64", "_classify");
    assert!(c.contains("printf(\"unknown code %d\\n\", v0)"), "{c}");
    assert!(c.contains("return puts(\"ok\");"), "{c}");
    assert!(!c.contains("var_"), "sin stores de argumentos sueltos: {c}");
}

#[test]
fn objc_messages_and_statics() {
    let c = dec("App_arm64", "+[NetworkClient shared]");
    assert!(c.contains("if (shared.s == 0) {"), "{c}");
    assert!(c.contains("objc_alloc_init(v0)"), "{c}");
    assert!(c.contains("return shared.s;"), "{c}");
    let data = load("App_arm64");
    let f = MachFile::open(&data).unwrap();
    let img = f.image(None).unwrap();
    let a = analyze(&img, &parse_objc(&img));
    let all: String = a
        .functions
        .iter()
        .filter_map(|f| reva_decomp::decompile(&img, &a, f.start).ok())
        .map(|d| d.text())
        .collect();
    assert!(all.contains("[NetworkClient shared]"), "{all}");
    assert!(all.contains("sendRequest:"), "{all}");
}

#[test]
fn flattening_and_switch_are_structured() {
    let c = dec("Audit_arm64", "_flattened");
    assert!(c.contains("while (1) {") || c.contains("do {"), "{c}");
    assert!(c.contains("v0 += 99;"), "{c}");
    assert!(!c.contains("goto"), "{c}");
    let c = dec("Graphs_arm64", "_big_interpreter");
    assert!(c.contains("switch ("), "{c}");
    assert!(c.contains("case 0:"), "{c}");
    assert!(c.matches("break;").count() > 50, "{c}");
}

#[test]
fn every_function_decompiles() {
    for file in [
        "App_arm64",
        "Audit_arm64",
        "Audit_v2_arm64",
        "Graphs_arm64",
        "SwiftDemo_arm64",
        "Native_arm64.so",
        "Native_arm64.dll",
        "Stress_arm64_classic.dylib",
    ] {
        let data = load(file);
        let f = MachFile::open(&data).unwrap();
        let img = f.image(None).unwrap();
        let a = analyze(&img, &parse_objc(&img));
        let mut gotos = 0;
        for func in &a.functions {
            let d = reva_decomp::decompile(&img, &a, func.start)
                .unwrap_or_else(|e| panic!("{file} {}: {e}", func.name));
            let t = d.text();
            assert!(
                t.matches('{').count() == t.matches('}').count() || t.contains('"'),
                "{file} {}: llaves desequilibradas\n{t}",
                func.name
            );
            gotos += t.matches("goto ").count();
        }
        assert!(gotos <= 3, "{file}: demasiados goto ({gotos})");
    }
    // x86: error claro.
    let data = load("Native_x86_64.so");
    let f = MachFile::open(&data).unwrap();
    let img = f.image(None).unwrap();
    let a = analyze(&img, &parse_objc(&img));
    let e = reva_decomp::decompile(&img, &a, a.functions[0].start).unwrap_err();
    assert!(e.contains("ARM64"), "{e}");
}
