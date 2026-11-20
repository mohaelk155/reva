//! Binds clásicos (`LC_DYLD_INFO[_ONLY]`): opcodes de bind, weak y lazy.
//!
//! Los binarios anteriores a iOS 15 / macOS 12 (y muchos ofuscados) no usan
//! chained fixups. Sin esto, superclases como `NSObject` o los `__got`
//! saldrían como punteros nulos.

use crate::commands::Segment;
use crate::reader::Cursor;
use reva_core::{Diagnostics, Va};
use serde::Serialize;

/// Tipo de stream de binds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BindStream {
    Regular,
    Weak,
    Lazy,
}

/// Un bind resuelto.
#[derive(Debug, Clone, Serialize)]
pub struct Bind {
    pub location: Va,
    pub symbol: String,
    pub lib_ordinal: i32,
    pub addend: i64,
    pub weak_import: bool,
    pub stream: BindStream,
}

/// Tope absoluto de binds (además del límite por tamaño de fichero).
const MAX_BINDS: usize = 4_000_000;

/// Interpreta un stream de opcodes de bind.
///
/// `limit` acota el total de binds en `out` (normalmente nº de punteros que
/// caben en el fichero): un stream hostil no puede agotar la memoria.
pub fn parse_binds(
    data: &[u8],
    stream: BindStream,
    segments: &[Segment],
    ptr_size: u64,
    limit: usize,
    out: &mut Vec<Bind>,
    diag: &mut Diagnostics,
) {
    let limit = limit.min(MAX_BINDS);
    let mut c = Cursor::new(data);
    let mut ordinal: i32 = 0;
    let mut symbol = String::new();
    let mut weak_import = false;
    let mut addend: i64 = 0;
    let mut seg_index: Option<usize> = None;
    let mut offset: u64 = 0;

    let emit = |seg_index: Option<usize>,
                offset: u64,
                symbol: &str,
                ordinal,
                addend,
                weak_import,
                out: &mut Vec<Bind>,
                diag: &mut Diagnostics|
     -> bool {
        if out.len() >= limit {
            diag.error("binds", "demasiados binds; se detiene el parseo");
            return false;
        }
        let Some(seg) = seg_index.and_then(|i| segments.get(i)) else {
            diag.warn("binds", format!("bind de '{symbol}' en segmento inválido"));
            return true;
        };
        if offset >= seg.vmsize.max(seg.filesize) {
            diag.warn_at(
                "binds",
                seg.vmaddr.wrapping_add(offset),
                format!("bind de '{symbol}' fuera de {}", seg.segname),
            );
            return true;
        }
        out.push(Bind {
            location: seg.vmaddr + offset,
            symbol: symbol.to_string(),
            lib_ordinal: ordinal,
            addend,
            weak_import,
            stream,
        });
        true
    };

    while let Some(byte) = c.u8() {
        let op = byte & 0xf0;
        let imm = byte & 0x0f;
        let ok = match op {
            0x00 => {
                // DONE: en el stream lazy separa entradas; en los demás termina.
                if stream != BindStream::Lazy {
                    break;
                }
                true
            }
            0x10 => {
                ordinal = i32::from(imm);
                true
            }
            0x20 => match c.uleb() {
                Some(v) => {
                    ordinal = v as i32;
                    true
                }
                None => false,
            },
            0x30 => {
                ordinal = if imm == 0 {
                    0
                } else {
                    i32::from((0xf0 | imm) as i8)
                };
                true
            }
            0x40 => match c.cstr() {
                Some(s) => {
                    symbol = String::from_utf8_lossy(s).into_owned();
                    weak_import = imm & 0x1 != 0;
                    true
                }
                None => false,
            },
            0x50 => true, // SET_TYPE_IMM (pointer / text abs / pcrel)
            0x60 => match c.sleb() {
                Some(v) => {
                    addend = v;
                    true
                }
                None => false,
            },
            0x70 => match c.uleb() {
                Some(v) => {
                    seg_index = Some(usize::from(imm));
                    offset = v;
                    true
                }
                None => false,
            },
            0x80 => match c.uleb() {
                Some(v) => {
                    offset = offset.wrapping_add(v);
                    true
                }
                None => false,
            },
            0x90 => {
                let r = emit(
                    seg_index,
                    offset,
                    &symbol,
                    ordinal,
                    addend,
                    weak_import,
                    out,
                    diag,
                );
                offset = offset.wrapping_add(ptr_size);
                r
            }
            0xa0 => {
                let r = emit(
                    seg_index,
                    offset,
                    &symbol,
                    ordinal,
                    addend,
                    weak_import,
                    out,
                    diag,
                );
                match c.uleb() {
                    Some(v) => {
                        offset = offset.wrapping_add(v).wrapping_add(ptr_size);
                        r
                    }
                    None => false,
                }
            }
            0xb0 => {
                let r = emit(
                    seg_index,
                    offset,
                    &symbol,
                    ordinal,
                    addend,
                    weak_import,
                    out,
                    diag,
                );
                offset = offset.wrapping_add(u64::from(imm) * ptr_size + ptr_size);
                r
            }
            0xc0 => match (c.uleb(), c.uleb()) {
                (Some(count), Some(skip)) => {
                    let mut r = true;
                    for _ in 0..count.min(limit as u64) {
                        r = emit(
                            seg_index,
                            offset,
                            &symbol,
                            ordinal,
                            addend,
                            weak_import,
                            out,
                            diag,
                        );
                        if !r {
                            break;
                        }
                        offset = offset.wrapping_add(skip).wrapping_add(ptr_size);
                    }
                    r
                }
                _ => false,
            },
            0xd0 => {
                diag.warn(
                    "binds",
                    "BIND_OPCODE_THREADED (arm64e pre-iOS 13) no soportado aún",
                );
                false
            }
            _ => {
                diag.warn(
                    "binds",
                    format!("opcode de bind desconocido {byte:#04x} en {}", c.pos()),
                );
                false
            }
        };
        if !ok {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg() -> Segment {
        Segment {
            segname: "__DATA".into(),
            vmaddr: 0x8000,
            vmsize: 0x1000,
            fileoff: 0,
            filesize: 0x1000,
            maxprot: 3,
            initprot: 3,
            flags: 0,
            sections: vec![],
        }
    }

    #[test]
    fn simple_stream() {
        // ordinal 1, symbol "_foo", seg 0 off 0x10, DO_BIND, DO_BIND_ULEB_TIMES(2, skip 8), DONE
        let mut s = vec![0x11, 0x40];
        s.extend_from_slice(b"_foo\0");
        s.extend_from_slice(&[0x70, 0x10, 0x90, 0xc0, 0x02, 0x08, 0x00]);
        let mut out = vec![];
        let mut d = Diagnostics::default();
        parse_binds(&s, BindStream::Regular, &[seg()], 8, 1000, &mut out, &mut d);
        let locs: Vec<u64> = out.iter().map(|b| b.location).collect();
        assert_eq!(locs, vec![0x8010, 0x8018, 0x8028]);
        assert!(out.iter().all(|b| b.symbol == "_foo" && b.lib_ordinal == 1));
    }

    #[test]
    fn hostile_count_is_capped() {
        // DO_BIND_ULEB_TIMES con count enorme pero offsets fuera de rango → warnings, sin colgarse.
        let s = [0x70, 0x00, 0xc0, 0xff, 0xff, 0xff, 0xff, 0x0f, 0x00];
        let mut out = vec![];
        let mut d = Diagnostics::default();
        parse_binds(&s, BindStream::Regular, &[seg()], 8, 64, &mut out, &mut d);
        assert!(out.len() <= 64);
    }
}
