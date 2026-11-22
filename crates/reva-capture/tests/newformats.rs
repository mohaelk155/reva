#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use reva_artifacts::Input;
use std::path::Path;

fn fx(p: &str) -> Input {
    Input::from_path(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/artifacts").join(p)).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn mitmproxy_flows() {
    let i = fx("flows.mitm");
    let t = reva_capture::http::tnetstring(&i.bytes, 0, 0);
    assert!(t.is_some(), "tnetstring");
    assert!(reva_capture::sniff_mitm(&i));
    let r = reva_capture::inspect_mitm(&i).unwrap_or_else(|e| panic!("{e}"));
    let s = serde_json::to_string(&r.data).unwrap_or_default();
    assert!(s.contains("api.reva.test"), "{s}");
    assert!(!s.contains("hunter2"), "contraseña sin redactar: {s}");
    assert!(!s.contains("secreto123"), "token sin redactar: {s}");
}

#[test]
fn ipa_and_deb() {
    let r = reva_capture::ios::inspect_ipa(&fx("RevaDemo.ipa")).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(r.kind, "ipa");
    assert!(r.data["loose_dylibs"].as_array().is_some_and(|a| !a.is_empty()), "{:#}", r.data);
    assert!(r.data["main_binary"]["slices"][0]["arch"].as_str().is_some(), "{:#}", r.data["main_binary"]);
    let d = reva_capture::ios::inspect_deb(&fx("kabratweak_1.0.2_iphoneos-arm64.deb")).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(d.data["control"]["Package"], "com.kabraxking.kabratweak");
    assert_eq!(d.data["jailbreak_layout"], "rootless (/var/jb)");
    let tw = &d.data["tweaks"][0];
    assert_eq!(tw["filter"]["bundles"][0], "com.apple.springboard");
    assert!(tw["hooking_library"].as_str().is_some_and(|l| l.contains("CydiaSubstrate")), "{tw:#}");
    let hooks = &tw["binary"]["slices"][0]["logos_hooks"];
    let s = hooks.to_string();
    assert!(s.contains("SpringBoard") && s.contains("-applicationDidFinishLaunching:"), "{hooks:#}");
    assert!(s.contains("-setLabelHidden:animated:"), "{hooks:#}");
    assert!(s.contains("+isValid"), "{hooks:#}");
    assert!(d.data["setuid"].as_array().is_some_and(|a| a.len() == 1));
    assert_eq!(d.data["maintainer_scripts"][0]["name"], "postinst");
}
