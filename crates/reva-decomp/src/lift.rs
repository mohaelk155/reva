//! ARM64 → RTL: cada instrucción se traduce a operaciones simples sobre
//! registros (hojas `Reg`), que luego se sustituyen simbólicamente.

use crate::expr::Bin;
use reva_core::Va;
use yaxpeax_arch::{Decoder, U8Reader};
use yaxpeax_arm::armv8::a64::{InstDecoder, Opcode, Operand, ShiftStyle, SizeCode};

/// Registros: 0..=30 x0..x30, 31 sp, 32 flags (solo liveness), 64.. SIMD/FP.
pub type Reg = u8;
pub const SP: Reg = 31;
pub const FLAGS: Reg = 32;
pub const V0: Reg = 64;

#[derive(Debug, Clone, PartialEq)]
pub enum R {
    Reg(Reg),
    Const(u64),
    Load {
        addr: Box<R>,
        size: u8,
        signed: bool,
    },
    Bin(Bin, Box<R>, Box<R>),
    Neg(Box<R>),
    Not(Box<R>),
    /// Extensión desde `bits` (con signo o sin él).
    Ext {
        bits: u8,
        signed: bool,
        e: Box<R>,
    },
    /// `cond ? a : b` (cond sobre los flags vigentes).
    Ite(u8, Box<R>, Box<R>),
    /// Valor booleano de una condición sobre los flags.
    Cond(u8),
    Unknown(String),
}

impl R {
    fn bin(op: Bin, a: R, b: R) -> R {
        R::Bin(op, Box::new(a), Box::new(b))
    }
    pub fn regs(&self, out: &mut Vec<Reg>) {
        match self {
            R::Reg(r) => out.push(*r),
            R::Load { addr, .. } => addr.regs(out),
            R::Bin(_, a, b) => {
                a.regs(out);
                b.regs(out);
            }
            R::Neg(e) | R::Not(e) | R::Ext { e, .. } => e.regs(out),
            R::Ite(_, a, b) => {
                out.push(FLAGS);
                a.regs(out);
                b.regs(out);
            }
            R::Cond(_) => out.push(FLAGS),
            _ => {}
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum FlagDef {
    /// `cmp a, b` / `subs`.
    Sub {
        a: R,
        b: R,
        w32: bool,
    },
    /// `cmn a, b` / `adds`.
    Add {
        a: R,
        b: R,
        w32: bool,
    },
    /// `tst a, b` / `ands`.
    And {
        a: R,
        b: R,
        w32: bool,
    },
    /// `ccmp/ccmn a, b, #nzcv, cc`.
    Ccmp {
        cc: u8,
        a: R,
        b: R,
        nzcv: u8,
        add: bool,
        w32: bool,
    },
    Unknown,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Cond {
    Flags(u8),
    Zero { r: R, nz: bool, w32: bool },
    Bit { r: R, bit: u8, nz: bool },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Direct(Va),
    Indirect(R),
}

#[derive(Debug, Clone, PartialEq)]
pub enum I {
    /// `reg = valor` (`w32`: escritura de 32 bits).
    Set(Reg, R, bool),
    Store {
        addr: R,
        size: u8,
        val: R,
    },
    Flags(FlagDef),
    Call(Target),
    Ret,
    Jump(Va),
    CJump(Cond, Va),
    IndJump(R),
    Svc(u16),
    /// Instrucción no modelada (se muestra como `__asm__`); `defs` = registros que escribe.
    Asm(String, Vec<Reg>),
    /// Guarda de un registro preservado en la pila (prólogo): no es un uso.
    Save(Reg, R),
}

#[derive(Debug, Clone)]
pub struct Lifted {
    pub pc: Va,
    pub ops: Vec<I>,
}

fn sext(v: u64, bits: u32) -> i64 {
    let s = 64 - bits;
    ((v << s) as i64) >> s
}

fn is_w(sz: SizeCode) -> bool {
    matches!(sz, SizeCode::W)
}

/// Operando de registro: `zr` = 0 (Register 31) o `sp` (RegisterOrSP 31).
fn opnd(o: &Operand) -> Option<(R, bool)> {
    Some(match *o {
        Operand::Register(sz, 31) => (R::Const(0), is_w(sz)),
        Operand::Register(sz, r) | Operand::RegisterOrSP(sz, r) => (R::Reg(r as Reg), is_w(sz)),
        Operand::Immediate(i) => (R::Const(u64::from(i)), false),
        Operand::Imm64(i) => (R::Const(i), false),
        Operand::Imm16(i) => (R::Const(u64::from(i)), false),
        Operand::ImmShift(i, s) => (R::Const(u64::from(i) << s), false),
        Operand::RegShift(style, amt, sz, r) => {
            let base = if r == 31 {
                R::Const(0)
            } else {
                R::Reg(r as Reg)
            };
            let w = is_w(sz);
            let e = match style {
                ShiftStyle::LSL if amt == 0 => base,
                ShiftStyle::LSL => R::bin(Bin::Shl, base, R::Const(u64::from(amt))),
                ShiftStyle::LSR => R::bin(Bin::Lsr, base, R::Const(u64::from(amt))),
                ShiftStyle::ASR => R::bin(Bin::Asr, base, R::Const(u64::from(amt))),
                ShiftStyle::ROR => R::bin(Bin::Ror, base, R::Const(u64::from(amt))),
                ShiftStyle::UXTB => ext_shift(base, 8, false, amt),
                ShiftStyle::UXTH => ext_shift(base, 16, false, amt),
                ShiftStyle::UXTW => ext_shift(base, 32, false, amt),
                ShiftStyle::UXTX => ext_shift(base, 64, false, amt),
                ShiftStyle::SXTB => ext_shift(base, 8, true, amt),
                ShiftStyle::SXTH => ext_shift(base, 16, true, amt),
                ShiftStyle::SXTW => ext_shift(base, 32, true, amt),
                ShiftStyle::SXTX => ext_shift(base, 64, true, amt),
            };
            (e, w)
        }
        _ => return None,
    })
}

fn ext_shift(e: R, bits: u8, signed: bool, amt: u8) -> R {
    let x = if bits >= 64 {
        e
    } else {
        R::Ext {
            bits,
            signed,
            e: Box::new(e),
        }
    };
    if amt == 0 {
        x
    } else {
        R::bin(Bin::Shl, x, R::Const(u64::from(amt)))
    }
}

fn reg_of(o: &Operand) -> Option<(Reg, bool)> {
    match *o {
        Operand::Register(sz, r) | Operand::RegisterOrSP(sz, r) => Some((r as Reg, is_w(sz))),
        Operand::SIMDRegister(_, r) => Some((V0 + r as Reg, false)),
        _ => None,
    }
}

/// Dirección de memoria y actualización de la base (pre/post-índice).
/// Dirección, actualización de la base (`reg += off`) y si es post-índice.
type MemRef = (R, Option<(Reg, i64)>, bool);

fn mem(o: &Operand, pc: Va) -> Option<MemRef> {
    Some(match *o {
        Operand::RegPreIndex(rn, off, wb) => {
            let base = R::Reg(rn as Reg);
            let a = if off == 0 {
                base
            } else {
                R::bin(Bin::Add, base, R::Const(off as i64 as u64))
            };
            (a, wb.then_some((rn as Reg, i64::from(off))), false)
        }
        Operand::RegPostIndex(rn, off) => {
            (R::Reg(rn as Reg), Some((rn as Reg, i64::from(off))), true)
        }
        Operand::RegRegOffset(rn, rm, sz, style, amt) => {
            let idx = opnd(&Operand::RegShift(style, amt, sz, rm))?.0;
            (R::bin(Bin::Add, R::Reg(rn as Reg), idx), None, false)
        }
        Operand::PCOffset(off) => (R::Const(pc.wrapping_add(off as u64)), None, false),
        _ => return None,
    })
}

fn mem_size(op: Opcode, rt_w: bool, simd: Option<&Operand>) -> (u8, bool) {
    use Opcode::*;
    if let Some(Operand::SIMDRegister(sz, _)) = simd {
        use yaxpeax_arm::armv8::a64::SIMDSizeCode as S;
        return (
            match sz {
                S::B => 8,
                S::H => 16,
                S::S => 32,
                S::D => 64,
                S::Q => 128,
            },
            false,
        );
    }
    match op {
        LDRB | STRB | LDURB | STURB | LDARB | STLRB | LDAXRB | LDXRB | LDAPRB | LDAPURB
        | STLURB => (8, false),
        LDRSB | LDURSB | LDAPURSB => (8, true),
        LDRH | STRH | LDURH | STURH | LDARH | STLRH | LDAXRH | LDXRH | LDAPRH | LDAPURH
        | STLURH => (16, false),
        LDRSH | LDURSH | LDAPURSH => (16, true),
        LDRSW | LDURSW | LDPSW | LDAPURSW => (32, true),
        _ => (if rt_w { 32 } else { 64 }, false),
    }
}

fn cond_code(o: &Operand) -> Option<u8> {
    match *o {
        Operand::ConditionCode(c) => Some(c),
        _ => None,
    }
}

/// Traduce una instrucción.
pub fn lift(pc: Va, w: u32) -> Lifted {
    let mut ops = Vec::new();
    let b = w.to_le_bytes();
    let mut rdr = U8Reader::new(&b);
    let Ok(ins) = InstDecoder::default().decode(&mut rdr) else {
        ops.push(I::Asm(format!(".long {w:#010x}"), vec![]));
        return Lifted { pc, ops };
    };
    let o = &ins.operands;
    let text = ins.to_string();
    let asm = |ops: &mut Vec<I>| {
        let defs = reg_of(&o[0]).map(|(r, _)| vec![r]).unwrap_or_default();
        ops.push(I::Asm(text.clone(), defs));
    };
    use Opcode::*;
    let op = ins.opcode;
    match op {
        ADD | SUB | AND | ORR | EOR | BIC | ORN | EON | ADDS | SUBS | ANDS | BICS | ADC | SBC => {
            let (Some((rd, w32)), Some((a, _)), Some((bb, _))) =
                (reg_of(&o[0]), opnd(&o[1]), opnd(&o[2]))
            else {
                asm(&mut ops);
                return Lifted { pc, ops };
            };
            let zr_dest = matches!(o[0], Operand::Register(_, 31));
            let e = match op {
                ADD | ADDS | ADC => R::bin(Bin::Add, a.clone(), bb.clone()),
                SUB | SUBS | SBC => R::bin(Bin::Sub, a.clone(), bb.clone()),
                AND | ANDS => R::bin(Bin::And, a.clone(), bb.clone()),
                ORR => R::bin(Bin::Or, a.clone(), bb.clone()),
                EOR => R::bin(Bin::Xor, a.clone(), bb.clone()),
                BIC | BICS => R::bin(Bin::And, a.clone(), R::Not(Box::new(bb.clone()))),
                ORN => R::bin(Bin::Or, a.clone(), R::Not(Box::new(bb.clone()))),
                _ => R::bin(Bin::Xor, a.clone(), R::Not(Box::new(bb.clone()))),
            };
            match op {
                ADDS => ops.push(I::Flags(FlagDef::Add { a, b: bb, w32 })),
                SUBS => ops.push(I::Flags(FlagDef::Sub { a, b: bb, w32 })),
                ANDS | BICS => ops.push(I::Flags(FlagDef::And { a, b: bb, w32 })),
                _ => {}
            }
            if !zr_dest {
                ops.push(I::Set(rd, e, w32));
            }
        }
        MOVZ | MOVN | MOVK => {
            let (Some((rd, w32)), Operand::ImmShift(imm, sh)) = (reg_of(&o[0]), o[1]) else {
                asm(&mut ops);
                return Lifted { pc, ops };
            };
            let v = u64::from(imm) << sh;
            let e = match op {
                MOVZ => R::Const(v),
                // w32: se muestra con signo (`mov w0, #-1` → -1).
                MOVN => R::Const(if w32 {
                    !(v as u32) as i32 as i64 as u64
                } else {
                    !v
                }),
                _ => R::bin(
                    Bin::Or,
                    R::bin(Bin::And, R::Reg(rd), R::Const(!(0xffffu64 << sh))),
                    R::Const(v),
                ),
            };
            ops.push(I::Set(rd, e, w32));
        }
        MADD | MSUB => {
            let (Some((rd, w32)), Some((a, _)), Some((m, _)), Some((acc, _))) =
                (reg_of(&o[0]), opnd(&o[1]), opnd(&o[2]), opnd(&o[3]))
            else {
                asm(&mut ops);
                return Lifted { pc, ops };
            };
            let mul = R::bin(Bin::Mul, a, m);
            let e = if op == MADD {
                R::bin(Bin::Add, acc, mul)
            } else {
                R::bin(Bin::Sub, acc, mul)
            };
            ops.push(I::Set(rd, e, w32));
        }
        SMADDL | UMADDL | SMULH | UMULH => {
            let (Some((rd, w32)), Some((a, _)), Some((m, _))) =
                (reg_of(&o[0]), opnd(&o[1]), opnd(&o[2]))
            else {
                asm(&mut ops);
                return Lifted { pc, ops };
            };
            let signed = matches!(op, SMADDL | SMULH);
            let mul = R::bin(
                Bin::Mul,
                R::Ext {
                    bits: 32,
                    signed,
                    e: Box::new(a),
                },
                R::Ext {
                    bits: 32,
                    signed,
                    e: Box::new(m),
                },
            );
            let e = match (op, opnd(&o[3])) {
                (SMADDL | UMADDL, Some((acc, _))) => R::bin(Bin::Add, acc, mul),
                (SMULH | UMULH, _) => R::bin(Bin::Lsr, mul, R::Const(64)),
                _ => mul,
            };
            ops.push(I::Set(rd, e, w32));
        }
        SDIV | UDIV | LSLV | LSRV | ASRV | RORV => {
            let (Some((rd, w32)), Some((a, _)), Some((bb, _))) =
                (reg_of(&o[0]), opnd(&o[1]), opnd(&o[2]))
            else {
                asm(&mut ops);
                return Lifted { pc, ops };
            };
            let k = match op {
                SDIV => Bin::SDiv,
                UDIV => Bin::UDiv,
                LSLV => Bin::Shl,
                LSRV => Bin::Lsr,
                ASRV => Bin::Asr,
                _ => Bin::Ror,
            };
            ops.push(I::Set(rd, R::bin(k, a, bb), w32));
        }
        UBFM | SBFM => {
            let (
                Some((rd, w32)),
                Some((src, _)),
                Operand::Immediate(immr),
                Operand::Immediate(imms),
            ) = (reg_of(&o[0]), opnd(&o[1]), o[2], o[3])
            else {
                asm(&mut ops);
                return Lifted { pc, ops };
            };
            let size: u32 = if w32 { 32 } else { 64 };
            let signed = op == SBFM;
            let e = if imms + 1 == immr && !signed {
                // lsl #(size - immr)
                R::bin(Bin::Shl, src, R::Const(u64::from(size - immr)))
            } else if imms == size - 1 {
                // lsr/asr #immr
                R::bin(
                    if signed { Bin::Asr } else { Bin::Lsr },
                    src,
                    R::Const(u64::from(immr)),
                )
            } else if immr == 0 && matches!(imms, 7 | 15 | 31) {
                R::Ext {
                    bits: (imms + 1) as u8,
                    signed,
                    e: Box::new(src),
                }
            } else if imms >= immr {
                // ubfx/sbfx: (src >> immr) & mask(imms-immr+1)
                let width = imms - immr + 1;
                let sh = if immr == 0 {
                    src
                } else {
                    R::bin(Bin::Lsr, src, R::Const(u64::from(immr)))
                };
                if signed {
                    R::Ext {
                        bits: width as u8,
                        signed: true,
                        e: Box::new(sh),
                    }
                } else {
                    R::bin(Bin::And, sh, R::Const((1u64 << width) - 1))
                }
            } else {
                // ubfiz/sbfiz: (src & mask(imms+1)) << (size - immr)
                let width = imms + 1;
                R::bin(
                    Bin::Shl,
                    R::bin(Bin::And, src, R::Const((1u64 << width) - 1)),
                    R::Const(u64::from(size - immr)),
                )
            };
            ops.push(I::Set(rd, e, w32));
        }
        CSEL | CSINC | CSINV | CSNEG => {
            let (Some((rd, w32)), Some((a, _)), Some((bb, _)), Some(cc)) =
                (reg_of(&o[0]), opnd(&o[1]), opnd(&o[2]), cond_code(&o[3]))
            else {
                asm(&mut ops);
                return Lifted { pc, ops };
            };
            let alt = match op {
                CSEL => bb.clone(),
                CSINC => R::bin(Bin::Add, bb.clone(), R::Const(1)),
                CSINV => R::Not(Box::new(bb.clone())),
                _ => R::Neg(Box::new(bb.clone())),
            };
            // cset/csetm: csinc rd, zr, zr, cc → !cc
            let e = if op == CSINC && a == R::Const(0) && bb == R::Const(0) {
                R::Cond(cc ^ 1)
            } else {
                R::Ite(cc, Box::new(a), Box::new(alt))
            };
            ops.push(I::Set(rd, e, w32));
        }
        CCMP | CCMN => {
            let (Some((a, w32)), Some((bb, _)), Operand::Immediate(nzcv), Some(cc)) =
                (opnd(&o[0]), opnd(&o[1]), o[2], cond_code(&o[3]))
            else {
                asm(&mut ops);
                return Lifted { pc, ops };
            };
            ops.push(I::Flags(FlagDef::Ccmp {
                cc,
                a,
                b: bb,
                nzcv: nzcv as u8,
                add: op == CCMN,
                w32,
            }));
        }
        ADR | ADRP => {
            let Some((rd, _)) = reg_of(&o[0]) else {
                asm(&mut ops);
                return Lifted { pc, ops };
            };
            let imm = u64::from(((w >> 5) & 0x7ffff) << 2 | ((w >> 29) & 3));
            let v = if op == ADRP {
                (pc & !0xfff).wrapping_add((sext(imm, 21) << 12) as u64)
            } else {
                pc.wrapping_add(sext(imm, 21) as u64)
            };
            ops.push(I::Set(rd, R::Const(v), false));
        }
        EXTR => {
            let (Some((rd, w32)), Some((a, _)), Some((bb, _)), Operand::Immediate(lsb)) =
                (reg_of(&o[0]), opnd(&o[1]), opnd(&o[2]), o[3])
            else {
                asm(&mut ops);
                return Lifted { pc, ops };
            };
            let e = if a == bb {
                R::bin(Bin::Ror, a, R::Const(u64::from(lsb)))
            } else {
                R::Unknown(text.clone())
            };
            ops.push(I::Set(rd, e, w32));
        }
        LDR | LDRB | LDRH | LDRSB | LDRSH | LDRSW | LDUR | LDURB | LDURH | LDURSB | LDURSH
        | LDURSW | LDAR | LDARB | LDARH | LDAPR | LDAPRB | LDAPRH | LDAXR | LDXR | LDAPUR
        | LDAPURB | LDAPURH | LDAPURSB | LDAPURSH | LDAPURSW | LDRAA | LDRAB => {
            let (Some((rt, w32)), Some((addr, wb, post))) = (reg_of(&o[0]), mem(&o[1], pc)) else {
                asm(&mut ops);
                return Lifted { pc, ops };
            };
            let (size, signed) = mem_size(op, w32, Some(&o[0]));
            ops.push(I::Set(
                rt,
                R::Load {
                    addr: Box::new(addr),
                    size,
                    signed,
                },
                w32,
            ));
            if let Some((rn, off)) = wb {
                let _ = post;
                if rn != rt {
                    ops.push(I::Set(
                        rn,
                        R::bin(Bin::Add, R::Reg(rn), R::Const(off as u64)),
                        false,
                    ));
                }
            }
        }
        LDP | LDPSW | LDNP | LDAXP | LDXP => {
            let (Some((r1, w32)), Some((r2, _)), Some((addr, wb, _))) =
                (reg_of(&o[0]), reg_of(&o[1]), mem(&o[2], pc))
            else {
                asm(&mut ops);
                return Lifted { pc, ops };
            };
            let (size, signed) = if op == LDPSW {
                (32, true)
            } else {
                mem_size(op, w32, Some(&o[0]))
            };
            let step = u64::from(size / 8);
            ops.push(I::Set(
                r1,
                R::Load {
                    addr: Box::new(addr.clone()),
                    size,
                    signed,
                },
                w32,
            ));
            ops.push(I::Set(
                r2,
                R::Load {
                    addr: Box::new(R::bin(Bin::Add, addr, R::Const(step))),
                    size,
                    signed,
                },
                w32,
            ));
            if let Some((rn, off)) = wb {
                ops.push(I::Set(
                    rn,
                    R::bin(Bin::Add, R::Reg(rn), R::Const(off as u64)),
                    false,
                ));
            }
        }
        STR | STRB | STRH | STUR | STURB | STURH | STLR | STLRB | STLRH | STLUR | STLURB
        | STLURH => {
            let (Some((val, w32)), Some((addr, wb, _))) = (
                opnd(&o[0]).or_else(|| reg_of(&o[0]).map(|(r, w)| (R::Reg(r), w))),
                mem(&o[1], pc),
            ) else {
                asm(&mut ops);
                return Lifted { pc, ops };
            };
            let (size, _) = mem_size(op, w32, Some(&o[0]));
            ops.push(I::Store { addr, size, val });
            if let Some((rn, off)) = wb {
                ops.push(I::Set(
                    rn,
                    R::bin(Bin::Add, R::Reg(rn), R::Const(off as u64)),
                    false,
                ));
            }
        }
        STP | STNP => {
            let v1 = opnd(&o[0]).or_else(|| reg_of(&o[0]).map(|(r, w)| (R::Reg(r), w)));
            let v2 = opnd(&o[1]).or_else(|| reg_of(&o[1]).map(|(r, w)| (R::Reg(r), w)));
            let (Some((a1, w32)), Some((a2, _)), Some((addr, wb, _))) = (v1, v2, mem(&o[2], pc))
            else {
                asm(&mut ops);
                return Lifted { pc, ops };
            };
            let (size, _) = mem_size(op, w32, Some(&o[0]));
            let step = u64::from(size / 8);
            ops.push(I::Store {
                addr: addr.clone(),
                size,
                val: a1,
            });
            ops.push(I::Store {
                addr: R::bin(Bin::Add, addr, R::Const(step)),
                size,
                val: a2,
            });
            if let Some((rn, off)) = wb {
                ops.push(I::Set(
                    rn,
                    R::bin(Bin::Add, R::Reg(rn), R::Const(off as u64)),
                    false,
                ));
            }
        }
        MOVI => {
            if let (Some((rd, _)), Some((v, _))) = (
                reg_of(&o[0]).or(match o[0] {
                    Operand::SIMDRegisterElements(_, r, _) => Some((V0 + r as Reg, false)),
                    _ => None,
                }),
                opnd(&o[1]),
            ) {
                ops.push(I::Set(rd, v, false));
            } else {
                asm(&mut ops);
            }
        }
        FMOV => match (reg_of(&o[0]), &o[1]) {
            (Some((rd, w32)), src) => {
                let v = opnd(src)
                    .map(|x| x.0)
                    .or_else(|| reg_of(src).map(|(r, _)| R::Reg(r)));
                match v {
                    Some(v) => ops.push(I::Set(rd, v, w32)),
                    None => asm(&mut ops),
                }
            }
            _ => asm(&mut ops),
        },
        B => {
            if let Operand::PCOffset(off) = o[0] {
                ops.push(I::Jump(pc.wrapping_add(off as u64)));
            }
        }
        BL => {
            if let Operand::PCOffset(off) = o[0] {
                ops.push(I::Call(Target::Direct(pc.wrapping_add(off as u64))));
            }
        }
        BLR | BLRAA | BLRAAZ | BLRAB | BLRABZ => {
            if let Some((r, _)) = reg_of(&o[0]) {
                ops.push(I::Call(Target::Indirect(R::Reg(r))));
            }
        }
        BR | BRAA | BRAAZ | BRAB | BRABZ => {
            if let Some((r, _)) = reg_of(&o[0]) {
                ops.push(I::IndJump(R::Reg(r)));
            }
        }
        RET | RETAA | RETAB => ops.push(I::Ret),
        Bcc(cc) => {
            if let Operand::PCOffset(off) = o[0] {
                ops.push(I::CJump(Cond::Flags(cc), pc.wrapping_add(off as u64)));
            }
        }
        CBZ | CBNZ => {
            if let (Some((r, w32)), Operand::PCOffset(off)) = (reg_of(&o[0]), o[1]) {
                let rr = if r == 31 { R::Const(0) } else { R::Reg(r) };
                ops.push(I::CJump(
                    Cond::Zero {
                        r: rr,
                        nz: op == CBNZ,
                        w32,
                    },
                    pc.wrapping_add(off as u64),
                ));
            }
        }
        TBZ | TBNZ => {
            let bit = match o[1] {
                Operand::Imm16(b) => b as u8,
                Operand::Immediate(b) => b as u8,
                _ => 0,
            };
            if let (Some((r, _)), Operand::PCOffset(off)) = (reg_of(&o[0]), o[2]) {
                ops.push(I::CJump(
                    Cond::Bit {
                        r: R::Reg(r),
                        bit,
                        nz: op == TBNZ,
                    },
                    pc.wrapping_add(off as u64),
                ));
            }
        }
        SVC => {
            let imm = match o[0] {
                Operand::Imm16(i) => i,
                Operand::Immediate(i) => i as u16,
                _ => 0,
            };
            ops.push(I::Svc(imm));
        }
        HINT | PACIASP | PACIBSP | AUTIASP | AUTIBSP | PACIAZ | PACIBZ | AUTIAZ | AUTIBZ
        | XPACLRI | DMB(_) | DSB(_) | ISB | CLREX | PRFM | PRFUM => {}
        PACIA | PACIB | PACDA | PACDB | AUTIA | AUTIB | AUTDA | AUTDB | PACIZA | PACIZB
        | PACDZA | PACDZB | AUTIZA | AUTIZB | AUTDZA | AUTDZB | XPACI | XPACD => {
            // Firmas de punteros: transparentes para el pseudo-C.
        }
        UDF | BRK | HLT => ops.push(I::Asm(text.clone(), vec![])),
        _ => asm(&mut ops),
    }
    Lifted { pc, ops }
}

/// Registros leídos y escritos por una operación (para la liveness).
pub fn uses_defs(i: &I, arity: usize, use_x8: bool) -> (Vec<Reg>, Vec<Reg>) {
    let mut u = Vec::new();
    let mut d = Vec::new();
    match i {
        I::Set(r, e, _) => {
            e.regs(&mut u);
            d.push(*r);
        }
        I::Store { addr, val, .. } => {
            addr.regs(&mut u);
            val.regs(&mut u);
        }
        I::Flags(f) => {
            match f {
                FlagDef::Sub { a, b, .. }
                | FlagDef::Add { a, b, .. }
                | FlagDef::And { a, b, .. } => {
                    a.regs(&mut u);
                    b.regs(&mut u);
                }
                FlagDef::Ccmp { a, b, .. } => {
                    a.regs(&mut u);
                    b.regs(&mut u);
                    u.push(FLAGS);
                }
                FlagDef::Unknown => {}
            }
            d.push(FLAGS);
        }
        I::Call(t) => {
            if let Target::Indirect(r) = t {
                r.regs(&mut u);
            }
            for r in 0..arity.min(8) {
                u.push(r as Reg);
            }
            if use_x8 {
                u.push(8);
            }
            u.push(SP);
            d.extend(0..=18);
            d.push(FLAGS);
            d.extend(V0..V0 + 8);
        }
        I::Ret => u.push(0),
        I::Jump(_) => {}
        I::CJump(c, _) => match c {
            Cond::Flags(_) => u.push(FLAGS),
            Cond::Zero { r, .. } | Cond::Bit { r, .. } => r.regs(&mut u),
        },
        I::IndJump(r) => r.regs(&mut u),
        I::Svc(_) => {
            u.extend([0, 1, 2, 3, 4, 5, 16]);
            d.push(0);
        }
        I::Asm(_, defs) => d.extend(defs.iter().copied()),
        I::Save(_, addr) => addr.regs(&mut u),
    }
    (u, d)
}
