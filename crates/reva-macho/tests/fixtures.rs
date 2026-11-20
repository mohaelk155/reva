//! Tests de integración contra Mach-O reales generados por clang + ld64.lld
//! (ver `fixtures/src/build.sh`).
#![allow(clippy::panic, clippy::unwrap_used, clippy::indexing_slicing)]

use reva_core::Arch;
use reva_macho::fixups::FixupKind;
use reva_macho::objc::{parse_objc, ObjcMetadata};
use reva_macho::{FixupStyle, MachFile, MachO, Ptr};
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

fn fixture(name: &str) -> Vec<u8> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name);
    std::fs::read(&p)
        .unwrap_or_else(|e| panic!("{}: {e} (ejecuta fixtures/src/build.sh)", p.display()))
}

/// Oráculo: cada IMP debe coincidir con el símbolo local `-[Clase sel]`.
fn assert_imps_match_symbols(img: &MachO, objc: &ObjcMetadata) -> usize {
    let syms: HashMap<&str, u64> = img
        .symbols
        .iter()
        .filter(|s| s.name.starts_with("-[") || s.name.starts_with("+["))
        .map(|s| (s.name.as_str(), s.address))
        .collect();
    let mut checked = 0;
    for (imp, label) in objc.imp_names().iter().map(|(a, n)| (*a, n.clone())) {
        let expected = syms.get(label.as_str()).copied();
        assert_eq!(expected, Some(imp), "IMP de {label}");
        checked += 1;
    }
    let total = objc.total_methods();
    assert_eq!(
        syms.len(),
        total,
        "todos los métodos con símbolo deben aparecer"
    );
    checked
}

/// Firma comparable de los metadatos (independiente de direcciones).
fn signature(objc: &ObjcMetadata) -> BTreeSet<String> {
    let mut s = BTreeSet::new();
    for c in &objc.classes {
        s.insert(format!("class {} : {:?}", c.name, c.superclass));
        for (k, m) in c.all_methods() {
            s.insert(format!("{k}[{} {}] {}", c.name, m.name, m.types));
        }
        for i in &c.ivars {
            s.insert(format!(
                "ivar {}.{} {} {:?}",
                c.name, i.name, i.type_encoding, i.offset
            ));
        }
        for p in &c.properties {
            s.insert(format!("prop {}.{} {}", c.name, p.name, p.attributes));
        }
    }
    for c in &objc.categories {
        for (k, m) in c.all_methods() {
            s.insert(format!("{k}[{}({}) {}]", c.class_name, c.name, m.name));
        }
    }
    s
}

#[test]
fn sample_relative_methods() {
    let data = fixture("Sample_arm64_relative.dylib");
    let file = MachFile::open(&data).unwrap();
    let img = file.image(None).unwrap();
    assert_eq!(img.arch(), Arch::Arm64);
    assert_eq!(img.fixup_style, FixupStyle::ChainedFixups);
    assert!(img.diag.is_empty(), "{:?}", img.diag.items);

    let objc = parse_objc(&img);
    assert!(objc.diag.is_empty(), "{:?}", objc.diag.items);
    let names: Vec<&str> = objc.classes.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        ["RootObject", "AuthGateViewController", "NetworkClient"]
    );

    let gate = objc.class_by_name("AuthGateViewController").unwrap();
    assert!(gate.uses_relative_methods);
    assert_eq!(gate.superclass.as_deref(), Some("RootObject"));
    assert_eq!(gate.protocols, ["Validator"]);
    assert_eq!(gate.method_count(), 7);
    let begin = gate
        .instance_methods
        .iter()
        .find(|m| m.name == "beginInitialValidation")
        .unwrap();
    assert_eq!(begin.types, "v16@0:8");
    assert!(begin.selref.is_some());
    let ivars: Vec<(&str, Option<u32>)> = gate
        .ivars
        .iter()
        .map(|i| (i.name.as_str(), i.offset))
        .collect();
    assert_eq!(
        ivars,
        [
            ("_attempts", Some(8)),
            ("_handler", Some(16)),
            ("_timeout", Some(24))
        ]
    );
    assert_eq!(gate.properties.len(), 2);

    let root = objc.class_by_name("RootObject").unwrap();
    assert!(root.is_root && root.non_lazy && root.has_load());

    assert_eq!(objc.categories.len(), 1);
    assert_eq!(objc.categories[0].class_name, "AuthGateViewController");
    assert_eq!(objc.protocols[0].name, "Validator");
    assert_eq!(objc.protocols[0].methods.len(), 2);

    assert_eq!(assert_imps_match_symbols(&img, &objc), 12);
}

#[test]
fn absolute_relative_and_classic_agree() {
    let mut sigs = Vec::new();
    for f in [
        "Sample_arm64_chained.dylib",
        "Sample_arm64_relative.dylib",
        "Sample_arm64_classic.dylib",
    ] {
        let data = fixture(f);
        let img = MachFile::open(&data).unwrap().image(None).unwrap();
        let objc = parse_objc(&img);
        assert_imps_match_symbols(&img, &objc);
        sigs.push((f, signature(&objc)));
    }
    for w in sigs.windows(2) {
        assert_eq!(w[0].1, w[1].1, "{} vs {}", w[0].0, w[1].0);
    }
}

#[test]
fn classic_binds_resolve_imports() {
    let data = fixture("Sample_arm64_classic.dylib");
    let img = MachFile::open(&data).unwrap().image(None).unwrap();
    assert_eq!(img.fixup_style, FixupStyle::DyldInfoOpcodes);
    assert!(img.chained.is_none());
    let names: BTreeSet<&str> = img.binds.iter().map(|b| b.symbol.as_str()).collect();
    assert!(names.contains("_printf") && names.contains("__objc_empty_cache"));
    // El campo cache de cada class_t es un bind a _objc_empty_cache.
    let objc = parse_objc(&img);
    let c = &objc.classes[0];
    assert!(
        matches!(img.ptr(c.address + 16), Ptr::Import { ref name, .. } if name == "__objc_empty_cache")
    );
}

#[test]
fn chained_fixups_are_consistent() {
    let data = fixture("Stress_arm64_relative.dylib");
    let img = MachFile::open(&data).unwrap().image(None).unwrap();
    let ch = img.chained.as_ref().unwrap();
    assert!(ch.fixups.len() > 20_000);
    assert!(
        ch.segments.iter().any(|s| s.page_count > 1),
        "debe haber cadenas multi-página"
    );
    for f in &ch.fixups {
        match f.kind {
            FixupKind::Rebase { target, .. } => {
                assert!(
                    img.segment_containing(target).is_some(),
                    "rebase @ {:#x} → {target:#x} fuera de la imagen",
                    f.location
                )
            }
            FixupKind::Bind { import, .. } => assert!((import as usize) < ch.imports.len()),
        }
    }
    // ordenado y sin duplicados → búsqueda binaria válida
    assert!(ch.fixups.windows(2).all(|w| w[0].location < w[1].location));
}

#[test]
fn stress_external_superclasses_and_categories() {
    for f in ["Stress_arm64_relative.dylib", "Stress_arm64_classic.dylib"] {
        let data = fixture(f);
        let img = MachFile::open(&data).unwrap().image(None).unwrap();
        let objc = parse_objc(&img);
        assert!(objc.diag.is_empty(), "{f}: {:?}", objc.diag.items.first());
        assert_eq!(objc.classes.len(), 600, "{f}");
        let cls0 = objc.class_by_name("Cls0").unwrap();
        assert_eq!(cls0.superclass.as_deref(), Some("NSObject"));
        assert!(cls0.superclass_external);
        let ext: Vec<_> = objc
            .categories
            .iter()
            .filter(|c| c.class_name == "NSString")
            .collect();
        assert_eq!(ext.len(), 12);
        assert!(ext.iter().all(|c| c.class_external));
        let over: Vec<_> = objc
            .categories
            .iter()
            .filter(|c| c.name == "Over")
            .collect();
        assert_eq!(over.len(), 12);
        assert!(
            over.iter().all(|c| c.overrides.len() == 1),
            "{f}: overrides no detectados"
        );
        assert!(assert_imps_match_symbols(&img, &objc) > 6000);
    }
}

#[test]
fn fat_binary_selects_slices() {
    let data = fixture("Sample_fat.dylib");
    let file = MachFile::open(&data).unwrap();
    assert_eq!(file.archs(), [Arch::X86_64, Arch::Arm64]);
    assert_eq!(file.image(None).unwrap().arch(), Arch::Arm64); // preferida
    let x = file.image(Some(Arch::X86_64)).unwrap();
    assert_eq!(x.arch(), Arch::X86_64);
    assert!(x.fat_offset > 0);
    let objc = parse_objc(&x);
    assert_eq!(objc.classes.len(), 3);
    assert_imps_match_symbols(&x, &objc);
    assert!(file.image(Some(Arch::Armv7)).is_err());
}

#[test]
fn section_layout_is_validated() {
    let data = fixture("Stress_arm64_classic.dylib");
    let img = MachFile::open(&data).unwrap().image(None).unwrap();
    for s in img.sections() {
        if !s.is_zerofill() {
            assert!(
                u64::from(s.offset) + s.size <= data.len() as u64,
                "{}",
                s.full_name()
            );
            assert_eq!(
                img.va_to_offset(s.addr),
                Some(u64::from(s.offset)),
                "{}",
                s.full_name()
            );
        }
    }
}

// ----------------------------------------------------------------------
// Robustez: el parser no debe entrar en pánico con ningún input.
// ----------------------------------------------------------------------

struct XorShift(u64);
impl XorShift {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn parse_everything(data: &[u8]) {
    if let Ok(file) = MachFile::open(data) {
        for arch in file.archs() {
            if let Ok(img) = file.image(Some(arch)) {
                let objc = parse_objc(&img);
                let _ = objc.imp_names();
                let _ = img.ptr(img.base);
            }
        }
    }
}

fn fuzz(name: &str, rounds: u32, seed: u64) {
    let base = fixture(name);
    let mut rng = XorShift(seed);
    for round in 0..rounds {
        let mut d = base.clone();
        // Mutaciones concentradas en cabecera/load commands y __DATA (donde está ObjC).
        let n = 1 + (rng.next() % 24) as usize;
        for _ in 0..n {
            let region = rng.next() % 3;
            let pos = match region {
                0 => (rng.next() % 0x900) as usize,
                1 => 0xc000 + (rng.next() % 0x500) as usize,
                _ => (rng.next() as usize) % d.len(),
            };
            if let Some(b) = d.get_mut(pos) {
                *b = match rng.next() % 4 {
                    0 => 0xff,
                    1 => 0x00,
                    2 => *b ^ (1 << (rng.next() % 8)),
                    _ => rng.next() as u8,
                };
            }
        }
        // Conserva el magic para que la mutación llegue a los parsers profundos.
        if let (Some(dst), Some(src)) = (d.get_mut(..4), base.get(..4)) {
            dst.copy_from_slice(src);
        }
        if round % 10 == 0 {
            d.truncate(4 + (rng.next() as usize) % (d.len() - 4));
        }
        parse_everything(&d);
    }
}

#[test]
fn fuzz_mutations_never_panic() {
    fuzz("Sample_arm64_relative.dylib", 8000, 0x5eed_1234_abcd_ef01);
    fuzz("Sample_arm64_classic.dylib", 8000, 0x0bad_c0de_dead_beef);
    fuzz("Sample_arm64_chained.dylib", 4000, 0x1357_9bdf_2468_ace0);
    // ELF y PE (goblin + traducción al modelo común).
    fuzz("Native_arm64.so", 3000, 0x2468_1357_aaaa_5555);
    fuzz("Native_x86_64.so", 2000, 0x9999_1111_2222_3333);
    fuzz("Native_arm64.dll", 3000, 0x7777_8888_9999_0000);
    fuzz("Native_x64.dll", 2000, 0x1234_4321_abab_baba);
}

#[test]
fn truncation_never_panics() {
    let base = fixture("Sample_fat.dylib");
    for len in (0..base.len()).step_by(97) {
        parse_everything(&base[..len]);
    }
}
