//! ARM64 (A64), incluido ARMv8.3 PAC (arm64e).

use reva_core::Va;
use serde::Serialize;
use yaxpeax_arch::{Decoder, U8Reader};
use yaxpeax_arm::armv8::a64::InstDecoder;

/// Registro general 0..=30. El 31 (SP/XZR) nunca se rastrea.
pub type Reg = u8;

/// Conjunto de registros generales (bit n = Xn).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct RegSet(pub u32);

impl RegSet {
    pub const EMPTY: RegSet = RegSet(0);
    /// x0–x18 + x30: lo que una llamada puede destruir (AAPCS64 / Apple).
    pub const CALL_CLOBBERED: RegSet = RegSet(0x0007_ffff | (1 << 30));

    pub fn one(r: Reg) -> RegSet {
        if r < 31 {
            RegSet(1 << r)
        } else {
            RegSet(0)
        }
    }

    pub fn with(self, r: Reg) -> RegSet {
        RegSet(self.0 | RegSet::one(r).0)
    }

    pub fn contains(self, r: Reg) -> bool {
        r < 31 && self.0 & (1 << r) != 0
    }

    pub fn iter(self) -> impl Iterator<Item = Reg> {
        (0..31u8).filter(move |r| self.contains(*r))
    }
}

/// Flujo de control de una instrucción.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "target", rename_all = "snake_case")]
pub enum Flow {
    /// Continúa en la siguiente instrucción.
    Seq,
    /// `b target`.
    Jump(Va),
    /// `b.cond`, `cbz/cbnz`, `tbz/tbnz`: puede seguir o saltar.
    CondJump(Va),
    /// `bl target`.
    Call(Va),
    /// `ret`, `retaa`, `retab`, `eret`.
    Return,
    /// `br xN`, `braa`, `braaz`...
    IndirectJump(Reg),
    /// `blr xN`, `blraa`, `blraaz`...
    IndirectCall(Reg),
    /// `brk`, `udf`, `hlt`: termina el flujo.
    Trap,
}

impl Flow {
    /// ¿La ejecución puede continuar en la instrucción siguiente?
    pub fn falls_through(self) -> bool {
        matches!(
            self,
            Flow::Seq | Flow::CondJump(_) | Flow::Call(_) | Flow::IndirectCall(_)
        )
    }

    /// Destino directo si lo hay.
    pub fn target(self) -> Option<Va> {
        match self {
            Flow::Jump(t) | Flow::CondJump(t) | Flow::Call(t) => Some(t),
            _ => None,
        }
    }

    pub fn ends_block(self) -> bool {
        !matches!(self, Flow::Seq | Flow::Call(_) | Flow::IndirectCall(_))
    }
}

/// Operaciones que el análisis sabe propagar (cálculo de direcciones).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    /// `adrp rd, page`
    Adrp {
        rd: Reg,
        page: Va,
    },
    /// `adr rd, addr`
    Adr {
        rd: Reg,
        addr: Va,
    },
    /// `add rd, rn, #imm` (rn puede ser SP=31, no rastreado)
    AddImm {
        rd: Reg,
        rn: Reg,
        imm: u64,
    },
    /// `sub rd, rn, #imm`
    SubImm {
        rd: Reg,
        rn: Reg,
        imm: u64,
    },
    /// `add rd, rn, rm{, lsl #shift | sxtw #shift}` (para jump tables)
    AddReg {
        rd: Reg,
        rn: Reg,
        rm: Reg,
        shift: u8,
    },
    /// Carga con offset inmediato (`ldr/ldur/ldrsw/ldrb...`). `rt` = 31 para SIMD.
    Load {
        rt: Reg,
        rn: Reg,
        offset: i64,
        size: u8,
        signed: bool,
        simd: bool,
    },
    /// Carga con offset en registro (`ldrsw x, [xn, xm, lsl #2]`).
    LoadReg {
        rt: Reg,
        rn: Reg,
        rm: Reg,
        size: u8,
        signed: bool,
    },
    /// Carga literal pc-relativa (`ldr x, =lit`).
    LoadLit {
        rt: Reg,
        addr: Va,
        size: u8,
        signed: bool,
        simd: bool,
    },
    /// Almacenamiento con offset inmediato.
    Store {
        rt: Reg,
        rn: Reg,
        offset: i64,
        size: u8,
    },
    /// `mov rd, rm` (alias de ORR con XZR).
    MovReg {
        rd: Reg,
        rm: Reg,
    },
    /// `movz/movn` (valor completo) o `mov rd, #imm`.
    MovImm {
        rd: Reg,
        imm: u64,
    },
    /// `movk rd, #imm16, lsl #shift`
    MovK {
        rd: Reg,
        imm16: u16,
        shift: u8,
    },
    /// `cmp rn, #imm` (SUBS con destino XZR).
    CmpImm {
        rn: Reg,
        imm: u64,
    },
    Other,
}

/// Semántica de una instrucción.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Sem {
    pub flow: Flow,
    pub op: Op,
    /// Registros generales que escribe (aproximación conservadora).
    pub defs: RegSet,
    /// Dirección calculada directamente por la instrucción (ADR, ADRP, LDR literal).
    pub pc_ref: Option<Va>,
    /// Instrucción de firma/autenticación PAC (`pacibsp`, `autibsp`...).
    pub pac: bool,
}

fn bits(w: u32, lo: u32, n: u32) -> u32 {
    (w >> lo) & ((1u32 << n) - 1)
}

fn sext(v: u64, nbits: u32) -> i64 {
    let s = 64 - nbits;
    ((v << s) as i64) >> s
}

fn rel(addr: Va, off: i64) -> Va {
    addr.wrapping_add_signed(off)
}

/// Decodifica la semántica de la palabra `w` situada en `addr`.
pub fn decode(addr: Va, w: u32) -> Sem {
    let rd = bits(w, 0, 5) as Reg;
    let rn = bits(w, 5, 5) as Reg;
    let mut s = Sem {
        flow: Flow::Seq,
        op: Op::Other,
        defs: RegSet::EMPTY,
        pc_ref: None,
        pac: false,
    };

    // ---------------- Saltos ----------------
    if w & 0x7c00_0000 == 0x1400_0000 {
        let t = rel(addr, sext(u64::from(bits(w, 0, 26)) << 2, 28));
        s.flow = if w >> 31 == 1 {
            Flow::Call(t)
        } else {
            Flow::Jump(t)
        };
        if w >> 31 == 1 {
            s.defs = RegSet::one(30);
        }
        return s;
    }
    if w & 0xff00_0000 == 0x5400_0000 {
        // b.cond / bc.cond
        s.flow = Flow::CondJump(rel(addr, sext(u64::from(bits(w, 5, 19)) << 2, 21)));
        return s;
    }
    if w & 0x7e00_0000 == 0x3400_0000 {
        // cbz / cbnz
        s.flow = Flow::CondJump(rel(addr, sext(u64::from(bits(w, 5, 19)) << 2, 21)));
        return s;
    }
    if w & 0x7e00_0000 == 0x3600_0000 {
        // tbz / tbnz
        s.flow = Flow::CondJump(rel(addr, sext(u64::from(bits(w, 5, 14)) << 2, 16)));
        return s;
    }
    if w & 0xfe00_0000 == 0xd600_0000 {
        // Branch (register): BR/BLR/RET/ERET y variantes PAC.
        let opc = bits(w, 21, 4);
        let op2 = bits(w, 16, 5);
        if op2 == 0x1f {
            s.pac = bits(w, 11, 1) == 1; // A=1 → autenticada
            s.flow = match opc {
                0b0000 | 0b1000 => Flow::IndirectJump(rn),
                0b0001 | 0b1001 => {
                    s.defs = RegSet::one(30);
                    Flow::IndirectCall(rn)
                }
                0b0010 | 0b0100 | 0b0101 => Flow::Return,
                _ => Flow::Trap,
            };
            return s;
        }
    }
    if w & 0xffe0_001f == 0xd420_0000 || w & 0xffe0_001f == 0xd440_0000 || w & 0xffff_0000 == 0 {
        // brk / hlt / udf
        s.flow = Flow::Trap;
        return s;
    }

    // ---------------- Hints PAC ----------------
    if w & 0xffff_f01f == 0xd503_201f {
        let crm_op2 = bits(w, 5, 7);
        // pacia1716..autib1716 (0x08..0x0e), paciaz..autibsp (0x18..0x1f), xpaclri (0x07)
        s.pac = matches!(crm_op2, 0x07..=0x0e | 0x18..=0x1f);
        return s;
    }

    // ---------------- ADR / ADRP ----------------
    if w & 0x1f00_0000 == 0x1000_0000 {
        let imm = (u64::from(bits(w, 5, 19)) << 2) | u64::from(bits(w, 29, 2));
        let off = sext(imm, 21);
        if w >> 31 == 1 {
            let page = rel(addr & !0xfff, off << 12);
            s.op = Op::Adrp { rd, page };
            s.pc_ref = Some(page);
        } else {
            let a = rel(addr, off);
            s.op = Op::Adr { rd, addr: a };
            s.pc_ref = Some(a);
        }
        s.defs = RegSet::one(rd);
        return s;
    }

    // ---------------- ADD/SUB inmediato ----------------
    if w & 0x1f80_0000 == 0x1100_0000 {
        let imm = u64::from(bits(w, 10, 12)) << if bits(w, 22, 1) == 1 { 12 } else { 0 };
        let is_sub = bits(w, 30, 1) == 1;
        let sets_flags = bits(w, 29, 1) == 1;
        if sets_flags && rd == 31 {
            if is_sub {
                s.op = Op::CmpImm { rn, imm };
            }
            return s;
        }
        s.op = if is_sub {
            Op::SubImm { rd, rn, imm }
        } else {
            Op::AddImm { rd, rn, imm }
        };
        s.defs = RegSet::one(rd);
        return s;
    }

    // ---------------- ADD registro (desplazado / extendido) ----------------
    if w & 0x7f20_0000 == 0x0b00_0000 && bits(w, 22, 2) == 0 {
        // add (shifted register), LSL
        s.op = Op::AddReg {
            rd,
            rn,
            rm: bits(w, 16, 5) as Reg,
            shift: bits(w, 10, 6) as u8,
        };
        s.defs = RegSet::one(rd);
        return s;
    }
    if w & 0x7fe0_0000 == 0x0b20_0000 {
        // add (extended register): sxtw/uxtw #imm3
        s.op = Op::AddReg {
            rd,
            rn,
            rm: bits(w, 16, 5) as Reg,
            shift: bits(w, 10, 3) as u8,
        };
        s.defs = RegSet::one(rd);
        return s;
    }

    // ---------------- MOV ----------------
    if w & 0x7fe0_ffe0 == 0x2a00_03e0 {
        // orr rd, xzr, rm  →  mov rd, rm
        let rm = bits(w, 16, 5) as Reg;
        s.op = if rm == 31 {
            Op::MovImm { rd, imm: 0 }
        } else {
            Op::MovReg { rd, rm }
        };
        s.defs = RegSet::one(rd);
        return s;
    }
    if w & 0x1f80_0000 == 0x1280_0000 {
        // move wide: opc 00=movn 10=movz 11=movk
        let opc = bits(w, 29, 2);
        let hw = bits(w, 21, 2) * 16;
        let imm16 = bits(w, 5, 16);
        let is64 = w >> 31 == 1;
        s.defs = RegSet::one(rd);
        s.op = match opc {
            0b10 => Op::MovImm {
                rd,
                imm: u64::from(imm16) << hw,
            },
            0b00 => {
                let v = !(u64::from(imm16) << hw);
                Op::MovImm {
                    rd,
                    imm: if is64 { v } else { v & 0xffff_ffff },
                }
            }
            0b11 => Op::MovK {
                rd,
                imm16: imm16 as u16,
                shift: hw as u8,
            },
            _ => Op::Other,
        };
        return s;
    }

    // ---------------- Load / store ----------------
    if bits(w, 25, 1) == 0 && bits(w, 27, 1) == 1 {
        return decode_ldst(addr, w, s);
    }

    // ---------------- MRS (escribe Rt) ----------------
    if w & 0xfff0_0000 == 0xd530_0000 {
        s.defs = RegSet::one(rd);
        return s;
    }
    // Resto del espacio de sistema/branches: no escribe GPR.
    if bits(w, 26, 3) == 0b101 {
        return s;
    }
    // Procesamiento de datos (inmediato o registro) y SIMD: escribe Rd.
    s.defs = RegSet::one(rd);
    s
}

fn decode_ldst(addr: Va, w: u32, mut s: Sem) -> Sem {
    let rt = bits(w, 0, 5) as Reg;
    let rn = bits(w, 5, 5) as Reg;
    let simd = bits(w, 26, 1) == 1;

    // Load literal: xx011x00
    if w & 0x3b00_0000 == 0x1800_0000 {
        let opc = bits(w, 30, 2);
        let a = rel(addr, sext(u64::from(bits(w, 5, 19)) << 2, 21));
        s.pc_ref = Some(a);
        if !simd && opc == 0b11 {
            return s; // prfm
        }
        let (size, signed) = if simd {
            (
                if opc == 0 {
                    4u8
                } else if opc == 1 {
                    8
                } else {
                    16
                },
                false,
            )
        } else {
            match opc {
                0b00 => (4, false),
                0b01 => (8, false),
                _ => (4, true),
            }
        };
        s.op = Op::LoadLit {
            rt: if simd { 31 } else { rt },
            addr: a,
            size,
            signed,
            simd,
        };
        if !simd {
            s.defs = RegSet::one(rt);
        }
        return s;
    }

    // Load/store pair: xx101xxx
    if bits(w, 27, 3) == 0b101 {
        let l = bits(w, 22, 1) == 1;
        let idx = bits(w, 23, 2); // 01 post, 10 offset, 11 pre
        if l && !simd {
            s.defs = RegSet::one(rt).with(bits(w, 10, 5) as Reg);
        }
        if idx == 0b01 || idx == 0b11 {
            s.defs = s.defs.with(rn);
        }
        return s;
    }

    // Load/store registro: xx111xxx
    if bits(w, 27, 3) == 0b111 {
        let size_bits = bits(w, 30, 2);
        let opc = bits(w, 22, 2);
        let (is_load, signed, size) = if simd {
            let sz = if opc & 0b10 != 0 && size_bits == 0 {
                16
            } else {
                1u8 << size_bits
            };
            (opc & 1 == 1, false, sz)
        } else {
            match opc {
                0b00 => (false, false, 1u8 << size_bits),
                0b01 => (true, false, 1u8 << size_bits),
                0b10 if size_bits == 0b11 => {
                    // prfm
                    return s;
                }
                _ => (true, true, 1u8 << size_bits),
            }
        };
        let scale = if simd && size == 16 { 4 } else { size_bits };
        let reg_rt = if simd { 31 } else { rt };
        if bits(w, 24, 1) == 1 {
            // Unsigned offset escalado.
            let off = i64::from(bits(w, 10, 12)) << scale;
            s.op = if is_load {
                Op::Load {
                    rt: reg_rt,
                    rn,
                    offset: off,
                    size,
                    signed,
                    simd,
                }
            } else {
                Op::Store {
                    rt: reg_rt,
                    rn,
                    offset: off,
                    size,
                }
            };
        } else if bits(w, 21, 1) == 1 && bits(w, 10, 2) == 0b10 {
            // Register offset.
            if is_load {
                s.op = Op::LoadReg {
                    rt: reg_rt,
                    rn,
                    rm: bits(w, 16, 5) as Reg,
                    size,
                    signed,
                };
            }
        } else if bits(w, 21, 1) == 0 {
            let imm9 = sext(u64::from(bits(w, 12, 9)), 9);
            match bits(w, 10, 2) {
                0b00 => {
                    // LDUR/STUR (sin escalar, sin writeback)
                    s.op = if is_load {
                        Op::Load {
                            rt: reg_rt,
                            rn,
                            offset: imm9,
                            size,
                            signed,
                            simd,
                        }
                    } else {
                        Op::Store {
                            rt: reg_rt,
                            rn,
                            offset: imm9,
                            size,
                        }
                    };
                }
                0b01 | 0b11 => s.defs = s.defs.with(rn), // post/pre-index: writeback
                _ => {}
            }
        } else if bits(w, 21, 1) == 1 && bits(w, 10, 2) == 0b01 {
            // LDRAA/LDRAB (PAC): escribe Rt; con writeback (bit 11) también Rn.
            s.pac = true;
            if bits(w, 11, 1) == 1 {
                s.defs = s.defs.with(rn);
            }
        }
        if is_load && !simd {
            s.defs = s.defs.with(rt);
        }
        return s;
    }

    // Exclusivos / atómicos (xx001xxx): pueden escribir Rt y Rs.
    if !simd {
        s.defs = RegSet::one(rt).with(bits(w, 16, 5) as Reg);
    }
    s
}

/// ¿Parece el inicio de una función? (pacibsp / paciasp / stp fp,lr pre-index / sub sp)
pub fn looks_like_prologue(w: u32) -> bool {
    w == 0xd503_237f // pacibsp
        || w == 0xd503_233f // paciasp
        || w & 0xffc0_7fff == 0xa980_7bfd // stp x29, x30, [sp, #-N]!
        || w & 0xffc0_03e0 == 0xa980_03e0 // stp xA, xB, [sp, #-N]!
        || w & 0xff80_03ff == 0xd100_03ff // sub sp, sp, #N
}

/// Texto de la instrucción: `(mnemónico, operandos)`.
/// Los desplazamientos relativos (`$+0x40`) se convierten en direcciones absolutas.
/// Encodings inválidos se muestran como `.long 0x…`.
pub fn render(addr: Va, w: u32) -> (String, String) {
    let bytes = w.to_le_bytes();
    let mut r = U8Reader::new(&bytes);
    let Ok(inst) = InstDecoder::default().decode(&mut r) else {
        return (".long".into(), format!("{w:#010x}"));
    };
    let text = inst.to_string();
    let (m, ops) = match text.split_once(' ') {
        Some((m, o)) => (m.to_string(), o.to_string()),
        None => (text, String::new()),
    };
    (m, absolutize(addr, &ops))
}

/// Sustituye `$+0x…` / `$-0x…` por la dirección absoluta.
fn absolutize(addr: Va, ops: &str) -> String {
    let Some(pos) = ops.find('$') else {
        return ops.to_string();
    };
    let (head, rest) = ops.split_at(pos);
    let rest = rest.get(1..).unwrap_or("");
    let neg = rest.starts_with('-');
    let num = rest.trim_start_matches(['+', '-']).trim_start_matches("0x");
    let end = num
        .find(|c: char| !c.is_ascii_hexdigit())
        .unwrap_or(num.len());
    let (hex, tail) = num.split_at(end);
    match u64::from_str_radix(hex, 16) {
        Ok(v) => {
            let t = if neg {
                addr.wrapping_sub(v)
            } else {
                addr.wrapping_add(v)
            };
            format!("{head}{t:#x}{tail}")
        }
        Err(_) => ops.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branches() {
        assert_eq!(decode(0x1000, 0x9400_0010).flow, Flow::Call(0x1040));
        assert_eq!(decode(0x1000, 0x17ff_ffff).flow, Flow::Jump(0x0ffc));
        assert_eq!(decode(0x1000, 0x5400_0081).flow, Flow::CondJump(0x1010));
        assert_eq!(decode(0x1000, 0xb400_0060).flow, Flow::CondJump(0x100c));
        assert_eq!(decode(0x1000, 0x3608_0040).flow, Flow::CondJump(0x1008));
        assert_eq!(decode(0, 0xd65f_03c0).flow, Flow::Return);
        assert_eq!(decode(0, 0xd61f_0200).flow, Flow::IndirectJump(16));
        assert_eq!(decode(0, 0xd63f_0100).flow, Flow::IndirectCall(8));
        assert_eq!(decode(0, 0xd420_0020).flow, Flow::Trap); // brk #1
    }

    #[test]
    fn pac_branches() {
        let retab = decode(0, 0xd65f_0fff);
        assert_eq!(retab.flow, Flow::Return);
        assert!(retab.pac);
        assert_eq!(decode(0, 0xd71f_0a11).flow, Flow::IndirectJump(16)); // braa x16, x17
        assert_eq!(decode(0, 0xd63f_091f).flow, Flow::IndirectCall(8)); // blraaz x8
        assert!(decode(0, 0xd503_237f).pac); // pacibsp
        assert_eq!(decode(0, 0xd503_237f).flow, Flow::Seq);
    }

    #[test]
    fn address_ops() {
        // adrp x8, +4 páginas desde 0x100004010 → 0x100008000
        let s = decode(0x1_0000_4010, 0x9000_0028);
        assert_eq!(
            s.op,
            Op::Adrp {
                rd: 8,
                page: 0x1_0000_8000
            }
        );
        assert_eq!(s.pc_ref, Some(0x1_0000_8000));
        assert_eq!(
            decode(0, 0x9100_4108).op,
            Op::AddImm {
                rd: 8,
                rn: 8,
                imm: 0x10
            }
        );
        assert_eq!(
            decode(0, 0xf940_0101).op,
            Op::Load {
                rt: 1,
                rn: 8,
                offset: 0,
                size: 8,
                signed: false,
                simd: false
            }
        );
        assert_eq!(
            decode(0, 0xf940_0d01).op,
            Op::Load {
                rt: 1,
                rn: 8,
                offset: 0x18,
                size: 8,
                signed: false,
                simd: false
            }
        );
        assert_eq!(decode(0, 0xaa01_03e0).op, Op::MovReg { rd: 0, rm: 1 });
        assert_eq!(decode(0, 0x5280_0140).op, Op::MovImm { rd: 0, imm: 10 });
        assert_eq!(decode(0, 0x7100_181f).op, Op::CmpImm { rn: 0, imm: 6 });
    }

    #[test]
    fn defs_are_conservative() {
        // stp x29, x30, [sp, #-0x10]! → solo writeback de SP (no rastreado)
        assert_eq!(decode(0, 0xa9bf_7bfd).defs, RegSet::EMPTY);
        // ldp x29, x30, [sp], #0x10 → x29, x30
        assert!(decode(0, 0xa8c1_7bfd).defs.contains(29));
        assert!(decode(0, 0xa8c1_7bfd).defs.contains(30));
        // str x0, [x8] → nada
        assert_eq!(decode(0, 0xf900_0100).defs, RegSet::EMPTY);
        // bl → x30
        assert!(decode(0, 0x9400_0001).defs.contains(30));
    }

    #[test]
    fn rendering() {
        assert_eq!(render(0x1000, 0x9400_0010), ("bl".into(), "0x1040".into()));
        assert_eq!(render(0x1000, 0xa9bf_7bfd).0, "stp");
        assert_eq!(render(0, 0xffff_ffff).0, ".long");
    }

    #[test]
    fn prologues() {
        assert!(looks_like_prologue(0xa9bf_7bfd));
        assert!(looks_like_prologue(0xd503_237f));
        assert!(!looks_like_prologue(0xd65f_03c0));
    }
}
