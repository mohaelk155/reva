//! Tabla de símbolos (`nlist`), export trie y `LC_FUNCTION_STARTS`.

use crate::reader::{Bytes, Cursor};
use reva_core::{Diagnostics, Va};
use serde::Serialize;
use std::collections::HashSet;

pub const N_STAB: u8 = 0xe0;
pub const N_PEXT: u8 = 0x10;
pub const N_TYPE: u8 = 0x0e;
pub const N_EXT: u8 = 0x01;
pub const N_UNDF: u8 = 0x0;
pub const N_ABS: u8 = 0x2;
pub const N_SECT: u8 = 0xe;
pub const N_INDR: u8 = 0xa;
pub const N_WEAK_REF: u16 = 0x0040;
pub const N_WEAK_DEF: u16 = 0x0080;
pub const N_ARM_THUMB_DEF: u16 = 0x0008;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SymbolKind {
    /// Definido en este binario y no exportado.
    Local,
    /// Definido y visible fuera (`N_EXT`).
    External,
    /// Importado de otra imagen.
    Undefined,
    /// Valor absoluto.
    Absolute,
    /// Indirecto (alias).
    Indirect,
    /// Entrada de depuración (STAB).
    Debug,
}

#[derive(Debug, Clone, Serialize)]
pub struct Symbol {
    pub name: String,
    pub address: Va,
    pub kind: SymbolKind,
    /// Índice de sección 1-based (0 = ninguna).
    pub section: u8,
    pub weak: bool,
    pub thumb: bool,
    /// Ordinal de librería para símbolos importados.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lib_ordinal: Option<i32>,
}

/// Lee los `nlist`/`nlist_64`.
pub fn parse_symtab(
    b: Bytes,
    symoff: u32,
    nsyms: u32,
    stroff: u32,
    strsize: u32,
    is_64: bool,
    diag: &mut Diagnostics,
) -> Vec<Symbol> {
    let entry = if is_64 { 16u64 } else { 12u64 };
    let mut out = Vec::new();
    let avail = (b.len() as u64).saturating_sub(u64::from(symoff)) / entry;
    if u64::from(nsyms) > avail {
        diag.error(
            "symbols",
            format!("nsyms={nsyms} excede el fichero (caben {avail})"),
        );
    }
    let str_end = u64::from(stroff)
        .saturating_add(u64::from(strsize))
        .min(b.len() as u64);
    let strtab = b
        .sub(
            u64::from(stroff),
            str_end.saturating_sub(u64::from(stroff)),
            "strtab",
        )
        .ok();
    if strtab.is_none() {
        diag.error("symbols", "string table fuera del fichero");
    }
    out.reserve(u64::from(nsyms).min(avail) as usize);
    for i in 0..u64::from(nsyms).min(avail) {
        let o = u64::from(symoff) + i * entry;
        let (Ok(strx), Ok(n_type), Ok(n_sect), Ok(n_desc)) = (
            b.u32(o, "n_strx"),
            b.u8(o + 4, "n_type"),
            b.u8(o + 5, "n_sect"),
            b.u16(o + 6, "n_desc"),
        ) else {
            break;
        };
        let value = if is_64 {
            b.u64(o + 8, "n_value").unwrap_or(0)
        } else {
            u64::from(b.u32(o + 8, "n_value").unwrap_or(0))
        };
        let name = strtab
            .and_then(|s| s.cstring(u64::from(strx), 64 * 1024))
            .unwrap_or_default();
        let kind = if n_type & N_STAB != 0 {
            SymbolKind::Debug
        } else {
            match n_type & N_TYPE {
                N_UNDF if value == 0 => SymbolKind::Undefined,
                N_UNDF => SymbolKind::External, // common symbol
                N_ABS => SymbolKind::Absolute,
                N_INDR => SymbolKind::Indirect,
                _ if n_type & N_EXT != 0 && n_type & N_PEXT == 0 => SymbolKind::External,
                _ => SymbolKind::Local,
            }
        };
        let lib_ordinal = (kind == SymbolKind::Undefined).then(|| {
            let o = (n_desc >> 8) & 0xff;
            match o {
                0xfe => -2,
                0xff => -1,
                0xfd => -3,
                x => i32::from(x),
            }
        });
        out.push(Symbol {
            name,
            address: value,
            kind,
            section: n_sect,
            weak: n_desc & (N_WEAK_REF | N_WEAK_DEF) != 0,
            thumb: n_desc & N_ARM_THUMB_DEF != 0,
            lib_ordinal,
        });
    }
    out
}

/// Símbolo exportado (export trie).
#[derive(Debug, Clone, Serialize)]
pub struct Export {
    pub name: String,
    /// vmaddr (base + offset del trie). `None` en re-exports.
    pub address: Option<Va>,
    pub flags: u64,
    pub kind: ExportKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reexport: Option<(i32, String)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolver: Option<Va>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportKind {
    Regular,
    ThreadLocal,
    Absolute,
    Unknown,
}

const EXPORT_SYMBOL_FLAGS_WEAK_DEFINITION: u64 = 0x04;
const EXPORT_SYMBOL_FLAGS_REEXPORT: u64 = 0x08;
const EXPORT_SYMBOL_FLAGS_STUB_AND_RESOLVER: u64 = 0x10;
const MAX_EXPORTS: usize = 2_000_000;

/// Recorre el export trie. Protegido contra ciclos y profundidad excesiva.
pub fn parse_export_trie(data: &[u8], base: Va, diag: &mut Diagnostics) -> Vec<Export> {
    let mut out = Vec::new();
    if data.is_empty() {
        return out;
    }
    let mut visited = HashSet::new();
    // Pila explícita (sin recursión): (offset nodo, prefijo).
    let mut stack: Vec<(usize, Vec<u8>)> = vec![(0, Vec::new())];
    while let Some((node, prefix)) = stack.pop() {
        if !visited.insert(node) {
            diag.warn(
                "exports",
                format!("ciclo en el export trie (nodo {node:#x})"),
            );
            continue;
        }
        if out.len() >= MAX_EXPORTS || prefix.len() > 4096 {
            diag.error("exports", "export trie excesivo; se trunca");
            break;
        }
        let mut c = Cursor::at(data, node);
        let Some(term_size) = c.uleb() else {
            diag.warn("exports", format!("nodo {node:#x} truncado"));
            continue;
        };
        let children_at = c.pos().saturating_add(term_size as usize);
        if term_size > 0 {
            let flags = c.uleb().unwrap_or(0);
            let name = String::from_utf8_lossy(&prefix).into_owned();
            let kind = match flags & 3 {
                0 => ExportKind::Regular,
                1 => ExportKind::ThreadLocal,
                2 => ExportKind::Absolute,
                _ => ExportKind::Unknown,
            };
            if flags & EXPORT_SYMBOL_FLAGS_REEXPORT != 0 {
                let ord = c.uleb().unwrap_or(0) as i32;
                let imported = c
                    .cstr()
                    .map(|s| String::from_utf8_lossy(s).into_owned())
                    .unwrap_or_default();
                out.push(Export {
                    name,
                    address: None,
                    flags,
                    kind,
                    reexport: Some((ord, imported)),
                    resolver: None,
                });
            } else {
                let addr = c.uleb().unwrap_or(0);
                let resolver = if flags & EXPORT_SYMBOL_FLAGS_STUB_AND_RESOLVER != 0 {
                    c.uleb().map(|r| base.wrapping_add(r))
                } else {
                    None
                };
                let address = if kind == ExportKind::Absolute {
                    addr
                } else {
                    base.wrapping_add(addr)
                };
                out.push(Export {
                    name,
                    address: Some(address),
                    flags,
                    kind,
                    reexport: None,
                    resolver,
                });
            }
            let _ = flags & EXPORT_SYMBOL_FLAGS_WEAK_DEFINITION;
        }
        let mut c = Cursor::at(data, children_at);
        let Some(n) = c.u8() else { continue };
        for _ in 0..n {
            let (Some(edge), Some(child)) = (c.cstr(), c.uleb()) else {
                diag.warn("exports", format!("hijo truncado en nodo {node:#x}"));
                break;
            };
            let mut p = prefix.clone();
            p.extend_from_slice(edge);
            stack.push((child as usize, p));
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// `LC_FUNCTION_STARTS`: deltas ULEB desde `__TEXT`, terminados en 0.
pub fn parse_function_starts(data: &[u8], text_vmaddr: Va) -> Vec<Va> {
    let mut out = Vec::new();
    let mut c = Cursor::new(data);
    let mut addr = text_vmaddr;
    while let Some(d) = c.uleb() {
        if d == 0 {
            break;
        }
        addr = addr.wrapping_add(d);
        out.push(addr);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn function_starts() {
        assert_eq!(
            parse_function_starts(&[0x80, 0x80, 0x01, 0x10, 0x00], 0),
            vec![0x4000, 0x4010]
        );
    }

    #[test]
    fn trie_cycle_is_detected() {
        // nodo raíz: no terminal, 1 hijo "a" → offset 0 (ciclo)
        let data = [0x00, 0x01, b'a', 0x00, 0x00];
        let mut d = Diagnostics::default();
        let e = parse_export_trie(&data, 0, &mut d);
        assert!(e.is_empty());
        assert!(!d.is_empty());
    }
}
