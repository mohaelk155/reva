//! Tests de integración del análisis sobre el fixture "App" y sus variantes.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::expect_used
)]

use reva_analysis::{analyze, Analysis, FuncSource, Receiver, StringCategory, XrefKind};
use reva_macho::objc::parse_objc;
use reva_macho::MachFile;
use std::collections::BTreeMap;
use std::path::PathBuf;

fn load(name: &str) -> Vec<u8> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name);
    std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

fn run(name: &str) -> (Vec<u8>, Analysis) {
    let data = load(name);
    let a = {
        let file = MachFile::open(&data).unwrap();
        let img = file.image(None).unwrap();
        let objc = parse_objc(&img);
        analyze(&img, &objc)
    };
    (data, a)
}

fn fstart(a: &Analysis, name: &str) -> u64 {
    a.functions
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("no está {name}"))
        .start
}

#[test]
fn functions_identical_across_variants() {
    let mut sets = BTreeMap::new();
    for v in [
        "App_arm64",
        "App_arm64_classic",
        "App_arm64_stripped",
        "App_arm64_stripped_nofs",
    ] {
        let (_, a) = run(v);
        let starts: Vec<(u64, u64, usize)> = a
            .functions
            .iter()
            .map(|f| (f.start, f.end, f.blocks.len()))
            .collect();
        assert_eq!(starts.len(), 15, "{v}");
        assert!(
            a.coverage.holes.is_empty(),
            "{v}: huecos {:?}",
            a.coverage.holes
        );
        assert!((a.coverage.percent() - 100.0).abs() < 1e-9, "{v}");
        sets.insert(v, starts);
    }
    let first = sets.values().next().unwrap().clone();
    for (v, s) in &sets {
        assert_eq!(s, &first, "{v} difiere");
    }
}

#[test]
fn stripped_without_function_starts_recovers_static_functions() {
    let (_, a) = run("App_arm64_stripped_nofs");
    let fatal = a
        .functions
        .iter()
        .find(|f| f.noreturn && f.name.starts_with("sub_"))
        .unwrap();
    assert_eq!(fatal.source, FuncSource::Call);
    // Los métodos se nombran desde los metadatos ObjC aunque no haya símbolos.
    assert!(a.functions.iter().any(
        |f| f.name == "-[AuthGateViewController validate:]" && f.source == FuncSource::ObjcImp
    ));
}

#[test]
fn noreturn_thunks_and_jump_tables() {
    let (_, a) = run("App_arm64");
    let by = |n: &str| a.functions.iter().find(|f| f.name == n).unwrap();
    assert!(by("_fatal").noreturn);
    assert!(by("-[AuthGateViewController lockOut]").noreturn);
    assert!(!by("_main").noreturn);
    assert_eq!(by("_helper_thunk").thunk_to, Some(fstart(&a, "_classify")));
    let d = by("_dispatch");
    assert_eq!(d.jump_tables.len(), 1);
    let jt = &d.jump_tables[0];
    assert!(jt.bounded);
    assert_eq!(jt.entry_size, 1);
    // 12 casos (0..=11): 11 destinos distintos (el 11 comparte bloque) — todos dentro de la función.
    assert!(jt.targets.len() >= 10, "{:?}", jt.targets);
    assert!(jt.targets.iter().all(|t| d.contains(*t)));
    // El bloque tras `fatal()` no continúa (llamada noreturn).
    let main = by("_main");
    assert!(main
        .blocks
        .iter()
        .any(|b| b.kind == reva_analysis::BlockEnd::NoReturnCall));
}

#[test]
fn objc_msgsend_resolution() {
    let (_, a) = run("App_arm64");
    let labels: Vec<(&str, bool)> = a
        .msgsends
        .iter()
        .map(|m| (m.label.as_str(), m.imp.is_some()))
        .collect();
    for (want, resolved) in [
        ("+[AuthGateViewController alloc]", false),
        ("-[AuthGateViewController initWithUnlockHandler:]", true),
        ("-[AuthGateViewController beginInitialValidation]", true),
        ("+[NetworkClient shared]", true),
        ("-[NetworkClient sendRequest:]", true),
        ("-[NetworkClient fetchConfig]", true),
        ("-[AuthGateViewController validate:]", true),
        ("-[AuthGateViewController lockOut]", true),
        ("-[super(NSObject) init]", false),
    ] {
        assert!(
            labels.contains(&(want, resolved)),
            "falta {want} (resuelto={resolved}) en {labels:?}"
        );
    }
    // self vía x19 en beginInitialValidation
    let v = a
        .msgsends
        .iter()
        .find(|m| m.label == "-[AuthGateViewController validate:]")
        .unwrap();
    assert_eq!(
        v.receiver,
        Receiver::SelfInstance("AuthGateViewController".into())
    );
    // selector stubs (objc_msgSend$sel): resueltos por implementador único
    let stubs = fstart(&a, "_call_via_selector_stubs");
    let via: Vec<_> = a
        .msgsends
        .iter()
        .filter(|m| a.function_containing(m.call).map(|f| f.start) == Some(stubs))
        .collect();
    assert_eq!(via.len(), 2);
    assert!(via.iter().all(|m| m.imp.is_some() && m.by_unique_impl));
    // xrefs ObjcMsgSend hacia el IMP
    let begin = fstart(&a, "-[AuthGateViewController beginInitialValidation]");
    assert_eq!(
        a.xrefs_to(begin)
            .iter()
            .filter(|x| x.kind == XrefKind::ObjcMsgSend)
            .count(),
        2
    );
}

#[test]
fn strings_and_xrefs() {
    let (_, a) = run("App_arm64");
    let url = a
        .strings
        .iter()
        .find(|s| s.value == "https://api.example.com/v1/validate")
        .unwrap();
    assert_eq!(url.category, StringCategory::Url);
    let refs = a.string_xrefs(url);
    assert_eq!(refs.len(), 1);
    assert_eq!(
        a.function_containing(refs[0].from).unwrap().name,
        "-[NetworkClient sendRequest:]"
    );

    let cf = a
        .strings
        .iter()
        .find(|s| s.kind == reva_analysis::StringKind::CFString)
        .unwrap();
    assert!(cf.value.contains("strict"));
    assert_eq!(
        a.function_containing(a.string_xrefs(cf)[0].from)
            .unwrap()
            .name,
        "-[NetworkClient fetchConfig]"
    );

    let b64 = a
        .strings
        .iter()
        .find(|s| s.value.starts_with("c2VjcmV0"))
        .unwrap();
    assert_eq!(b64.category, StringCategory::Base64);
    assert_eq!(
        a.function_containing(a.string_xrefs(b64)[0].from)
            .unwrap()
            .name,
        "-[AuthGateViewController validate:]"
    );

    // Los nombres de clase/encodings fundidos en __cstring se reclasifican.
    assert!(a
        .strings
        .iter()
        .any(|s| s.value == "NetworkClient" && s.category == StringCategory::ClassName));
    assert!(a
        .strings
        .iter()
        .any(|s| s.value == "v16@0:8" && s.category == StringCategory::TypeEncoding));
}

#[test]
fn ivar_accesses_are_annotated() {
    let (_, a) = run("App_arm64");
    let validate = a
        .functions
        .iter()
        .find(|f| f.name == "-[AuthGateViewController validate:]")
        .unwrap();
    let acc: Vec<&String> = a
        .ivar_accesses
        .iter()
        .filter(|(pc, _)| validate.contains(**pc))
        .map(|(_, v)| v)
        .collect();
    assert!(
        acc.iter().any(|v| v.starts_with("self->_attempts")),
        "{acc:?}"
    );
    assert!(acc.iter().any(|v| v.contains("(escritura)")));
}

#[test]
fn stubs_are_named() {
    let (_, a) = run("App_arm64");
    let names: Vec<&str> = a.stubs.iter().map(|s| s.name.as_str()).collect();
    for n in [
        "_puts",
        "_printf",
        "_abort",
        "_exit",
        "_objc_msgSend",
        "_objc_msgSendSuper2",
        "_objc_msgSend$lockOut",
    ] {
        assert!(names.contains(&n), "{n} no está en {names:?}");
    }
    let (_, c) = run("App_arm64_classic");
    let cn: Vec<&str> = c.stubs.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, cn, "stubs con binds clásicos deben coincidir");
}

#[test]
fn stress_functions_match_symbols() {
    let data = load("Stress_arm64_relative.dylib");
    let file = MachFile::open(&data).unwrap();
    let img = file.image(None).unwrap();
    let objc = parse_objc(&img);
    let a = analyze(&img, &objc);
    let text_syms = img
        .symbols
        .iter()
        .filter(|s| s.name.starts_with("-[") || s.name.starts_with("+["))
        .count();
    assert_eq!(a.functions.len(), text_syms);
    assert!(a.coverage.holes.is_empty());
    // Ninguna función solapa con otra.
    for w in a.functions.windows(2) {
        assert!(w[0].end <= w[1].start, "{} solapa {}", w[0].name, w[1].name);
    }
}

struct XorShift(u64);
impl XorShift {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

#[test]
fn fuzz_analysis_never_panics() {
    let base = load("App_arm64");
    let mut rng = XorShift(0xfeed_face_cafe_beef);
    for round in 0..1500 {
        let mut d = base.clone();
        for _ in 0..1 + rng.next() % 16 {
            // Mutaciones en __text, __const, __DATA y load commands.
            let pos = match rng.next() % 4 {
                0 => 0x4000 + (rng.next() % 0x700) as usize,
                1 => 0x8000 + (rng.next() % 0x100) as usize,
                2 => 0xc000 + (rng.next() % 0x400) as usize,
                _ => (rng.next() % 0x800) as usize,
            };
            if let Some(b) = d.get_mut(pos.max(4)) {
                *b = rng.next() as u8;
            }
        }
        if round % 25 == 0 {
            d.truncate(4 + rng.next() as usize % (d.len() - 4));
        }
        if let Ok(file) = MachFile::open(&d) {
            if let Ok(img) = file.image(None) {
                let objc = parse_objc(&img);
                let a = analyze(&img, &objc);
                for f in a.functions.iter().take(5) {
                    let _ = reva_analysis::listing::function_lines(&img, &a, f);
                }
            }
        }
    }
}
