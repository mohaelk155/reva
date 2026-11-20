//! Emulación de funciones reales de los fixtures, comparada con la ejecución nativa
//! del mismo C (valores obtenidos compilando Graphs.c/Audit.m para x86-64).
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::expect_used
)]

use reva_analysis::analyze;
use reva_emu::{emulate, Arg, Options};
use reva_macho::objc::parse_objc;
use reva_macho::MachFile;
use std::path::PathBuf;

fn run(fixture: &str, func: &str, args: Vec<Arg>) -> reva_emu::EmuResult {
    let data = std::fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures")
            .join(fixture),
    )
    .unwrap();
    let file = MachFile::open(&data).unwrap();
    let img = file.image(None).unwrap();
    let objc = parse_objc(&img);
    let an = analyze(&img, &objc);
    let ea = an.resolve(func).unwrap();
    emulate(&img, &an, ea, &args, &Options::default())
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

#[test]
fn decrypts_the_hidden_url() {
    // _xor_decrypt(out, kHiddenUrl, 26, 0x5a) → la URL en claro en el búfer de salida.
    let data =
        std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/Audit_arm64"))
            .unwrap();
    let file = MachFile::open(&data).unwrap();
    let img = file.image(None).unwrap();
    let objc = parse_objc(&img);
    let an = analyze(&img, &objc);
    let src = an.resolve("_kHiddenUrl").unwrap();
    let r = emulate(
        &img,
        &an,
        an.resolve("_xor_decrypt").unwrap(),
        &[Arg::Buffer(64), Arg::Int(src), Arg::Int(26), Arg::Int(0x5a)],
        &Options::default(),
    );
    assert!(r.ok, "{}", r.stop);
    assert!(
        r.strings
            .iter()
            .any(|(_, s)| s == "https://secret.example.com"),
        "{:?}",
        r.strings
    );
    assert_eq!(r.writes.len(), 1);
    assert_eq!(r.writes[0].region, "heap");
}

#[test]
fn call_site_emulation_uses_the_real_arguments() {
    // En main: xor_decrypt(buf_en_pila, kHiddenUrl, 26, 0x5a). Sin pasar nada a mano.
    let data =
        std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/Audit_arm64"))
            .unwrap();
    let file = MachFile::open(&data).unwrap();
    let img = file.image(None).unwrap();
    let objc = parse_objc(&img);
    let an = analyze(&img, &objc);
    let r = reva_emu::emulate_call_site(&img, &an, 0x1_0000_464c, &Options::default()).unwrap();
    assert!(r.ok, "{}", r.stop);
    assert!(
        r.strings
            .iter()
            .any(|(_, s)| s == "https://secret.example.com"),
        "{:?}",
        r.strings
    );
    assert!(
        r.writes.iter().all(|w| w.region == "stack"),
        "el búfer está en la pila de main"
    );
}

#[test]
fn flattened_state_machine_matches_native() {
    // Valores nativos (sink() es import: devuelve 0, no afecta a acc).
    for (x, want) in [
        (0i64, 3617i64),
        (1, 3599),
        (42, 4293),
        (1000, 14129),
        (-3, 65527),
    ] {
        let r = run("Audit_arm64", "_flattened", vec![Arg::Int(x as u64)]);
        assert!(r.ok, "{}", r.stop);
        assert_eq!(r.x0_dec as i32 as i64, want, "flattened({x})");
    }
}

#[test]
fn big_interpreter_matches_native() {
    let cases = [
        ("dc0465aa1fad1d5adae5ac1b1e5f1370", 553728384i32),
        ("4b9428ca097c44b3025e965fb3ea6dacd42d816f69afe0e6874c9c04e7d2365d", -428273650),
        ("f3ceb30af9d0dd68bbf95ffa24f2d2fc1887fb5c87bab43832a59b1b3d107cf778d67fe36df91191297e9395cb12c557", 680750692),
        ("9471c42aac6aa938c475c7ad3238021f053b2d991afceb15decf68bae07cbcd61e971b9b0a9dbe9762d392fcafdfa28c97234562ebdd076570ff59896acff7ca", -1889674392),
    ];
    for (code, want) in cases {
        let b = hex(code);
        let n = b.len() as u64;
        let r = run(
            "Graphs_arm64",
            "_big_interpreter",
            vec![Arg::Bytes(b), Arg::Int(n)],
        );
        assert!(r.ok, "{}", r.stop);
        assert_eq!(r.x0_dec as i32, want, "código {code}");
    }
    // Llamadas anidadas por varias capas (net_api_0 con x<0 vuelve enseguida).
    let r = run("Graphs_arm64", "_net_api_0", vec![Arg::Int((-5i64) as u64)]);
    assert_eq!(r.x0_dec as i32, -14);
}

#[test]
fn stops_cleanly_on_infinite_recursion_and_syscalls() {
    let r = run("Graphs_arm64", "_net_util_3", vec![Arg::Int(5)]);
    assert!(!r.ok);
    assert!(
        r.stop.contains("recursión") || r.stop.contains("límite") || r.stop.contains("no mapeada"),
        "{}",
        r.stop
    );
    let r = run("Audit_arm64", "_inline_syscall_exit", vec![]);
    assert!(r.stop.contains("svc (syscall 26)"), "{}", r.stop);
    assert!(!r.trace.is_empty());
}

/// ELF ARM64: la llamada a `xor_decrypt` pasa por la PLT del propio símbolo y
/// el emulador la sigue hasta el código local, descifrando la URL oculta.
#[test]
fn elf_call_site_through_plt() {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/Native_arm64.so");
    let data = std::fs::read(p).unwrap();
    let file = MachFile::open(&data).unwrap();
    let img = file.image(None).unwrap();
    let a = analyze(&img, &parse_objc(&img));
    let cl = a
        .functions
        .iter()
        .find(|f| f.name == "check_license")
        .unwrap();
    let site = a
        .xrefs_from_range(cl.start, cl.end)
        .iter()
        .find(|x| {
            a.stubs
                .iter()
                .any(|s| s.address == x.to && s.name == "xor_decrypt")
        })
        .map(|x| x.from)
        .unwrap();
    let opt = Options {
        max_steps: 100_000,
        trace_len: 0,
        follow_calls: true,
    };
    let r = reva_emu::emulate_call_site(&img, &a, site, &opt).unwrap();
    assert!(
        r.strings
            .iter()
            .any(|(_, s)| s == "https://secret.example.com"),
        "{r:?}"
    );
    // x86-64: no soportado, error claro.
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/Native_x86_64.so");
    let data = std::fs::read(p).unwrap();
    let file = MachFile::open(&data).unwrap();
    let img = file.image(None).unwrap();
    let a = analyze(&img, &parse_objc(&img));
    let f = a.functions.iter().find(|f| f.name == "compute").unwrap();
    let r = emulate(&img, &a, f.start, &[], &opt);
    assert!(!r.ok && r.stop.contains("arm64"));
}
