#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::path::PathBuf;

fn p(n: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/artifacts")
        .join(n)
}

#[test]
fn every_fixture_is_detected_as_expected() {
    let expect = [
        ("demo.apk", "android_apk"),
        ("flutter_demo.apk", "flutter_apk"),
        ("classes.dex", "android_apk"),
        ("ClrLoader.dll", "dotnet"),
        ("Python.Runtime.dll", "dotnet"),
        ("dotnet_singlefile.exe", "dotnet_bundle"),
        ("win_imports.exe", "pe_imports"),
        ("win_signed.exe", "pe_certificates"),
        ("traffic.pcap", "pcap"),
        ("traffic.pcapng", "pcap"),
        ("session.har", "har"),
        ("fiddler.saz", "saz"),
        ("i2c_capture.sr", "sigrok"),
        ("trace.strace", "strace"),
        ("procmon.csv", "procmon"),
        ("router_fw.bin", "firmware"),
        ("electron_app/resources/app.asar", "asar"),
        ("RevaDemo.app/Info.plist", "plist"),
        ("RevaDemo.app/embedded.mobileprovision", "mobileprovision"),
        ("sample.wasm", "wasm"),
        ("tiny.gguf", "gguf"),
        ("go_hello.elf", "go_binary"),
    ];
    for (f, k) in expect {
        let i = reva_artifacts::Input::from_path(&p(f)).unwrap();
        assert_eq!(
            reva_inspect::detect(&i),
            Some(k),
            "{f}: candidatos {:?}",
            reva_inspect::candidates(&i)
        );
    }
}

#[test]
fn directories() {
    for (d, k) in [
        ("RevaDemo.app", "apple_bundle"),
        ("electron_app", "javascript_application"),
        ("website", "website"),
        ("install_demo", "installation"),
    ] {
        let r = reva_inspect::inspect_path(&p(d), None).unwrap();
        assert_eq!(r.kind, k, "{d}");
        assert!(!r.summary.is_empty());
    }
    let r = reva_inspect::inspect_path(&p("install_demo"), None).unwrap();
    assert_eq!(r.data["by_kind"]["dotnet"], 1);
    assert_eq!(r.data["by_kind"]["asar"], 1);
}

#[test]
fn every_file_kind_inspects_its_fixture_within_budget() {
    // 5 MB < ~5 s: el binario más grande de fixtures, con su formato.
    let t = std::time::Instant::now();
    let r = reva_inspect::inspect_path(&p("Python.Runtime.dll"), None).unwrap();
    assert!(r.summary.contains("3920 métodos"));
    let g = reva_inspect::inspect_path(&p("go_hello.elf"), None).unwrap();
    assert_eq!(g.kind, "go_binary");
    assert!(t.elapsed().as_secs() < 5);
}
