//! ANALIZAR TODO sobre el fixture "Audit" (protecciones conocidas) y el resto de fixtures.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::expect_used
)]

use reva_analysis::analyze;
use reva_audit::report::{render, Format};
use reva_audit::{AuditReport, Event, Severity, Stage};
use reva_macho::objc::parse_objc;
use reva_macho::MachFile;
use std::path::PathBuf;
use std::sync::Mutex;

fn audit(name: &str) -> (AuditReport, Vec<Event>) {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name);
    let data = std::fs::read(&p).unwrap();
    let file = MachFile::open(&data).unwrap();
    let img = file.image(None).unwrap();
    let objc = parse_objc(&img);
    let a = analyze(&img, &objc);
    let events = Mutex::new(Vec::new());
    let r = reva_audit::run(&img, &objc, &a, name, &|e| events.lock().unwrap().push(e));
    (r, events.into_inner().unwrap())
}

fn has(r: &AuditReport, id: &str, needle: &str) -> bool {
    r.findings().any(|f| {
        f.id == id
            && (f.title.contains(needle)
                || f.detail.contains(needle)
                || f.evidence.iter().any(|e| e.text.contains(needle)))
    })
}

#[test]
fn audit_fixture_detects_every_planted_technique() {
    let (r, _) = audit("Audit_arm64");
    let expect = [
        ("strings.xor", "https://secret.example.com"),
        ("strings.secret", "\"role\":\"admin\""),
        ("crypto.constant", "AES"),
        ("crypto.constant", "SHA-256"),
        ("crypto.key", "_kEmbeddedKey"),
        ("crypto.key", "_kIV"),
        (
            "crypto.scheme",
            "AES-CBC + PKCS7, clave de 32 bytes (AES-256)",
        ),
        ("crypto.pem", "BEGIN PUBLIC KEY"),
        ("network.pinning", "SecTrustEvaluateWithError"),
        ("persistence.keychain", "SecItemAdd"),
        ("control.swizzle", "+[Swizzler load]"),
        ("control.antidebug", "sysctlbyname"),
        ("control.hidden_imports", "ptrace"),
        ("control.hidden_imports", "frida_agent_main"),
        ("control.inline_syscall", "syscall 26 (ptrace)"),
        ("control.jailbreak", "/Applications/Cydia.app"),
        ("control.image_enum", "_dyld_get_image_name"),
        ("control.memprotect", "mprotect"),
        ("obfuscation.cff", "_flattened"),
        ("obfuscation.xor_routine", "_xor_decrypt"),
        (
            "obfuscation.xor_routine",
            "emulado desde _main+0x40 → \"https://secret.example.com\"",
        ),
        ("obfuscation.opaque", "_opaque_guard"),
        ("obfuscation.udf", "udf #0x4242"),
        ("obfuscation.thunk_chains", "_thunk_a"),
        ("obfuscation.interleaved", "__vdata"),
        ("classes.load", "+[Swizzler load]"),
        ("resources.embedded", "PNG"),
    ];
    let missing: Vec<_> = expect.iter().filter(|(id, n)| !has(&r, id, n)).collect();
    assert!(missing.is_empty(), "faltan: {missing:?}");
    // Cada hallazgo de protección lleva cómo deshacerlo; todos llevan evidencia o dirección.
    for f in r.findings() {
        assert!(
            f.address.is_some()
                || !f.evidence.is_empty()
                || f.id.starts_with("format.")
                || f.id.starts_with("symbols."),
            "sin evidencia: {}",
            f.id
        );
        if f.stage == Stage::Obfuscation && f.severity >= Severity::Medium {
            assert!(f.undo.is_some(), "{} sin undo", f.id);
        }
    }
    // Red: endpoints, IP y protocolo.
    let net = r.stage(Stage::Network).unwrap();
    let endpoints = &net
        .tables
        .iter()
        .find(|t| t.title == "Mapa de endpoints")
        .unwrap()
        .rows;
    let vals: Vec<&str> = endpoints.iter().map(|row| row[0].text.as_str()).collect();
    for v in [
        "https://api.audit-demo.com/v2/auth/login",
        "wss://ws.audit-demo.com/live",
        "203.0.113.77:9001",
        "telemetry.audit-demo.net",
    ] {
        assert!(vals.contains(&v), "falta endpoint {v}: {vals:?}");
    }
    assert!(r.score.value >= 8.0, "puntuación {}", r.score.value);
    assert_eq!(r.summary.len(), 5);
    // Sin falsos positivos de XOR (solo la URL oculta).
    assert_eq!(r.findings().filter(|f| f.id == "strings.xor").count(), 1);
}

#[test]
fn events_cover_all_14_stages_in_order_of_number() {
    let (r, ev) = audit("Audit_arm64");
    assert_eq!(r.stages.len(), 14);
    for (i, s) in r.stages.iter().enumerate() {
        assert_eq!(s.number as usize, i + 1);
    }
    let started = ev
        .iter()
        .filter(|e| matches!(e, Event::Started { .. }))
        .count();
    let finished = ev
        .iter()
        .filter(|e| matches!(e, Event::Finished { .. }))
        .count();
    assert_eq!((started, finished), (14, 14));
    assert!(ev.iter().any(|e| matches!(e, Event::Finding { .. })));
}

#[test]
fn clean_fixtures_score_low_and_never_panic() {
    for name in [
        "Sample_arm64_chained.dylib",
        "Sample_arm64_classic.dylib",
        "Sample_fat.dylib",
        "App_arm64",
        "App_arm64_classic",
        "App_arm64_stripped_nofs",
        "Stress_arm64_relative.dylib",
    ] {
        let (r, _) = audit(name);
        assert!(
            r.score.value <= 3.0,
            "{name}: {} {:?}",
            r.score.value,
            r.score.reasons
        );
        assert!(
            !r.findings().any(|f| f.id == "strings.xor"),
            "{name}: XOR falso positivo"
        );
        assert!(
            !r.findings().any(|f| f.id == "obfuscation.cff"),
            "{name}: CFF falso positivo"
        );
    }
    let (r, _) = audit("App_arm64_stripped_nofs");
    assert!(r.findings().any(|f| f.id == "symbols.stripped"));
}

#[test]
fn reports_render_in_every_format() {
    let (r, _) = audit("Audit_arm64");
    for f in [Format::Markdown, Format::Html, Format::Json, Format::Txt] {
        let mut out = Vec::new();
        render(&r, f, &mut out).unwrap();
        let s = String::from_utf8(out).unwrap();
        assert!(s.contains("secret.example.com"), "{f:?}");
        if f == Format::Json {
            let v: serde_json::Value = serde_json::from_str(&s).unwrap();
            assert_eq!(v["stages"].as_array().unwrap().len(), 14);
        }
        if f == Format::Html {
            assert!(s.starts_with("<!DOCTYPE html>") && s.ends_with("</html>\n"));
            assert!(!s.contains("<script"));
        }
    }
}

#[test]
fn english_report_has_no_spanish_presentation() {
    use reva_core::i18n::{with_lang, Lang};
    let (r, _) = with_lang(Lang::En, || audit("Audit_arm64"));
    assert!(
        r.summary.iter().any(|s| s.starts_with("What it is:")),
        "{:?}",
        r.summary
    );
    assert!(r
        .stages
        .iter()
        .any(|s| s.title == "Cryptography and secrets"));
    assert!(has(
        &r,
        "obfuscation.xor_routine",
        "emulated from _main+0x40 → \"https://secret.example.com\""
    ));
    let mut md = Vec::new();
    with_lang(Lang::En, || {
        reva_audit::report::render(&r, reva_audit::report::Format::Markdown, &mut md)
    })
    .unwrap();
    let md = String::from_utf8(md).unwrap();
    assert!(md.contains("# Analysis report"), "{md}");
    let spanish = [
        "hallazgos",
        "Resumen ejecutivo",
        " de ",
        "Cómo deshacerlo",
        "sin referencias",
    ];
    for w in spanish {
        assert!(
            !md.contains(w),
            "texto en español en el informe inglés: {w}"
        );
    }
    // Y en español (por defecto) sigue igual.
    let (r, _) = audit("Audit_arm64");
    assert!(r.summary.iter().any(|s| s.starts_with("Qué es:")));
}
