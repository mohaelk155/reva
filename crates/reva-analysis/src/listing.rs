//! Listado anotado (estilo IDA) de funciones o rangos. Lo comparten el CLI,
//! la GUI y los exportadores.

use crate::model::{Function, StringKind, XrefKind};
use crate::Analysis;
use reva_arch::arm64::{decode, render, Flow, Op};
use reva_core::Va;
use reva_macho::{MachO, Ptr};
use serde::Serialize;
use std::collections::HashSet;

#[derive(Debug, Clone, Serialize)]
pub struct Line {
    pub addr: Va,
    pub word: u32,
    /// Etiqueta antes de la instrucción (`loc_…`, nombre de función).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub mnemonic: String,
    pub operands: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// Destino de código navegable (salto/llamada).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<Va>,
    /// Bytes en hex para ISAs de longitud variable (x86); en ARM64 se usa `word`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<String>,
}

impl Line {
    /// Bytes de la instrucción en hex (independiente de la ISA).
    pub fn hex(&self) -> String {
        self.bytes
            .clone()
            .unwrap_or_else(|| format!("{:08x}", self.word))
    }
}

fn is_x86(img: &MachO) -> bool {
    matches!(img.arch(), reva_core::Arch::X86 | reva_core::Arch::X86_64)
}

/// Línea x86 en `pc` (None si no decodifica).
pub fn x86_line(img: &MachO, a: &Analysis, f: Option<&Function>, pc: Va) -> Option<(Line, u64)> {
    let i = crate::x86::insn_at(img, pc)?;
    let n = u64::from(i.len);
    let raw = img.read_bytes(pc, n)?;
    let bytes: String = raw.iter().map(|b| format!("{b:02x}")).collect();
    let mut operands = i.operands.clone();
    let mut target = None;
    use reva_arch::x86::XFlow;
    if let XFlow::Call(t) | XFlow::Jump(t) | XFlow::CondJump(t) = i.flow {
        operands = code_name(a, f, t);
        target = Some(t);
    }
    let mut comment = a.indirect_names.get(&pc).map(|n| format!("→ {n}"));
    if comment.is_none() {
        if let Some(m) = i.mem {
            let in_code = img.section_containing(m).is_some_and(|s| s.has_code());
            comment = Some(if in_code {
                code_name(a, f, m)
            } else {
                describe_data(img, a, m)
            });
        }
    }
    Some((
        Line {
            addr: pc,
            word: 0,
            label: None,
            mnemonic: i.mnemonic,
            operands,
            comment,
            target,
            bytes: Some(bytes),
        },
        n,
    ))
}

fn trunc(s: &str, n: usize) -> String {
    let clean: String = s.chars().map(|c| if c == '\n' { '⏎' } else { c }).collect();
    if clean.chars().count() > n {
        let t: String = clean.chars().take(n).collect();
        format!("{t}…")
    } else {
        clean
    }
}

/// Descripción legible de una dirección de datos.
pub fn describe_data(img: &MachO, a: &Analysis, t: Va) -> String {
    if let Some(s) = a.string_at(t) {
        return match s.kind {
            StringKind::CFString => format!("@\"{}\"", trunc(&s.value, 80)),
            StringKind::ObjcMethName => format!("sel \"{}\"", trunc(&s.value, 80)),
            StringKind::ObjcClassName => format!("class name \"{}\"", s.value),
            _ => format!("\"{}\"", trunc(&s.value, 80)),
        };
    }
    if let Some(n) = a.name(t) {
        if let Some(sel) = n.strip_prefix("selRef_") {
            return format!("{n}  (sel \"{sel}\")");
        }
        return n.to_string();
    }
    match img.ptr(t) {
        Ptr::Import { name, .. }
            if img
                .section_containing(t)
                .is_some_and(|s| s.sectname.contains("got") || s.sectname.contains("ptr")) =>
        {
            return format!("&{name}");
        }
        _ => {}
    }
    match img.section_containing(t) {
        Some(s) => format!("{}+{:#x}", s.full_name(), t - s.addr),
        None => format!("{t:#x}"),
    }
}

fn code_name(a: &Analysis, f: Option<&Function>, t: Va) -> String {
    if let Some(n) = a.display_name(t) {
        return n.to_string();
    }
    if f.is_some_and(|f| f.contains(t)) {
        return format!("loc_{t:X}");
    }
    a.describe(t)
}

/// Una línea para la instrucción en `pc`.
pub fn line(img: &MachO, a: &Analysis, f: Option<&Function>, pc: Va, w: u32) -> Line {
    let s = decode(pc, w);
    let (mnemonic, mut operands) = render(pc, w);
    let mut comment: Option<String> = None;
    let mut target = None;

    if let Some(t) = s.flow.target() {
        let hex = format!("{t:#x}");
        operands = operands.replace(&hex, &code_name(a, f, t));
        target = Some(t);
    }
    if let Some(ms) = a.msgsend_at(pc) {
        let mut c = ms.label.clone();
        if let Some(imp) = ms.imp {
            c.push_str(&format!("  → {imp:#x}"));
        }
        if ms.by_unique_impl {
            c.push_str("  (implementador único)");
        }
        comment = Some(c);
    } else if let Some(n) = a.indirect_names.get(&pc) {
        comment = Some(format!("→ {n}"));
    } else if let Some(iv) = a.ivar_accesses.get(&pc) {
        comment = Some(iv.clone());
    }
    match s.op {
        Op::Adrp { .. } => {
            if let Some(&t) = a.adrp_pairs.get(&pc) {
                comment = Some(describe_data(img, a, t));
            }
        }
        Op::Adr { addr, .. } => {
            let in_code = img
                .section_containing(addr)
                .is_some_and(|s| s.has_code() || s.sectname == "__text");
            comment = Some(if in_code {
                code_name(a, f, addr)
            } else {
                describe_data(img, a, addr)
            });
        }
        _ => {}
    }
    if comment.is_none() && !matches!(s.flow, Flow::Call(_) | Flow::Jump(_) | Flow::CondJump(_)) {
        let refs: Vec<String> = a
            .xrefs_from(pc)
            .iter()
            .filter(|x| {
                matches!(
                    x.kind,
                    XrefKind::AddrOf
                        | XrefKind::Read
                        | XrefKind::Write
                        | XrefKind::Call
                        | XrefKind::TailCall
                )
            })
            .map(|x| match x.kind {
                XrefKind::Call | XrefKind::TailCall => code_name(a, f, x.to),
                XrefKind::Write => format!("[w] {}", describe_data(img, a, x.to)),
                _ => describe_data(img, a, x.to),
            })
            .collect();
        if !refs.is_empty() {
            comment = Some(refs.join(", "));
        }
    }
    if let Some(jt) = f.and_then(|f| f.jump_tables.iter().find(|j| j.branch == pc)) {
        comment = Some(format!(
            "switch: {} casos{} → tabla {:#x} (entradas de {} B)",
            jt.targets.len(),
            if jt.bounded { "" } else { " (sin cota)" },
            jt.table,
            jt.entry_size
        ));
    }
    Line {
        addr: pc,
        word: w,
        label: None,
        mnemonic,
        operands,
        comment,
        target,
        bytes: None,
    }
}

/// Listado completo de una función, con etiquetas de bloque.
pub fn function_lines(img: &MachO, a: &Analysis, f: &Function) -> Vec<Line> {
    let mut labels: HashSet<Va> = HashSet::new();
    for b in &f.blocks {
        for &s in &b.succs {
            labels.insert(s);
        }
    }
    let mut out = Vec::with_capacity(f.insn_count);
    let mut last_end = None;
    for b in &f.blocks {
        let mut pc = b.start;
        if last_end.is_some_and(|e| e != b.start) {
            // Hueco entre bloques (código no alcanzado, datos inline…).
            out.push(Line {
                addr: b.start,
                word: 0,
                label: Some(String::new()),
                mnemonic: String::new(),
                operands: String::new(),
                comment: None,
                target: None,
                bytes: None,
            });
        }
        while pc < b.end && is_x86(img) {
            let Some((mut l, n)) = x86_line(img, a, Some(f), pc) else {
                break;
            };
            if pc == f.start {
                l.label = Some(a.display_name(f.start).unwrap_or(&f.name).to_string());
            } else if labels.contains(&pc) && pc == b.start {
                l.label = Some(format!("loc_{pc:X}"));
            }
            out.push(l);
            pc += n.max(1);
        }
        while pc < b.end {
            let Some(w) = img.read_u32(pc) else { break };
            let mut l = line(img, a, Some(f), pc, w);
            if pc == f.start {
                l.label = Some(a.display_name(f.start).unwrap_or(&f.name).to_string());
            } else if labels.contains(&pc) && pc == b.start {
                l.label = Some(format!("loc_{pc:X}"));
            }
            out.push(l);
            pc += 4;
        }
        last_end = Some(b.end);
    }
    out
}

/// `count` instrucciones lineales desde `start`.
pub fn linear_lines(img: &MachO, a: &Analysis, start: Va, count: usize) -> Vec<Line> {
    let mut out = Vec::with_capacity(count);
    if is_x86(img) {
        let mut pc = start;
        for _ in 0..count {
            let f = a.function_containing(pc);
            let Some((mut l, n)) = x86_line(img, a, f, pc) else {
                // Byte no decodificable: muéstralo como dato.
                let Some(b) = img.read_bytes(pc, 1).and_then(|b| b.first().copied()) else {
                    break;
                };
                out.push(Line {
                    addr: pc,
                    word: 0,
                    label: None,
                    mnemonic: "db".into(),
                    operands: format!("{b:#04x}"),
                    comment: None,
                    target: None,
                    bytes: Some(format!("{b:02x}")),
                });
                pc += 1;
                continue;
            };
            if a.function(pc).is_some() {
                l.label = a.display_name(pc).map(str::to_string);
            }
            out.push(l);
            pc += n.max(1);
        }
        return out;
    }
    let mut pc = start & !3;
    for _ in 0..count {
        let Some(w) = img.read_u32(pc) else { break };
        let f = a.function_containing(pc);
        let mut l = line(img, a, f, pc, w);
        if a.function(pc).is_some() {
            l.label = a.name(pc).map(str::to_string);
        }
        out.push(l);
        pc += 4;
    }
    out
}

/// Texto de una línea de listado (sin la etiqueta), estilo IDA:
/// `  dirección  palabra  mnemónico operandos   ; comentario`.
pub fn format_line(l: &Line) -> String {
    let c = l
        .comment
        .as_ref()
        .map(|c| format!("  ; {c}"))
        .unwrap_or_default();
    let ops = if l.operands.is_empty() {
        String::new()
    } else {
        format!(" {}", l.operands)
    };
    let text = format!("{:<8}{}", l.mnemonic, ops);
    let w = if l.bytes.is_some() { 20 } else { 8 };
    let row = format!("  {:>12x}  {:<w$}  {text:<44}{c}", l.addr, l.hex());
    row.trim_end().to_string()
}

/// Listado completo como texto, con etiquetas en su propia línea.
pub fn format_lines(lines: &[Line]) -> Vec<String> {
    let mut out = Vec::with_capacity(lines.len() + lines.len() / 4);
    for l in lines {
        if let Some(lb) = &l.label {
            if lb.is_empty() {
                out.push("                  ; ··· hueco ···".to_string());
                continue;
            }
            out.push(format!("{lb}:"));
        }
        out.push(format_line(l));
    }
    out
}
