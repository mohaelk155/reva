//! x86 / x86-64: decodificación (yaxpeax-x86) con lo que necesita el análisis:
//! longitud, texto, flujo (call/jmp/jcc/ret) y referencias de memoria absolutas
//! (RIP-relativas en x86-64, `[disp32]` en x86).

use reva_core::Va;
use yaxpeax_arch::{Decoder, LengthedInstruction, U8Reader};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XFlow {
    Seq,
    Call(Va),
    Jump(Va),
    CondJump(Va),
    Return,
    /// `call reg/[mem]`
    IndirectCall,
    /// `jmp reg/[mem]`
    IndirectJump,
    Trap,
}

#[derive(Debug, Clone)]
pub struct XInsn {
    pub len: u8,
    pub mnemonic: String,
    pub operands: String,
    pub flow: XFlow,
    /// Dirección absoluta referenciada (RIP+disp o `[disp32]`, o inmediato de `lea`/`mov` que parece dirección).
    pub mem: Option<Va>,
    /// `lea` (toma la dirección) frente a acceso a memoria.
    pub is_lea: bool,
}

fn split(text: String) -> (String, String) {
    match text.split_once(' ') {
        Some((m, o)) => (m.to_string(), o.trim().to_string()),
        None => (text, String::new()),
    }
}

/// Decodifica una instrucción en `addr` (x86-64 si `is64`).
pub fn decode(addr: Va, bytes: &[u8], is64: bool) -> Option<XInsn> {
    if is64 {
        use yaxpeax_x86::long_mode::{InstDecoder, Opcode, Operand, RegSpec};
        let mut r = U8Reader::new(bytes);
        let inst = InstDecoder::default().decode(&mut r).ok()?;
        let len = inst.len().to_const() as u8;
        let next = addr.wrapping_add(u64::from(len));
        let op = inst.opcode();
        let mut mem = None;
        let mut rel: Option<Va> = None;
        let mut indirect = false;
        for i in 0..inst.operand_count() {
            match inst.operand(i) {
                Operand::Disp { base, disp } if base == RegSpec::rip() => {
                    mem = Some(next.wrapping_add(disp as i64 as u64))
                }
                Operand::ImmediateI8 { imm } => rel = Some(next.wrapping_add(imm as i64 as u64)),
                Operand::ImmediateI32 { imm } => rel = Some(next.wrapping_add(imm as i64 as u64)),
                Operand::Register { .. }
                | Operand::MemDeref { .. }
                | Operand::Disp { .. }
                | Operand::MemBaseIndexScale { .. }
                | Operand::MemBaseIndexScaleDisp { .. }
                | Operand::MemIndexScale { .. }
                | Operand::MemIndexScaleDisp { .. } => {
                    indirect = true;
                }
                _ => {}
            }
        }
        let flow = match op {
            Opcode::CALL => match (rel, mem) {
                (Some(t), None) if !indirect => XFlow::Call(t),
                _ => XFlow::IndirectCall,
            },
            Opcode::JMP => match (rel, mem) {
                (Some(t), None) if !indirect => XFlow::Jump(t),
                _ => XFlow::IndirectJump,
            },
            Opcode::RETURN | Opcode::RETF | Opcode::IRET | Opcode::IRETD | Opcode::IRETQ => {
                XFlow::Return
            }
            Opcode::UD2 | Opcode::HLT | Opcode::INT => XFlow::Trap,
            _ if inst.opcode().is_jcc()
                || matches!(
                    op,
                    Opcode::JRCXZ | Opcode::LOOP | Opcode::LOOPZ | Opcode::LOOPNZ
                ) =>
            {
                match rel {
                    Some(t) => XFlow::CondJump(t),
                    None => XFlow::Seq,
                }
            }
            _ => XFlow::Seq,
        };
        let (mnemonic, mut operands) = split(inst.to_string());
        if let Some(t) = match flow {
            XFlow::Call(t) | XFlow::Jump(t) | XFlow::CondJump(t) => Some(t),
            _ => None,
        } {
            operands = format!("{t:#x}");
        }
        Some(XInsn {
            len,
            mnemonic,
            operands,
            flow,
            mem,
            is_lea: op == Opcode::LEA,
        })
    } else {
        use yaxpeax_x86::protected_mode::{InstDecoder, Opcode, Operand};
        let mut r = U8Reader::new(bytes);
        let inst = InstDecoder::default().decode(&mut r).ok()?;
        let len = inst.len().to_const() as u8;
        let next = addr.wrapping_add(u64::from(len));
        let op = inst.opcode();
        let mut mem = None;
        let mut rel: Option<Va> = None;
        let mut indirect = false;
        for i in 0..inst.operand_count() {
            match inst.operand(i) {
                Operand::AbsoluteU32 { addr } => mem = Some(u64::from(addr)),
                Operand::ImmediateI8 { imm } => {
                    rel = Some(next.wrapping_add(imm as i64 as u64) & 0xffff_ffff)
                }
                Operand::ImmediateI32 { imm } => {
                    rel = Some(next.wrapping_add(imm as i64 as u64) & 0xffff_ffff)
                }
                Operand::Register { .. }
                | Operand::MemDeref { .. }
                | Operand::Disp { .. }
                | Operand::MemBaseIndexScale { .. }
                | Operand::MemBaseIndexScaleDisp { .. }
                | Operand::MemIndexScale { .. }
                | Operand::MemIndexScaleDisp { .. } => {
                    indirect = true;
                }
                _ => {}
            }
        }
        let flow = match op {
            Opcode::CALL => match (rel, mem) {
                (Some(t), None) if !indirect => XFlow::Call(t),
                _ => XFlow::IndirectCall,
            },
            Opcode::JMP => match (rel, mem) {
                (Some(t), None) if !indirect => XFlow::Jump(t),
                _ => XFlow::IndirectJump,
            },
            Opcode::RETURN | Opcode::RETF | Opcode::IRET | Opcode::IRETD => XFlow::Return,
            Opcode::UD2 | Opcode::HLT | Opcode::INT => XFlow::Trap,
            _ if inst.opcode().is_jcc()
                || matches!(
                    op,
                    Opcode::JECXZ | Opcode::LOOP | Opcode::LOOPZ | Opcode::LOOPNZ
                ) =>
            {
                match rel {
                    Some(t) => XFlow::CondJump(t),
                    None => XFlow::Seq,
                }
            }
            _ => XFlow::Seq,
        };
        let (mnemonic, mut operands) = split(inst.to_string());
        if let Some(t) = match flow {
            XFlow::Call(t) | XFlow::Jump(t) | XFlow::CondJump(t) => Some(t),
            _ => None,
        } {
            operands = format!("{t:#x}");
        }
        Some(XInsn {
            len,
            mnemonic,
            operands,
            flow,
            mem,
            is_lea: op == Opcode::LEA,
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn decodes_flow_and_rip_relative() {
        // call rel32 (+0x10)
        let i = decode(0x1000, &[0xe8, 0x10, 0, 0, 0], true).unwrap();
        assert_eq!((i.len, i.flow), (5, XFlow::Call(0x1015)));
        // lea rdi, [rip + 0x200]
        let i = decode(0x2000, &[0x48, 0x8d, 0x3d, 0x00, 0x02, 0, 0], true).unwrap();
        assert_eq!(i.mem, Some(0x2207));
        assert!(i.is_lea && i.mnemonic == "lea");
        // call qword [rip + 0x100]  (import vía IAT/GOT)
        let i = decode(0x3000, &[0xff, 0x15, 0x00, 0x01, 0, 0], true).unwrap();
        assert_eq!((i.flow, i.mem), (XFlow::IndirectCall, Some(0x3106)));
        // jne -2, ret
        assert_eq!(
            decode(0x10, &[0x75, 0xfe], true).unwrap().flow,
            XFlow::CondJump(0x10)
        );
        assert_eq!(decode(0, &[0xc3], true).unwrap().flow, XFlow::Return);
        // x86 32: call [0x404000]
        let i = decode(0x401000, &[0xff, 0x15, 0x00, 0x40, 0x40, 0x00], false).unwrap();
        assert_eq!((i.flow, i.mem), (XFlow::IndirectCall, Some(0x404000)));
    }
}
