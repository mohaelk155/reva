//! `LC_DYLD_CHAINED_FIXUPS`: cabecera, imports y recorrido de cadenas.
//!
//! Formatos de puntero soportados (ver `mach-o/fixup-chains.h`):
//!
//! | id | formato                  | stride | tamaño | rebase target   |
//! |----|--------------------------|--------|--------|-----------------|
//! | 1  | ARM64E                   | 8      | 8      | vmaddr          |
//! | 2  | PTR_64                   | 4      | 8      | vmaddr          |
//! | 3  | PTR_32                   | 4      | 4      | vmaddr          |
//! | 4  | PTR_32_CACHE             | 4      | 4      | offset          |
//! | 5  | PTR_32_FIRMWARE          | 4      | 4      | vmaddr          |
//! | 6  | PTR_64_OFFSET            | 4      | 8      | offset          |
//! | 7  | ARM64E_KERNEL            | 4      | 8      | offset          |
//! | 8  | PTR_64_KERNEL_CACHE      | 4      | 8      | offset          |
//! | 9  | ARM64E_USERLAND          | 8      | 8      | offset          |
//! | 10 | ARM64E_FIRMWARE          | 4      | 8      | vmaddr          |
//! | 11 | X86_64_KERNEL_CACHE      | 1      | 8      | offset          |
//! | 12 | ARM64E_USERLAND24        | 8      | 8      | offset          |
//!
//! Los formatos 13/14 (caché compartida) se reportan como no soportados.

use crate::commands::Segment;
use crate::reader::Bytes;
use reva_core::{Diagnostics, Va};
use serde::Serialize;

pub const DYLD_CHAINED_PTR_START_NONE: u16 = 0xffff;
pub const DYLD_CHAINED_PTR_START_MULTI: u16 = 0x8000;
pub const DYLD_CHAINED_PTR_START_LAST: u16 = 0x8000;

/// Formato de puntero de una cadena.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PointerFormat(pub u16);

impl PointerFormat {
    pub fn name(self) -> &'static str {
        match self.0 {
            1 => "DYLD_CHAINED_PTR_ARM64E",
            2 => "DYLD_CHAINED_PTR_64",
            3 => "DYLD_CHAINED_PTR_32",
            4 => "DYLD_CHAINED_PTR_32_CACHE",
            5 => "DYLD_CHAINED_PTR_32_FIRMWARE",
            6 => "DYLD_CHAINED_PTR_64_OFFSET",
            7 => "DYLD_CHAINED_PTR_ARM64E_KERNEL",
            8 => "DYLD_CHAINED_PTR_64_KERNEL_CACHE",
            9 => "DYLD_CHAINED_PTR_ARM64E_USERLAND",
            10 => "DYLD_CHAINED_PTR_ARM64E_FIRMWARE",
            11 => "DYLD_CHAINED_PTR_X86_64_KERNEL_CACHE",
            12 => "DYLD_CHAINED_PTR_ARM64E_USERLAND24",
            13 => "DYLD_CHAINED_PTR_ARM64E_SHARED_CACHE",
            14 => "DYLD_CHAINED_PTR_ARM64E_SEGMENTED",
            _ => "DYLD_CHAINED_PTR_UNKNOWN",
        }
    }

    /// Bytes entre unidades de `next`.
    pub fn stride(self) -> Option<u64> {
        Some(match self.0 {
            1 | 9 | 12 => 8,
            2 | 3 | 4 | 5 | 6 | 7 | 8 | 10 => 4,
            11 => 1,
            _ => return None,
        })
    }

    /// Tamaño del puntero en memoria.
    pub fn ptr_size(self) -> u64 {
        match self.0 {
            3..=5 => 4,
            _ => 8,
        }
    }

    pub fn is_arm64e(self) -> bool {
        matches!(self.0, 1 | 7 | 9 | 10 | 12)
    }

    /// ¿El target de un rebase es un offset desde la base de la imagen?
    fn rebase_is_offset(self) -> bool {
        matches!(self.0, 4 | 6 | 7 | 8 | 9 | 11 | 12)
    }
}

/// Clave PAC de un puntero autenticado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum PacKey {
    IA,
    IB,
    DA,
    DB,
}

impl PacKey {
    fn from_bits(b: u64) -> PacKey {
        match b & 3 {
            0 => PacKey::IA,
            1 => PacKey::IB,
            2 => PacKey::DA,
            _ => PacKey::DB,
        }
    }
}

/// Metadatos de autenticación (arm64e).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PacInfo {
    pub key: PacKey,
    pub diversity: u16,
    pub addr_div: bool,
}

/// Qué hace dyld en una ubicación.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FixupKind {
    /// Puntero interno. `target` ya es una vmaddr absoluta (sin slide).
    Rebase {
        target: Va,
        #[serde(skip_serializing_if = "Option::is_none")]
        pac: Option<PacInfo>,
    },
    /// Puntero a un símbolo importado (`import` = índice en `imports`).
    Bind {
        import: u32,
        addend: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pac: Option<PacInfo>,
    },
}

/// Una entrada de la cadena.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Fixup {
    /// Dirección donde vive el puntero.
    pub location: Va,
    /// Valor crudo en disco.
    pub raw: u64,
    #[serde(flatten)]
    pub kind: FixupKind,
}

/// Símbolo importado.
#[derive(Debug, Clone, Serialize)]
pub struct Import {
    pub name: String,
    /// Ordinal de librería: >0 índice 1-based en las dylibs,
    /// 0 = self, -1 = ejecutable principal, -2 = flat lookup, -3 = weak lookup.
    pub lib_ordinal: i32,
    pub weak: bool,
    pub addend: i64,
}

/// Cadenas de un segmento.
#[derive(Debug, Clone, Serialize)]
pub struct SegmentStarts {
    pub segment_index: usize,
    pub segment: String,
    pub page_size: u16,
    pub pointer_format: PointerFormat,
    pub pointer_format_name: &'static str,
    pub segment_offset: u64,
    pub max_valid_pointer: u32,
    pub page_count: u16,
}

/// Resultado de parsear `LC_DYLD_CHAINED_FIXUPS`.
#[derive(Debug, Clone, Serialize, Default)]
pub struct ChainedFixups {
    pub fixups_version: u32,
    pub imports_format: u32,
    pub symbols_format: u32,
    pub imports: Vec<Import>,
    pub segments: Vec<SegmentStarts>,
    /// Ordenado por `location`.
    pub fixups: Vec<Fixup>,
}

impl ChainedFixups {
    /// Busca el fixup en una ubicación exacta (búsqueda binaria).
    pub fn at(&self, location: Va) -> Option<&Fixup> {
        self.fixups
            .binary_search_by_key(&location, |f| f.location)
            .ok()
            .and_then(|i| self.fixups.get(i))
    }

    pub fn rebase_count(&self) -> usize {
        self.fixups
            .iter()
            .filter(|f| matches!(f.kind, FixupKind::Rebase { .. }))
            .count()
    }

    pub fn bind_count(&self) -> usize {
        self.fixups.len() - self.rebase_count()
    }
}

/// Ordinal de 8 bits con los valores especiales negativos.
fn ordinal8(v: u32) -> i32 {
    let v = v & 0xff;
    if v >= 0xf0 {
        v as i32 - 0x100
    } else {
        v as i32
    }
}

fn ordinal16(v: u64) -> i32 {
    let v = (v & 0xffff) as i32;
    if v >= 0xfff0 {
        v - 0x10000
    } else {
        v
    }
}

fn sign_extend(v: u64, bits: u32) -> i64 {
    let shift = 64 - bits;
    ((v << shift) as i64) >> shift
}

fn bits(v: u64, lo: u32, n: u32) -> u64 {
    (v >> lo) & ((1u64 << n) - 1)
}

/// Decodifica un puntero en disco. Devuelve `(kind, next)`.
///
/// `base` es la vmaddr de la imagen (para targets expresados como offset).
pub fn decode_pointer(
    fmt: PointerFormat,
    raw: u64,
    base: Va,
    max_valid_pointer: u32,
) -> Option<(FixupKind, u64)> {
    let f = fmt.0;
    let rebase = |t: u64| {
        if fmt.rebase_is_offset() {
            base.wrapping_add(t)
        } else {
            t
        }
    };
    match f {
        // ---- arm64e: auth=bit63, bind=bit62, next=11 bits @51 ----
        1 | 7 | 9 | 10 | 12 => {
            let auth = raw >> 63 & 1 == 1;
            let bind = raw >> 62 & 1 == 1;
            let next = bits(raw, 51, 11);
            let pac = || PacInfo {
                diversity: bits(raw, 32, 16) as u16,
                addr_div: bits(raw, 48, 1) == 1,
                key: PacKey::from_bits(bits(raw, 49, 2)),
            };
            let ord_bits = if f == 12 { 24 } else { 16 };
            let kind = match (auth, bind) {
                (false, false) => {
                    let target = bits(raw, 0, 43);
                    let high8 = bits(raw, 43, 8);
                    FixupKind::Rebase {
                        target: (high8 << 56) | rebase(target),
                        pac: None,
                    }
                }
                (false, true) => FixupKind::Bind {
                    import: bits(raw, 0, ord_bits) as u32,
                    addend: sign_extend(bits(raw, 32, 19), 19),
                    pac: None,
                },
                // Rebase autenticado: el target siempre es offset desde la base.
                (true, false) => FixupKind::Rebase {
                    target: base.wrapping_add(bits(raw, 0, 32)),
                    pac: Some(pac()),
                },
                (true, true) => FixupKind::Bind {
                    import: bits(raw, 0, ord_bits) as u32,
                    addend: 0,
                    pac: Some(pac()),
                },
            };
            Some((kind, next))
        }
        // ---- 64 bits genérico: bind=bit63, next=12 bits @51 ----
        2 | 6 => {
            let next = bits(raw, 51, 12);
            let kind = if raw >> 63 & 1 == 1 {
                FixupKind::Bind {
                    import: bits(raw, 0, 24) as u32,
                    addend: bits(raw, 24, 8) as i64,
                    pac: None,
                }
            } else {
                let target = bits(raw, 0, 36);
                let high8 = bits(raw, 36, 8);
                FixupKind::Rebase {
                    target: (high8 << 56) | rebase(target),
                    pac: None,
                }
            };
            Some((kind, next))
        }
        // ---- kernel cache 64: target 30 bits ----
        8 | 11 => {
            let next = bits(raw, 51, 12);
            let pac = (raw >> 63 & 1 == 1).then(|| PacInfo {
                diversity: bits(raw, 32, 16) as u16,
                addr_div: bits(raw, 48, 1) == 1,
                key: PacKey::from_bits(bits(raw, 49, 2)),
            });
            Some((
                FixupKind::Rebase {
                    target: base.wrapping_add(bits(raw, 0, 30)),
                    pac,
                },
                next,
            ))
        }
        // ---- 32 bits: bind=bit31, next=5 bits @26 ----
        3 => {
            let next = bits(raw, 26, 5);
            let kind = if raw >> 31 & 1 == 1 {
                FixupKind::Bind {
                    import: bits(raw, 0, 20) as u32,
                    addend: bits(raw, 20, 6) as i64,
                    pac: None,
                }
            } else {
                let target = bits(raw, 0, 26);
                // Valores por encima de max_valid_pointer son "no-punteros" sesgados.
                let value = if max_valid_pointer != 0 && target > u64::from(max_valid_pointer) {
                    let bias = (0x0400_0000u64 + u64::from(max_valid_pointer)) / 2;
                    target.wrapping_sub(bias)
                } else {
                    target
                };
                FixupKind::Rebase {
                    target: value,
                    pac: None,
                }
            };
            Some((kind, next))
        }
        4 => Some((
            FixupKind::Rebase {
                target: base.wrapping_add(bits(raw, 0, 30)),
                pac: None,
            },
            bits(raw, 30, 2),
        )),
        5 => Some((
            FixupKind::Rebase {
                target: bits(raw, 0, 26),
                pac: None,
            },
            bits(raw, 26, 6),
        )),
        _ => None,
    }
}

/// Parsea el blob de `LC_DYLD_CHAINED_FIXUPS` y recorre todas las cadenas.
///
/// * `blob`: los bytes de `dataoff..dataoff+datasize`.
/// * `file`: el slice Mach-O completo (para leer los punteros).
/// * `segments`: segmentos en el orden de los load commands.
pub fn parse_chained_fixups(
    blob: &[u8],
    file: Bytes,
    segments: &[Segment],
    base: Va,
    diag: &mut Diagnostics,
) -> ChainedFixups {
    let mut out = ChainedFixups::default();
    let b = Bytes::le(blob);
    let hdr = (|| {
        Some((
            b.u32(0, "fixups.version").ok()?,
            b.u32(4, "fixups.starts_offset").ok()?,
            b.u32(8, "fixups.imports_offset").ok()?,
            b.u32(12, "fixups.symbols_offset").ok()?,
            b.u32(16, "fixups.imports_count").ok()?,
            b.u32(20, "fixups.imports_format").ok()?,
            b.u32(24, "fixups.symbols_format").ok()?,
        ))
    })();
    let Some((
        version,
        starts_off,
        imports_off,
        symbols_off,
        imports_count,
        imports_format,
        symbols_format,
    )) = hdr
    else {
        diag.error("fixups", "cabecera de chained fixups truncada");
        return out;
    };
    out.fixups_version = version;
    out.imports_format = imports_format;
    out.symbols_format = symbols_format;
    if version != 0 {
        diag.warn(
            "fixups",
            format!("fixups_version={version} desconocida; se intenta igualmente"),
        );
    }

    // ---------- imports ----------
    if symbols_format != 0 {
        diag.error(
            "fixups",
            format!(
                "symbols_format={symbols_format} (comprimido) no soportado: imports sin nombre"
            ),
        );
    }
    let name_at = |off: u32| -> String {
        if symbols_format != 0 {
            return format!("<import@{off:#x}>");
        }
        b.cstring(u64::from(symbols_off) + u64::from(off), 4096)
            .unwrap_or_else(|| format!("<bad_name@{off:#x}>"))
    };
    let entry = match imports_format {
        1 => 4u64,
        2 => 8,
        3 => 16,
        other => {
            diag.error("fixups", format!("imports_format={other} desconocido"));
            0
        }
    };
    if let Some(max) = (blob.len() as u64)
        .saturating_sub(u64::from(imports_off))
        .checked_div(entry)
    {
        // Tope defensivo: no puede haber más imports de los que caben.
        if u64::from(imports_count) > max {
            diag.error(
                "fixups",
                format!("imports_count={imports_count} excede el blob (máx {max})"),
            );
        }
        for i in 0..u64::from(imports_count).min(max) {
            let o = u64::from(imports_off) + i * entry;
            let imp = match imports_format {
                1 | 2 => {
                    let Ok(v) = b.u32(o, "import") else { break };
                    let addend = if imports_format == 2 {
                        i64::from(b.i32(o + 4, "import.addend").unwrap_or(0))
                    } else {
                        0
                    };
                    Import {
                        name: name_at(v >> 9),
                        lib_ordinal: ordinal8(v),
                        weak: (v >> 8) & 1 == 1,
                        addend,
                    }
                }
                _ => {
                    let Ok(v) = b.u64(o, "import64") else { break };
                    let addend = b.u64(o + 8, "import64.addend").unwrap_or(0) as i64;
                    Import {
                        name: name_at((v >> 32) as u32),
                        lib_ordinal: ordinal16(v),
                        weak: (v >> 16) & 1 == 1,
                        addend,
                    }
                }
            };
            out.imports.push(imp);
        }
    }

    // ---------- starts_in_image ----------
    let so = u64::from(starts_off);
    let Ok(seg_count) = b.u32(so, "starts_in_image.seg_count") else {
        diag.error("fixups", "starts_in_image truncado");
        return out;
    };
    if seg_count as usize > segments.len() + 1 {
        diag.warn(
            "fixups",
            format!(
                "seg_count={seg_count} pero hay {} segmentos",
                segments.len()
            ),
        );
    }
    for si in 0..u64::from(seg_count).min(256) {
        let Ok(seg_info_off) = b.u32(so + 4 + si * 4, "seg_info_offset") else {
            break;
        };
        if seg_info_off == 0 {
            continue;
        }
        let Some(seg) = segments.get(si as usize) else {
            diag.error("fixups", format!("starts para segmento #{si} inexistente"));
            continue;
        };
        let base_off = so + u64::from(seg_info_off);
        let parsed = (|| {
            Some((
                b.u16(base_off + 4, "page_size").ok()?,
                b.u16(base_off + 6, "pointer_format").ok()?,
                b.u64(base_off + 8, "segment_offset").ok()?,
                b.u32(base_off + 16, "max_valid_pointer").ok()?,
                b.u16(base_off + 20, "page_count").ok()?,
            ))
        })();
        let Some((page_size, fmt_raw, segment_offset, max_valid, page_count)) = parsed else {
            diag.error(
                "fixups",
                format!("starts_in_segment de {} truncado", seg.segname),
            );
            continue;
        };
        let fmt = PointerFormat(fmt_raw);
        out.segments.push(SegmentStarts {
            segment_index: si as usize,
            segment: seg.segname.clone(),
            page_size,
            pointer_format: fmt,
            pointer_format_name: fmt.name(),
            segment_offset,
            max_valid_pointer: max_valid,
            page_count,
        });
        let Some(stride) = fmt.stride() else {
            diag.error(
                "fixups",
                format!(
                    "{}: formato {} ({}) no soportado",
                    seg.segname,
                    fmt.0,
                    fmt.name()
                ),
            );
            continue;
        };
        if page_size == 0 {
            diag.error("fixups", format!("{}: page_size=0", seg.segname));
            continue;
        }
        let page_starts = base_off + 22;
        for p in 0..u64::from(page_count) {
            let Ok(start) = b.u16(page_starts + p * 2, "page_start") else {
                break;
            };
            if start == DYLD_CHAINED_PTR_START_NONE {
                continue;
            }
            // Varias cadenas por página (solo formatos de 32 bits).
            let mut starts = Vec::new();
            if start & DYLD_CHAINED_PTR_START_MULTI != 0 && fmt.ptr_size() == 4 {
                for idx in (u64::from(start & !DYLD_CHAINED_PTR_START_MULTI)..).take(1024) {
                    let Ok(s) = b.u16(page_starts + idx * 2, "chain_starts") else {
                        break;
                    };
                    starts.push(s & !DYLD_CHAINED_PTR_START_LAST);
                    if s & DYLD_CHAINED_PTR_START_LAST != 0 {
                        break;
                    }
                }
            } else {
                starts.push(start);
            }
            for s in starts {
                walk_chain(
                    &mut out.fixups,
                    file,
                    seg,
                    fmt,
                    stride,
                    p * u64::from(page_size) + u64::from(s),
                    u64::from(page_size),
                    p * u64::from(page_size),
                    base,
                    max_valid,
                    diag,
                );
            }
        }
    }

    out.fixups.sort_by_key(|f| f.location);
    out.fixups.dedup_by_key(|f| f.location);
    for f in &out.fixups {
        if let FixupKind::Bind { import, .. } = f.kind {
            if import as usize >= out.imports.len() {
                diag.warn_at(
                    "fixups",
                    f.location,
                    format!("bind a import #{import} inexistente"),
                );
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn walk_chain(
    out: &mut Vec<Fixup>,
    file: Bytes,
    seg: &Segment,
    fmt: PointerFormat,
    stride: u64,
    mut seg_off: u64,
    page_size: u64,
    page_start: u64,
    base: Va,
    max_valid: u32,
    diag: &mut Diagnostics,
) {
    // Una cadena nunca puede tener más eslabones que punteros en la página.
    let max_links = page_size / stride + 1;
    for _ in 0..max_links {
        let location = seg.vmaddr.wrapping_add(seg_off);
        let file_off = seg.fileoff.wrapping_add(seg_off);
        if seg_off >= seg.filesize {
            diag.warn_at(
                "fixups",
                location,
                format!("{}: cadena sale del segmento", seg.segname),
            );
            return;
        }
        let raw = if fmt.ptr_size() == 4 {
            file.u32(file_off, "chained ptr").map(u64::from)
        } else {
            file.u64(file_off, "chained ptr")
        };
        let Ok(raw) = raw else {
            diag.warn_at("fixups", location, "puntero de cadena fuera del fichero");
            return;
        };
        let Some((kind, next)) = decode_pointer(fmt, raw, base, max_valid) else {
            return;
        };
        out.push(Fixup {
            location,
            raw,
            kind,
        });
        if next == 0 {
            return;
        }
        seg_off += next * stride;
        if seg_off >= page_start + page_size + 8 {
            diag.warn_at("fixups", location, "cadena cruza el límite de página");
            return;
        }
    }
    diag.warn(
        "fixups",
        format!("{}: cadena demasiado larga (¿bucle?)", seg.segname),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ptr64_rebase_and_bind() {
        // Valores reales tomados de llvm-objdump sobre el fixture.
        let (k, next) = decode_pointer(PointerFormat(2), 0x0010_0000_0000_C000, 0, 0).unwrap_or((
            FixupKind::Bind {
                import: 99,
                addend: 0,
                pac: None,
            },
            0,
        ));
        assert_eq!(
            k,
            FixupKind::Rebase {
                target: 0xC000,
                pac: None
            }
        );
        assert_eq!(next, 2);
        let (k, next) = decode_pointer(PointerFormat(2), 0x8020_0000_0000_0002, 0, 0).unwrap_or((
            FixupKind::Rebase {
                target: 0,
                pac: None,
            },
            0,
        ));
        assert_eq!(
            k,
            FixupKind::Bind {
                import: 2,
                addend: 0,
                pac: None
            }
        );
        assert_eq!(next, 4);
    }

    #[test]
    fn ptr64_offset_adds_base() {
        let r = decode_pointer(PointerFormat(6), 0x1234, 0x1_0000_0000, 0).map(|x| x.0);
        assert_eq!(
            r,
            Some(FixupKind::Rebase {
                target: 0x1_0000_1234,
                pac: None
            })
        );
    }

    #[test]
    fn arm64e_auth_rebase() {
        // auth=1 bind=0, key=DA(2), addrDiv=1, diversity=0xBEEF, next=3, target=0x4000
        let raw =
            (1u64 << 63) | (3u64 << 51) | (2u64 << 49) | (1u64 << 48) | (0xBEEFu64 << 32) | 0x4000;
        let (k, next) = decode_pointer(PointerFormat(9), raw, 0x1_0000_0000, 0).unwrap_or((
            FixupKind::Rebase {
                target: 0,
                pac: None,
            },
            0,
        ));
        assert_eq!(next, 3);
        assert_eq!(
            k,
            FixupKind::Rebase {
                target: 0x1_0000_4000,
                pac: Some(PacInfo {
                    key: PacKey::DA,
                    diversity: 0xBEEF,
                    addr_div: true
                })
            }
        );
    }

    #[test]
    fn arm64e_plain_rebase_is_vmaddr_in_format1_but_offset_in_userland() {
        let raw = 0x1_0000_8000u64;
        let a = decode_pointer(PointerFormat(1), raw, 0x1_0000_0000, 0).map(|x| x.0);
        let u = decode_pointer(PointerFormat(9), 0x8000, 0x1_0000_0000, 0).map(|x| x.0);
        assert_eq!(
            a,
            Some(FixupKind::Rebase {
                target: 0x1_0000_8000,
                pac: None
            })
        );
        assert_eq!(
            u,
            Some(FixupKind::Rebase {
                target: 0x1_0000_8000,
                pac: None
            })
        );
    }

    #[test]
    fn arm64e_bind_addend_sign() {
        // bind=1 auth=0, addend=-8 (19 bits), ordinal=5
        let addend = (-8i64 as u64) & ((1 << 19) - 1);
        let raw = (1u64 << 62) | (addend << 32) | 5;
        let k = decode_pointer(PointerFormat(1), raw, 0, 0).map(|x| x.0);
        assert_eq!(
            k,
            Some(FixupKind::Bind {
                import: 5,
                addend: -8,
                pac: None
            })
        );
    }

    #[test]
    fn userland24_ordinal() {
        let raw = (1u64 << 63) | (1u64 << 62) | 0x00AB_CDEF;
        let k = decode_pointer(PointerFormat(12), raw, 0, 0).map(|x| x.0);
        assert!(matches!(
            k,
            Some(FixupKind::Bind {
                import: 0xAB_CDEF,
                ..
            })
        ));
    }

    #[test]
    fn special_ordinals() {
        assert_eq!(ordinal8(0xfe), -2);
        assert_eq!(ordinal8(0xff), -1);
        assert_eq!(ordinal8(3), 3);
        assert_eq!(ordinal16(0xfffd), -3);
    }

    #[test]
    fn garbage_blob_does_not_panic() {
        let mut d = Diagnostics::default();
        let f = parse_chained_fixups(&[0xff; 64], Bytes::le(&[]), &[], 0, &mut d);
        assert!(f.fixups.is_empty());
        assert!(!d.is_empty());
    }
}
