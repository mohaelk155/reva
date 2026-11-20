//! Tests de integración del exportador sobre el fixture "App".
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::expect_used
)]

use reva_analysis::analyze;
use reva_export::{build, render, ExportDoc, Format, Options, Selection};
use reva_macho::objc::parse_objc;
use reva_macho::MachFile;
use std::collections::HashSet;
use std::path::PathBuf;

fn export(fixture: &str, sel: Selection, depth: u32) -> ExportDoc {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(fixture);
    let data = std::fs::read(p).unwrap();
    let file = MachFile::open(&data).unwrap();
    let img = file.image(None).unwrap();
    let objc = parse_objc(&img);
    let a = analyze(&img, &objc);
    build(
        &img,
        &objc,
        &a,
        fixture,
        &Options {
            selection: sel,
            depth,
            ..Default::default()
        },
    )
}

fn names(d: &ExportDoc) -> Vec<(&str, u32)> {
    d.functions
        .iter()
        .map(|f| (f.name.as_str(), f.depth))
        .collect()
}

fn text(d: &ExportDoc, f: Format) -> String {
    let mut v = Vec::new();
    render(d, f, &mut v).unwrap();
    String::from_utf8(v).unwrap()
}

#[test]
fn class_selection_and_depth() {
    let d0 = export(
        "App_arm64",
        Selection::Class("AuthGateViewController".into()),
        0,
    );
    assert_eq!(d0.roots.len(), 4);
    assert_eq!(d0.functions.len(), 4);
    assert!(d0
        .functions
        .iter()
        .all(|f| f.depth == 0 && f.name.starts_with("-[AuthGateViewController ")));

    let d1 = export(
        "App_arm64",
        Selection::Class("AuthGateViewController".into()),
        1,
    );
    let n = names(&d1);
    for want in [
        "_classify",
        "_checksum",
        "+[NetworkClient shared]",
        "-[NetworkClient sendRequest:]",
        "-[NetworkClient fetchConfig]",
    ] {
        assert!(n.contains(&(want, 1)), "falta {want} en {n:?}");
    }
    // Los métodos alcanzados por objc_msgSend cuentan como dependencias (vía IMP resuelto).
    let send = d1
        .functions
        .iter()
        .find(|f| f.name == "-[NetworkClient sendRequest:]")
        .unwrap();
    assert_eq!(
        d1.index().name_of(send.via.unwrap()),
        "-[AuthGateViewController beginInitialValidation]"
    );
    // Los imports no se exportan como funciones, pero se listan.
    assert!(d1.imports.iter().any(|i| i.name == "_printf"));
    assert!(d1.selectors.contains(&"sendRequest:".to_string()));
    assert!(!d1.selectors.iter().any(|s| s.contains('+')));
}

#[test]
fn prefix_contains_range_names() {
    let p = export("App_arm64", Selection::Prefix("-[NetworkClient".into()), 0);
    assert_eq!(
        names(&p),
        [
            ("-[NetworkClient sendRequest:]", 0),
            ("-[NetworkClient fetchConfig]", 0)
        ]
    );
    let c = export("App_arm64", Selection::Contains("NetworkClient".into()), 0);
    assert_eq!(c.functions.len(), 3);
    let r = export(
        "App_arm64",
        Selection::Range {
            start: 0x1_0000_4000,
            end: 0x1_0000_4114,
        },
        0,
    );
    assert_eq!(r.functions.len(), 4);
    let none = export("App_arm64", Selection::Prefix("-[NoExiste".into()), 3);
    assert!(none.roots.is_empty() && none.functions.is_empty());
}

#[test]
fn thunks_do_not_consume_depth() {
    // _main → _helper_thunk (nivel 1) → _classify: el thunk se sigue sin gastar nivel.
    let d = export("App_arm64", Selection::Names(vec!["_main".into()]), 1);
    let n = names(&d);
    assert!(n.contains(&("_helper_thunk", 1)), "{n:?}");
    assert!(n.contains(&("_classify", 1)), "{n:?}");
}

#[test]
fn resolved_values_and_strings() {
    let d = export(
        "App_arm64",
        Selection::Prefix("-[NetworkClient sendRequest:]".into()),
        0,
    );
    let f = &d.functions[0];
    assert!(f
        .strings
        .iter()
        .any(|s| s.value == "https://api.example.com/v1/validate" && s.category == "url"));
    let g = f.data.iter().find(|x| x.name == "_gCounter").unwrap();
    assert!(g.access.contains("read") && g.access.contains("write"));
    assert!(g.value.contains("zerofill"));
    let b = export(
        "App_arm64",
        Selection::Prefix("-[AuthGateViewController beginInitialValidation]".into()),
        0,
    );
    let bf = &b.functions[0];
    assert!(bf
        .data
        .iter()
        .any(|x| x.name == "selRef_shared" && x.value == "sel \"shared\""));
    assert!(bf
        .data
        .iter()
        .any(|x| x.name == "classRef_NetworkClient" && x.value == "class NetworkClient"));
    assert_eq!(bf.msgsends.iter().filter(|m| m.imp.is_some()).count(), 5);
}

#[test]
fn renderers_are_deterministic() {
    for f in [Format::Txt, Format::Markdown, Format::Json, Format::Html] {
        let a = text(&export("App_arm64", Selection::All, 0), f);
        let b = text(&export("App_arm64", Selection::All, 0), f);
        assert_eq!(a, b, "{f:?} no determinista");
        assert!(a.len() > 1000);
    }
}

fn ids_and_links(html: &str, id_attr: &str, link_attr: &str) -> (HashSet<String>, Vec<String>) {
    let grab = |pat: &str| -> Vec<String> {
        html.match_indices(pat)
            .filter_map(|(i, _)| {
                html.get(i + pat.len()..)?
                    .split('"')
                    .next()
                    .map(str::to_string)
            })
            .collect()
    };
    (grab(id_attr).into_iter().collect(), grab(link_attr))
}

#[test]
fn markdown_and_html_links_resolve() {
    let d = export("App_arm64", Selection::All, 0);
    let md = text(&d, Format::Markdown);
    let (anchors, links) = ids_and_links(&md, "<a id=\"", "](#");
    // en md el enlace termina en ')' — normalizamos
    let links: Vec<String> = links
        .iter()
        .map(|l| l.split(')').next().unwrap_or("").to_string())
        .collect();
    assert!(!links.is_empty());
    for l in &links {
        assert!(anchors.contains(l), "md: enlace roto #{l}");
    }
    let html = text(&d, Format::Html);
    let (ids, hrefs) = ids_and_links(&html, " id=\"", "href=\"#");
    assert!(hrefs.len() > 50);
    for h in &hrefs {
        assert!(ids.contains(h), "html: href roto #{h}");
    }
    for (open, close) in [
        ("<section", "</section>"),
        ("<pre>", "</pre>"),
        ("<table>", "</table>"),
        ("<ul", "</ul>"),
    ] {
        assert_eq!(
            html.matches(open).count(),
            html.matches(close).count(),
            "{open} desequilibrado"
        );
    }
    assert!(!html.contains("<script>alert"), "sin inyección");
}

#[test]
fn json_roundtrip() {
    let d = export(
        "App_arm64",
        Selection::Class("AuthGateViewController".into()),
        2,
    );
    let v: serde_json::Value = serde_json::from_str(&text(&d, Format::Json)).unwrap();
    let funcs = v["functions"].as_array().unwrap();
    assert_eq!(funcs.len(), d.functions.len());
    let addrs: HashSet<u64> = funcs
        .iter()
        .map(|f| f["address"].as_u64().unwrap())
        .collect();
    for r in v["roots"].as_array().unwrap() {
        assert!(addrs.contains(&r.as_u64().unwrap()));
    }
    for f in funcs {
        let (s, e) = (f["address"].as_u64().unwrap(), f["end"].as_u64().unwrap());
        for l in f["lines"].as_array().unwrap() {
            if l["mnemonic"].as_str().is_some_and(|m| !m.is_empty()) {
                let a = l["addr"].as_u64().unwrap();
                assert!(a >= s && a < e);
            }
        }
    }
}

#[test]
fn html_escaping() {
    assert_eq!(
        reva_export::render::esc("<a href=\"x\">&'"),
        "&lt;a href=&quot;x&quot;&gt;&amp;&#39;"
    );
    assert_eq!(
        Selection::Prefix("-[Auth Gate".into()).slug(),
        "-_Auth_Gate"
    );
    assert_eq!(Selection::Prefix("///".into()).slug(), "export");
}

#[test]
fn export_all_stress() {
    let d = export("Stress_arm64_relative.dylib", Selection::All, 0);
    assert_eq!(d.functions.len(), d.binary.functions_total);
    assert!(d.functions.len() > 6000);
    let t = text(&d, Format::Txt);
    assert!(t.lines().count() > 40_000);
}
