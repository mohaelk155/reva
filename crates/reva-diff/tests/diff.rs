//! Diff entre Audit_arm64 y Audit_v2_arm64 (cambios conocidos) y entre variantes de App.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::expect_used
)]

use reva_analysis::analyze;
use reva_diff::{diff, render, side_by_side, Side};
use reva_macho::objc::parse_objc;
use reva_macho::MachFile;
use std::path::PathBuf;

fn with_pair<T>(a: &str, b: &str, f: impl FnOnce(&Side, &Side) -> T) -> T {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let (da, db) = (
        std::fs::read(dir.join(a)).unwrap(),
        std::fs::read(dir.join(b)).unwrap(),
    );
    let (fa, fb) = (MachFile::open(&da).unwrap(), MachFile::open(&db).unwrap());
    let (ia, ib) = (fa.image(None).unwrap(), fb.image(None).unwrap());
    let (oa, ob) = (parse_objc(&ia), parse_objc(&ib));
    let (aa, ab) = (analyze(&ia, &oa), analyze(&ib, &ob));
    let sa = Side {
        img: &ia,
        objc: &oa,
        an: &aa,
        file: a.into(),
    };
    let sb = Side {
        img: &ib,
        objc: &ob,
        an: &ab,
        file: b.into(),
    };
    f(&sa, &sb)
}

#[test]
fn audit_v1_vs_v2_finds_every_planted_change() {
    with_pair("Audit_arm64", "Audit_v2_arm64", |a, b| {
        let r = diff(a, b);
        let s = &r.summary;
        assert_eq!((s.functions_a, s.functions_b), (22, 24));
        assert_eq!(s.removed, 0);
        let added: Vec<&str> = r.added.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(added, vec!["_telemetry_v2", "-[SecureStore wipeAll]"]);
        let changed: Vec<&str> = r.changed.iter().map(|p| p.a.name.as_str()).collect();
        assert!(
            changed.contains(&"_opaque") && changed.contains(&"_main"),
            "{changed:?}"
        );
        // Todo lo demás idéntico aunque TODAS las direcciones se movieron (+0x44…).
        assert_eq!(s.identical, 20);
        assert!(
            r.identical.iter().any(|p| p.a.addr != p.b.addr),
            "las direcciones cambian"
        );
        // Strings, clases y la clave.
        let sa: Vec<&str> = r.strings_added.iter().map(|x| x.value.as_str()).collect();
        assert!(sa.contains(&"https://api.audit-demo.com/v3/auth/login"));
        assert!(r
            .strings_removed
            .iter()
            .any(|x| x.value == "https://api.audit-demo.com/v2/auth/login"));
        assert_eq!(r.classes.len(), 1);
        assert_eq!(r.classes[0].methods_added, vec!["-wipeAll"]);
        let keys: Vec<(&str, &str)> = r
            .secrets
            .iter()
            .map(|x| (x.status, x.evidence.as_str()))
            .collect();
        assert_eq!(keys.len(), 2, "solo la clave cambia: {keys:?}");
        assert!(keys
            .iter()
            .any(|(st, e)| *st == "added" && e.starts_with("11 22 c1")));
        assert!(keys
            .iter()
            .any(|(st, e)| *st == "removed" && e.starts_with("9f 3a c1")));
        // Informes.
        for fmt in ["txt", "md", "html", "json"] {
            let t = render(&r, fmt).unwrap();
            assert!(t.contains("wipeAll"), "{fmt}");
        }
        assert!(render(&r, "pdf").is_err());
        // Lado a lado: las 3 instrucciones nuevas de _opaque y el resto igual.
        let (va, vb) = (
            a.an.resolve("_opaque").unwrap(),
            b.an.resolve("_opaque").unwrap(),
        );
        let sbs = side_by_side(a, va, b, vb).unwrap();
        let added = sbs.rows.iter().filter(|r| r.status == "added").count();
        let same = sbs.rows.iter().filter(|r| r.status == "same").count();
        assert_eq!(
            (added, same),
            (5, 6),
            "{:?}",
            sbs.rows.iter().map(|r| r.status).collect::<Vec<_>>()
        );
    });
}

#[test]
fn identical_code_matches_without_names() {
    // La versión stripped y sin function starts: emparejado por hash/llamadas, 100 % igual.
    with_pair("App_arm64", "App_arm64_stripped_nofs", |a, b| {
        let r = diff(a, b);
        assert_eq!(
            r.summary.changed + r.summary.added + r.summary.removed,
            0,
            "{:?}",
            r.summary
        );
        assert!((r.summary.similarity - 1.0).abs() < 1e-6);
        assert!(
            r.summary.by_method.get("hash").copied().unwrap_or(0)
                + r.summary.by_method.get("callgraph").copied().unwrap_or(0)
                >= 1
        );
    });
    // Mismo binario consigo mismo.
    with_pair("Graphs_arm64", "Graphs_arm64", |a, b| {
        let r = diff(a, b);
        assert_eq!(r.summary.identical, r.summary.functions_a);
        assert!(r.secrets.is_empty() && r.strings_added.is_empty());
    });
}
