//! Stubs de importación (`__stubs`, `__auth_stubs`) y selector stubs (`__objc_stubs`).

use crate::model::{Stub, StubKind};
use reva_arch::arm64::{decode, Flow, Op};
use reva_core::{Diagnostics, Va};
use reva_macho::commands::S_SYMBOL_STUBS;
use reva_macho::{MachO, Ptr};

const INDIRECT_SYMBOL_LOCAL: u32 = 0x8000_0000;
const INDIRECT_SYMBOL_ABS: u32 = 0x4000_0000;

/// Resultado de ejecutar simbólicamente un stub en línea recta.
struct StubEval {
    /// Dirección de la que se cargó x1 (selref).
    x1_from: Option<Va>,
    /// Dirección de la GOT de la que salió el destino del `br`.
    got: Option<Va>,
    /// Destino directo (`b target`) si lo hay.
    direct: Option<Va>,
    /// Bytes consumidos hasta el salto final.
    len: u64,
}

fn eval_stub(img: &MachO, start: Va, max: u64) -> Option<StubEval> {
    let mut regs: [Option<Va>; 32] = [None; 32];
    let mut loaded_from: [Option<Va>; 32] = [None; 32];
    let mut x1_from = None;
    let mut pc = start;
    while pc < start + max {
        let w = img.read_u32(pc)?;
        let s = decode(pc, w);
        match s.op {
            Op::Adrp { rd, page } => regs[rd as usize & 31] = Some(page),
            Op::Adr { rd, addr } => regs[rd as usize & 31] = Some(addr),
            Op::AddImm { rd, rn, imm } => {
                regs[rd as usize & 31] = regs[rn as usize & 31].map(|v| v.wrapping_add(imm))
            }
            Op::Load { rt, rn, offset, .. } => {
                let ea = regs[rn as usize & 31].map(|v| v.wrapping_add_signed(offset));
                if rt == 1 {
                    x1_from = ea;
                }
                loaded_from[rt as usize & 31] = ea;
                regs[rt as usize & 31] = None;
            }
            Op::LoadLit { rt, addr, .. } => {
                loaded_from[rt as usize & 31] = Some(addr);
                regs[rt as usize & 31] = None;
            }
            _ => {}
        }
        pc += 4;
        match s.flow {
            Flow::IndirectJump(r) => {
                return Some(StubEval {
                    x1_from,
                    got: loaded_from[r as usize & 31],
                    direct: None,
                    len: pc - start,
                });
            }
            Flow::Jump(t) => {
                return Some(StubEval {
                    x1_from,
                    got: None,
                    direct: Some(t),
                    len: pc - start,
                })
            }
            Flow::Seq => {}
            _ => return None,
        }
    }
    None
}

fn import_name(img: &MachO, got: Va) -> Option<String> {
    match img.ptr(got) {
        Ptr::Import { name, .. } => Some(name),
        Ptr::Addr { va, .. } => img.symbol_name_at(va).map(str::to_string),
        _ => None,
    }
}

/// Lee la tabla de símbolos indirectos.
fn indirect_symbols(img: &MachO) -> Vec<u32> {
    let Some(d) = img.dysymtab else { return vec![] };
    let n = u64::from(d.nindirectsyms).min((img.data.len() as u64) / 4);
    (0..n)
        .filter_map(|i| {
            img.data
                .u32(u64::from(d.indirectsymoff) + i * 4, "indirect")
                .ok()
        })
        .collect()
}

/// Descubre y nombra todos los stubs.
pub fn find_stubs(img: &MachO, diag: &mut Diagnostics) -> Vec<Stub> {
    let mut out = Vec::new();
    let indirect = indirect_symbols(img);
    let secs: Vec<_> = img.sections().cloned().collect();
    for s in &secs {
        let len = img.readable_len(s.addr, s.size);
        match s.sectname.as_str() {
            "__stubs" | "__auth_stubs" => {
                let size = if s.kind() == S_SYMBOL_STUBS && s.reserved2 > 0 {
                    u64::from(s.reserved2)
                } else {
                    12
                };
                for i in 0..len / size {
                    let a = s.addr + i * size;
                    let ev = eval_stub(img, a, size);
                    let got = ev.as_ref().and_then(|e| e.got);
                    let by_ptr = got.and_then(|g| import_name(img, g));
                    let by_indirect = indirect
                        .get((u64::from(s.reserved1) + i) as usize)
                        .filter(|&&x| x & (INDIRECT_SYMBOL_LOCAL | INDIRECT_SYMBOL_ABS) == 0)
                        .and_then(|&x| img.symbols.get(x as usize))
                        .map(|sym| sym.name.clone());
                    let name = by_ptr
                        .or(by_indirect)
                        .unwrap_or_else(|| format!("stub_{a:X}"));
                    out.push(Stub {
                        address: a,
                        size,
                        kind: StubKind::Import,
                        name,
                        selector: None,
                        got,
                    });
                }
            }
            "__objc_stubs" => {
                let mut a = s.addr;
                let end = s.addr + len;
                while a < end {
                    let Some(ev) = eval_stub(img, a, 64) else {
                        diag.warn_at("stubs", a, "selector stub no reconocido");
                        break;
                    };
                    let sel = ev
                        .x1_from
                        .and_then(|f| img.ptr(f).addr())
                        .and_then(|p| img.cstring(p, 1024));
                    let mut size = ev.len;
                    // Relleno `brk` tras el salto (stubs "fast" de 32 bytes).
                    while a + size < end
                        && img
                            .read_u32(a + size)
                            .is_some_and(|w| w & 0xffe0_001f == 0xd420_0000)
                    {
                        size += 4;
                    }
                    let got = ev.got.or(ev.direct);
                    let name = match &sel {
                        Some(sel) => format!("_objc_msgSend${sel}"),
                        None => format!("objc_stub_{a:X}"),
                    };
                    out.push(Stub {
                        address: a,
                        size,
                        kind: StubKind::ObjcSelector,
                        name,
                        selector: sel,
                        got,
                    });
                    a += size.max(4);
                }
            }
            _ => {}
        }
    }
    // ELF/PE: thunks de import dentro del código (`adrp x16/x17; ldr; br`) que
    // saltan a través de una entrada de la IAT/GOT con import.
    if img.format != reva_macho::Format::MachO && !img.binds.is_empty() {
        let known: std::collections::HashSet<Va> = out.iter().map(|s| s.address).collect();
        for s in &secs {
            if !s.has_code() || s.sectname == "__stubs" {
                continue;
            }
            let len = img.readable_len(s.addr, s.size);
            let mut a = s.addr;
            while a + 12 <= s.addr + len {
                let w = img.read_u32(a).unwrap_or(0);
                if w & 0x9f00_001e == 0x9000_0010 && !known.contains(&a) {
                    if let Some(ev) = eval_stub(img, a, 16) {
                        if let Some(name) = ev.got.and_then(|g| match img.ptr(g) {
                            Ptr::Import { name, .. } => Some(name),
                            _ => None,
                        }) {
                            out.push(Stub {
                                address: a,
                                size: ev.len,
                                kind: StubKind::Import,
                                name,
                                selector: None,
                                got: ev.got,
                            });
                            a += ev.len;
                            continue;
                        }
                    }
                }
                a += 4;
            }
        }
    }
    out.sort_by_key(|s| s.address);
    out
}
