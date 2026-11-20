//! Verificación cruzada del decoder de Reva contra Capstone sobre el
//! `__text` real de todos los fixtures (+ un barrido de encodings aleatorios).
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::expect_used
)]

use capstone::arch::arm64::{ArchMode, Arm64OperandType};
use capstone::arch::{ArchOperand, BuildsCapstone};
use capstone::Capstone;
use reva_arch::arm64::{decode, render, Flow, Op};
use reva_macho::MachFile;
use std::path::PathBuf;

fn cs() -> Capstone {
    Capstone::new()
        .arm64()
        .mode(ArchMode::Arm)
        .detail(true)
        .build()
        .unwrap()
}

/// Inmediato de dirección que Capstone asocia a la instrucción (target o página).
fn cs_imm(cs: &Capstone, insn: &capstone::Insn) -> Option<u64> {
    let detail = cs.insn_detail(insn).ok()?;
    let arch = detail.arch_detail();
    arch.operands().into_iter().rev().find_map(|op| match op {
        ArchOperand::Arm64Operand(o) => match o.op_type {
            Arm64OperandType::Imm(v) => Some(v as u64),
            _ => None,
        },
        _ => None,
    })
}

fn text_words(name: &str) -> Vec<(u64, u32)> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name);
    let data = std::fs::read(p).unwrap();
    let file = MachFile::open(&data).unwrap();
    let img = file.image(Some(reva_core::Arch::Arm64)).unwrap();
    let mut out = vec![];
    for s in img.sections().filter(|s| s.has_code()) {
        let bytes = img.read_bytes(s.addr, s.size).unwrap();
        for (i, c) in bytes.chunks_exact(4).enumerate() {
            out.push((
                s.addr + 4 * i as u64,
                u32::from_le_bytes([c[0], c[1], c[2], c[3]]),
            ));
        }
    }
    out
}

fn check(words: &[(u64, u32)]) -> (usize, usize) {
    let cs = cs();
    let (mut checked, mut targets) = (0, 0);
    for &(addr, w) in words {
        let bytes = w.to_le_bytes();
        let insns = cs.disasm_count(&bytes, addr, 1).unwrap();
        let Some(ci) = insns.iter().next() else {
            continue;
        };
        let m = ci.mnemonic().unwrap_or("");
        let sem = decode(addr, w);
        checked += 1;
        // 1) Flujo: mismo destino directo que Capstone.
        if let Some(t) = sem.flow.target() {
            assert_eq!(
                cs_imm(&cs, ci),
                Some(t),
                "{addr:#x} {w:#010x} {m} {}",
                ci.op_str().unwrap_or("")
            );
            targets += 1;
        }
        if let Some(p) = sem.pc_ref {
            assert_eq!(
                cs_imm(&cs, ci),
                Some(p),
                "pc_ref {addr:#x} {w:#010x} {m} {}",
                ci.op_str().unwrap_or("")
            );
            targets += 1;
        }
        // 2) Clasificación de flujo coherente con el mnemónico.
        let base = m.split('.').next().unwrap_or(m);
        match sem.flow {
            Flow::Call(_) => assert_eq!(m, "bl", "{addr:#x}"),
            Flow::Jump(_) => assert_eq!(m, "b", "{addr:#x}"),
            Flow::CondJump(_) => assert!(
                matches!(base, "b" | "bc" | "cbz" | "cbnz" | "tbz" | "tbnz"),
                "{addr:#x} {m}"
            ),
            Flow::Return => assert!(
                m.starts_with("ret") || m == "eret" || m.starts_with("eret") || m == "drps",
                "{addr:#x} {m}"
            ),
            Flow::IndirectJump(_) => assert!(m.starts_with("br"), "{addr:#x} {m}"),
            Flow::IndirectCall(_) => assert!(m.starts_with("blr"), "{addr:#x} {m}"),
            Flow::Trap => assert!(matches!(m, "brk" | "udf" | "hlt"), "{addr:#x} {m}"),
            Flow::Seq => assert!(
                !matches!(
                    m,
                    "b" | "bl" | "br" | "blr" | "ret" | "cbz" | "cbnz" | "tbz" | "tbnz"
                ) && !m.starts_with("b."),
                "{addr:#x} {w:#010x} {m} clasificada como Seq"
            ),
        }
        // 3) adrp/adr/add/ldr: semántica coherente.
        match sem.op {
            Op::Adrp { .. } => assert_eq!(m, "adrp"),
            Op::Adr { .. } => assert_eq!(m, "adr"),
            Op::LoadLit { .. } => assert!(m.starts_with("ldr"), "{addr:#x} {m}"),
            Op::MovReg { .. } => assert_eq!(m, "mov", "{addr:#x}"),
            _ => {}
        }
        // 4) El renderer (yaxpeax) da el mismo mnemónico base que Capstone,
        //    salvo alias conocidos.
        let (ym, _) = render(addr, w);
        let alias = |a: &str, b: &str| {
            a == b
                || matches!(
                    (a, b),
                    ("mov", "orr")
                        | ("orr", "mov")
                        | ("mov", "movz")
                        | ("mov", "movn")
                        | ("mov", "add")
                        | ("mov", "umov")
                        | ("cmp", "subs")
                        | ("cmn", "adds")
                        | ("tst", "ands")
                        | ("lsl", "ubfm")
                        | ("lsr", "ubfm")
                        | ("asr", "sbfm")
                        | ("mul", "madd")
                        | ("csinc", "cset")
                        | ("cset", "csinc")
                        | ("cinc", "csinc")
                        | ("csetm", "csinv")
                        | ("neg", "sub")
                        | ("mvn", "orn")
                        | ("sxtw", "sbfm")
                        | ("ubfx", "ubfm")
                        | ("sbfiz", "sbfm")
                        | ("ubfiz", "ubfm")
                        | ("nop", "hint")
                        | ("uxtb", "ubfm")
                        | ("uxth", "ubfm")
                        | ("sxtb", "sbfm")
                        | ("sxth", "sbfm")
                        | ("negs", "subs")
                        | ("cneg", "csneg")
                        | ("mneg", "msub")
                        | ("ror", "extr")
                        | ("bfi", "bfm")
                        | ("bfxil", "bfm")
                        | ("sbfx", "sbfm")
                        | ("smull", "smaddl")
                        | ("umull", "umaddl")
                )
        };
        let cm = m.split('.').next().unwrap_or(m);
        let yb = ym.split('.').next().unwrap_or(&ym);
        assert!(
            alias(yb, cm) || alias(cm, yb),
            "{addr:#x} {w:#010x}: yaxpeax={ym} capstone={m}"
        );
    }
    (checked, targets)
}

#[test]
fn fixtures_agree_with_capstone() {
    let mut total = (0, 0);
    for f in [
        "App_arm64",
        "App_arm64_classic",
        "Sample_arm64_relative.dylib",
        "Stress_arm64_relative.dylib",
    ] {
        let (c, t) = check(&text_words(f));
        total.0 += c;
        total.1 += t;
    }
    eprintln!(
        "instrucciones verificadas: {}, destinos/direcciones: {}",
        total.0, total.1
    );
    assert!(total.0 > 25_000 && total.1 > 1_000);
}

#[test]
fn random_branch_encodings_agree() {
    // Barrido de las clases de salto/dirección con campos aleatorios.
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut words = vec![];
    for i in 0..60_000u64 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let r = x as u32;
        let w = match i % 7 {
            0 => 0x1400_0000 | (r & 0x03ff_ffff),             // b
            1 => 0x9400_0000 | (r & 0x03ff_ffff),             // bl
            2 => 0x5400_0000 | (r & 0x00ff_ffe0) | (r & 0xf), // b.cond
            3 => 0x3400_0000 | (r & 0x81ff_ffff),             // cbz/cbnz
            4 => 0x3600_0000 | (r & 0x81ff_ffff),             // tbz/tbnz
            5 => 0x1000_0000 | (r & 0xe0ff_ffff),             // adr/adrp
            _ => 0x1800_0000 | (r & 0xc0ff_ffff),             // ldr literal
        };
        words.push((0x1_0000_0000 + (x & 0xfff_fffc), w));
    }
    let (c, t) = check(&words);
    assert!(c > 50_000 && t > 40_000);
}
