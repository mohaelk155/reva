//! Metadatos Swift 5 y nombres desenmarañados sobre el fixture SwiftDemo.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::expect_used
)]

use reva_analysis::analyze;
use reva_analysis::listing::{format_lines, function_lines};
use reva_analysis::swift::SwiftKind;
use reva_macho::objc::parse_objc;
use reva_macho::MachFile;
use std::path::PathBuf;

#[test]
fn swift_metadata_and_demangling() {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/SwiftDemo_arm64");
    let data = std::fs::read(p).unwrap();
    let file = MachFile::open(&data).unwrap();
    let img = file.image(None).unwrap();
    let a = analyze(&img, &parse_objc(&img));
    let md = &a.swift;

    let names: Vec<(&str, SwiftKind)> = md
        .types
        .iter()
        .map(|t| (t.full_name.as_str(), t.kind))
        .collect();
    assert_eq!(
        names,
        vec![
            ("Demo.Vault", SwiftKind::Class),
            ("Demo.Config", SwiftKind::Struct),
            ("Demo.Mode", SwiftKind::Enum)
        ]
    );

    let vault = &md.types[0];
    let f: Vec<(String, String, bool)> = vault
        .fields
        .iter()
        .map(|f| (f.name.clone(), f.type_name.clone(), f.is_var))
        .collect();
    assert_eq!(
        f,
        vec![
            ("key".into(), "String".into(), true),
            ("attempts".into(), "Int".into(), true)
        ]
    );
    assert_eq!(vault.conformances, vec!["Demo.Securable".to_string()]);
    assert_eq!(vault.methods.len(), 2);
    assert_eq!(
        a.name(vault.methods[0].imp),
        Some("_$s4Demo5VaultC6unlockySbSSF")
    );

    let config = &md.types[1];
    let cf: Vec<String> = config
        .fields
        .iter()
        .map(|f| {
            format!(
                "{} {}: {}",
                if f.is_var { "var" } else { "let" },
                f.name,
                f.type_name
            )
        })
        .collect();
    assert_eq!(
        cf,
        vec![
            "let endpoint: String",
            "var retries: Int",
            "var debug: Bool",
            "var proxy: String?"
        ]
    );

    let mode = &md.types[2];
    assert_eq!(mode.enum_cases, Some((1, 1)));
    assert!(
        mode.declaration().contains("case online(Demo.Config)"),
        "{}",
        mode.declaration()
    );
    assert!(mode.declaration().contains("case offline"));

    assert_eq!(md.protocols.len(), 1);
    assert_eq!(md.protocols[0].full_name, "Demo.Securable");

    // Nombres desenmarañados en el listado y en la tabla completa.
    assert_eq!(
        a.demangled.get(&vault.methods[0].imp).map(String::as_str),
        Some("Demo.Vault.unlock(Swift.String) -> Swift.Bool")
    );
    let main = a.functions.iter().find(|f| f.name == "_main").unwrap();
    let l = format_lines(&function_lines(&img, &a, main)).join("\n");
    assert!(l.contains("bl       Vault.unlock"), "{l}");
    assert!(l.contains("type metadata accessor for Vault"), "{l}");
    assert!(a.name(vault.address).is_some());
}
