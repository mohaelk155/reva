//! ELF y PE (ARM64 y x86-64): parseo, funciones, imports, strings y listado.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::expect_used
)]

use reva_analysis::listing::{format_lines, function_lines};
use reva_analysis::{analyze, Analysis};
use reva_macho::objc::parse_objc;
use reva_macho::{Format, MachFile};
use std::path::PathBuf;

fn load(name: &str) -> Vec<u8> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name);
    std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

fn with<R>(name: &str, f: impl FnOnce(&reva_macho::MachO, &Analysis) -> R) -> R {
    let data = load(name);
    let file = MachFile::open(&data).unwrap();
    let img = file.image(None).unwrap();
    let objc = parse_objc(&img);
    let a = analyze(&img, &objc);
    f(&img, &a)
}

fn names(a: &Analysis) -> Vec<String> {
    a.functions.iter().map(|f| f.name.clone()).collect()
}

fn listing(img: &reva_macho::MachO, a: &Analysis, func: &str) -> String {
    let f = a
        .functions
        .iter()
        .find(|f| f.name == func)
        .unwrap_or_else(|| panic!("{func}"));
    format_lines(&function_lines(img, a, f)).join("\n")
}

#[test]
fn elf_arm64() {
    with("Native_arm64.so", |img, a| {
        assert_eq!(img.format, Format::Elf);
        let n = names(a);
        for want in [
            "xor_decrypt",
            "op_add",
            "op_mul",
            "op_xor",
            "compute",
            "check_license",
        ] {
            assert!(n.iter().any(|x| x == want), "falta {want}: {n:?}");
        }
        let stubs: Vec<&str> = a.stubs.iter().map(|s| s.name.as_str()).collect();
        for want in ["strlen", "malloc", "memcpy", "printf"] {
            assert!(stubs.contains(&want), "{stubs:?}");
        }
        assert!(a
            .strings
            .iter()
            .any(|s| s.value == "https://api.native-demo.com/v1/license/check"));
        let l = listing(img, a, "check_license");
        assert!(
            l.contains("bl       strlen") && l.contains("bl       printf"),
            "{l}"
        );
    });
}

#[test]
fn elf_x86_64() {
    with("Native_x86_64.so", |img, a| {
        assert_eq!(img.format, Format::Elf);
        let n = names(a);
        for want in ["xor_decrypt", "compute", "check_license", "j_xor_decrypt"] {
            assert!(n.iter().any(|x| x == want), "falta {want}: {n:?}");
        }
        let l = listing(img, a, "check_license");
        assert!(l.contains("call     strlen"), "{l}");
        assert!(l.contains("call     malloc"), "{l}");
        assert!(
            l.contains("call     j_xor_decrypt") || l.contains("call     sub_17C0"),
            "{l}"
        );
        assert!(l.contains("; kHidden"), "{l}");
        let cl = a
            .functions
            .iter()
            .find(|f| f.name == "check_license")
            .unwrap();
        assert!(cl.blocks.len() >= 3, "{:?}", cl.blocks);
        // Bucle de xor_decrypt: un salto hacia atrás.
        let xd = a
            .functions
            .iter()
            .find(|f| f.name == "xor_decrypt")
            .unwrap();
        assert!(
            xd.blocks
                .iter()
                .any(|b| b.succs.iter().any(|&s| s <= b.start)),
            "{:?}",
            xd.blocks
        );
    });
}

#[test]
fn pe_arm64_and_x64() {
    for file in ["Native_arm64.dll", "Native_x64.dll"] {
        with(file, |img, a| {
            assert_eq!(img.format, Format::Pe);
            assert!(img.kind_label.starts_with("PE DLL"), "{}", img.kind_label);
            let n = names(a);
            for want in ["xor_decrypt", "compute", "check_license"] {
                assert!(n.iter().any(|x| x == want), "{file}: falta {want}: {n:?}");
            }
            let l = listing(img, a, "check_license");
            assert!(l.contains("→ strlen"), "{file}: {l}");
            assert!(l.contains("→ malloc"), "{file}: {l}");
            assert!(
                a.strings
                    .iter()
                    .any(|s| s.value.contains("api.native-demo.com")),
                "{file}"
            );
        });
    }
}
