#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use reva_core::evidence::Status;
use reva_engine::Session;
use std::path::PathBuf;

fn open(f: &str) -> Session {
    Session::open(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures")
            .join(f),
        None,
    )
    .unwrap()
}

#[test]
fn call_graph_and_paths() {
    let s = open("App_arm64");
    let g = reva_insight::graph::call_graph(&s, Some("_main"), 3, "callees", 500).unwrap();
    let names: Vec<&str> = g.result["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|n| n["name"].as_str())
        .collect();
    assert!(names.contains(&"_main"));
    assert!(g.result["edges"].as_array().unwrap().len() >= 2);
    let whole = reva_insight::graph::call_graph(&s, None, 0, "both", 10_000).unwrap();
    assert!(whole.result["nodes"].as_array().unwrap().len() >= 15);
    let p = reva_insight::graph::call_paths(&s, "_main", "-[AuthGateViewController lockOut]", 8, 5)
        .unwrap();
    let paths = p.result["paths"].as_array().unwrap();
    assert!(!paths.is_empty(), "{}", p.result);
    let first = &paths[0]["steps"];
    assert_eq!(first[0]["name"], "_main");
    assert_eq!(
        first[first.as_array().unwrap().len() - 1]["name"],
        "-[AuthGateViewController lockOut]"
    );
    assert!(first[0]["call_site"].is_string());
    let b = reva_insight::graph::build_call_path(&s, "_abort", 10, 10).unwrap();
    assert!(!b.result["paths"].as_array().unwrap().is_empty());
}

#[test]
fn feature_ui_and_values() {
    let s = open("App_arm64");
    let f = reva_insight::graph::trace_feature(&s, "validate", 2, 200).unwrap();
    let fns: Vec<&str> = f.result["functions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|x| x["name"].as_str())
        .collect();
    assert!(fns.iter().any(|n| n.contains("validate")), "{fns:?}");
    assert!(f.result["seeds"]
        .as_array()
        .unwrap()
        .iter()
        .any(|x| x["kind"] == "string"));
    let ui = reva_insight::graph::trace_ui_action(&s, "lockOut", 2).unwrap();
    assert_eq!(
        ui.result["handlers"][0]["method"],
        "-[AuthGateViewController lockOut]"
    );
    assert!(ui.result["handlers"][0]["strings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|x| x == "Too many attempts, locking out"));
    let a = open("Audit_arm64");
    let v = reva_insight::values::trace_native_values(&a, "_CCCrypt", 10, true).unwrap();
    let sites = v.result["call_sites"].as_array().unwrap();
    assert!(!sites.is_empty());
    assert!(sites[0]["static_arguments"]["x0"].is_object());
    assert!(sites[0]["emulation"].is_object());
    let p = reva_insight::values::trace_native_values(&s, "_printf", 10, false).unwrap();
    assert!(
        p.result["call_sites"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["static_arguments"]["x0"]["resolved"]
                .as_str()
                .is_some_and(|r| r.contains("POST"))),
        "{}",
        p.result
    );
}

#[test]
fn comparisons() {
    let a = open("Audit_arm64");
    let b = open("Audit_v2_arm64");
    let c =
        reva_insight::compare::compare_functions(&a, "_xor_decrypt", &b, "_xor_decrypt").unwrap();
    assert!(["equivalent", "different", "unknown"].contains(&c.result["verdict"].as_str().unwrap()));
    assert!(c.result["dimensions"]["instructions"]["status"].is_string());
    let d = reva_insight::compare::compare_functions(
        &a,
        "-[SecureStore saveToken:]",
        &a,
        "-[SecureStore loadToken]",
    )
    .unwrap();
    assert_eq!(d.result["verdict"], "different");
    let m = reva_insight::compare::match_functions(&a, &b, 0, 100);
    assert!(m.result["pairs"].as_array().unwrap().len() >= 20);
    assert_eq!(m.result["unmatched_b"], 2);
    let ch = reva_insight::compare::find_changed_behavior(&a, &b, 100);
    let kinds: Vec<&str> = ch.result["changes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|x| x["kind"].as_str())
        .collect();
    assert!(
        kinds.contains(&"function_added") || kinds.contains(&"function_changed"),
        "{}",
        ch.result
    );
    let fx = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/artifacts");
    let ca = reva_insight::compare::compare_artifacts(
        &fx.join("ClrLoader.dll"),
        &fx.join("Python.Runtime.dll"),
        None,
        500,
    )
    .unwrap();
    assert_eq!(ca.result["a"]["kind"], "dotnet");
    assert!(ca.result["differences"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["path"].as_str().unwrap().contains("assembly")));
    let same = reva_insight::compare::compare_artifacts(
        &fx.join("tiny.gguf"),
        &fx.join("tiny.gguf"),
        None,
        50,
    )
    .unwrap();
    assert_eq!(same.result["identical_bytes"], true);
    assert!(same.result["differences"].as_array().unwrap().is_empty());
    assert_eq!(same.coverage.status, Status::Complete);
}

#[test]
fn unknowns_and_providers() {
    let a = open("Audit_arm64");
    let u = reva_insight::unknowns::residual_unknowns(&a, &[], 50);
    assert!(u.result["unknowns"]
        .as_array()
        .unwrap()
        .iter()
        .any(|x| x["kind"] == "code_coverage"));
    let p = reva_insight::providers::list();
    assert_eq!(p.as_array().unwrap().len(), 5);
    assert!(p
        .as_array()
        .unwrap()
        .iter()
        .all(|x| x["remediation"]["action"].is_string()));
    let fx = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/artifacts/hello_hardened.elf");
    match reva_insight::providers::disassemble(
        "objdump",
        &fx,
        Some("main"),
        std::time::Duration::from_secs(20),
        1 << 20,
    ) {
        Ok(v) => assert!(v["output"].as_str().unwrap().contains("main")),
        Err(e) => assert!(e.starts_with("provider_missing")),
    }
    let e = reva_insight::providers::disassemble(
        "ida",
        &fx,
        None,
        std::time::Duration::from_secs(1),
        10,
    )
    .unwrap_err();
    assert!(e.starts_with("provider_missing") || e.starts_with("capability_unavailable"));
}
