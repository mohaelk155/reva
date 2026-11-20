//! Lectura de metadatos ECMA-335: raíz BSJB, streams y tablas (#~ / #-).

use reva_artifacts::util::Rd;

/// Tipos de columna.
#[derive(Clone, Copy)]
pub enum Col {
    U16,
    U32,
    Str,
    Guid,
    Blob,
    T(u8),
    C(Coded),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Coded {
    TypeDefOrRef,
    HasConstant,
    HasCustomAttribute,
    HasFieldMarshal,
    HasDeclSecurity,
    MemberRefParent,
    HasSemantics,
    MethodDefOrRef,
    MemberForwarded,
    Implementation,
    CustomAttributeType,
    ResolutionScope,
    TypeOrMethodDef,
}

pub const NONE: u8 = 0xff;

impl Coded {
    /// (bits de etiqueta, tablas por etiqueta)
    pub fn spec(self) -> (u32, &'static [u8]) {
        use Coded::*;
        match self {
            TypeDefOrRef => (2, &[0x02, 0x01, 0x1b]),
            HasConstant => (2, &[0x04, 0x08, 0x17]),
            HasCustomAttribute => (
                5,
                &[
                    0x06, 0x04, 0x01, 0x02, 0x08, 0x09, 0x0a, 0x00, 0x0e, 0x17, 0x14, 0x11, 0x1a,
                    0x1b, 0x20, 0x23, 0x26, 0x27, 0x28, 0x2a, 0x2c, 0x2b,
                ],
            ),
            HasFieldMarshal => (1, &[0x04, 0x08]),
            HasDeclSecurity => (2, &[0x02, 0x06, 0x20]),
            MemberRefParent => (3, &[0x02, 0x01, 0x1a, 0x06, 0x1b]),
            HasSemantics => (1, &[0x14, 0x17]),
            MethodDefOrRef => (1, &[0x06, 0x0a]),
            MemberForwarded => (1, &[0x04, 0x06]),
            Implementation => (2, &[0x26, 0x23, 0x27]),
            CustomAttributeType => (3, &[NONE, NONE, 0x06, 0x0a, NONE]),
            ResolutionScope => (2, &[0x00, 0x1a, 0x23, 0x01]),
            TypeOrMethodDef => (1, &[0x02, 0x06]),
        }
    }
    /// Decodifica a (tabla, fila 1-based).
    pub fn decode(self, v: u32) -> Option<(u8, u32)> {
        let (bits, tabs) = self.spec();
        let tag = (v & ((1 << bits) - 1)) as usize;
        let t = *tabs.get(tag)?;
        if t == NONE {
            return None;
        }
        Some((t, v >> bits))
    }
}

pub fn schema(t: u8) -> &'static [Col] {
    use Coded::*;
    use Col::*;
    match t {
        0x00 => &[U16, Str, Guid, Guid, Guid],
        0x01 => &[C(ResolutionScope), Str, Str],
        0x02 => &[U32, Str, Str, C(TypeDefOrRef), T(0x04), T(0x06)],
        0x03 => &[T(0x04)],
        0x04 => &[U16, Str, Blob],
        0x05 => &[T(0x06)],
        0x06 => &[U32, U16, U16, Str, Blob, T(0x08)],
        0x07 => &[T(0x08)],
        0x08 => &[U16, U16, Str],
        0x09 => &[T(0x02), C(TypeDefOrRef)],
        0x0a => &[C(MemberRefParent), Str, Blob],
        0x0b => &[U16, C(HasConstant), Blob],
        0x0c => &[C(HasCustomAttribute), C(CustomAttributeType), Blob],
        0x0d => &[C(HasFieldMarshal), Blob],
        0x0e => &[U16, C(HasDeclSecurity), Blob],
        0x0f => &[U16, U32, T(0x02)],
        0x10 => &[U32, T(0x04)],
        0x11 => &[Blob],
        0x12 => &[T(0x02), T(0x14)],
        0x13 => &[T(0x14)],
        0x14 => &[U16, Str, C(TypeDefOrRef)],
        0x15 => &[T(0x02), T(0x17)],
        0x16 => &[T(0x17)],
        0x17 => &[U16, Str, Blob],
        0x18 => &[U16, T(0x06), C(HasSemantics)],
        0x19 => &[T(0x02), C(MethodDefOrRef), C(MethodDefOrRef)],
        0x1a => &[Str],
        0x1b => &[Blob],
        0x1c => &[U16, C(MemberForwarded), Str, T(0x1a)],
        0x1d => &[U32, T(0x04)],
        0x1e => &[U32, U32],
        0x1f => &[U32],
        0x20 => &[U32, U16, U16, U16, U16, U32, Blob, Str, Str],
        0x21 => &[U32],
        0x22 => &[U32, U32, U32],
        0x23 => &[U16, U16, U16, U16, U32, Blob, Str, Str, Blob],
        0x24 => &[U32, T(0x23)],
        0x25 => &[U32, U32, U32, T(0x23)],
        0x26 => &[U32, Str, Blob],
        0x27 => &[U32, U32, Str, Str, C(Implementation)],
        0x28 => &[U32, U32, Str, C(Implementation)],
        0x29 => &[T(0x02), T(0x02)],
        0x2a => &[U16, U16, C(TypeOrMethodDef), Str],
        0x2b => &[C(MethodDefOrRef), Blob],
        0x2c => &[T(0x2a), C(TypeDefOrRef)],
        _ => &[],
    }
}

pub const TABLE_NAMES: [&str; 0x2d] = [
    "Module",
    "TypeRef",
    "TypeDef",
    "FieldPtr",
    "Field",
    "MethodPtr",
    "MethodDef",
    "ParamPtr",
    "Param",
    "InterfaceImpl",
    "MemberRef",
    "Constant",
    "CustomAttribute",
    "FieldMarshal",
    "DeclSecurity",
    "ClassLayout",
    "FieldLayout",
    "StandAloneSig",
    "EventMap",
    "EventPtr",
    "Event",
    "PropertyMap",
    "PropertyPtr",
    "Property",
    "MethodSemantics",
    "MethodImpl",
    "ModuleRef",
    "TypeSpec",
    "ImplMap",
    "FieldRVA",
    "EncLog",
    "EncMap",
    "Assembly",
    "AssemblyProcessor",
    "AssemblyOS",
    "AssemblyRef",
    "AssemblyRefProcessor",
    "AssemblyRefOS",
    "File",
    "ExportedType",
    "ManifestResource",
    "NestedClass",
    "GenericParam",
    "MethodSpec",
    "GenericParamConstraint",
];

pub struct Table<'a> {
    pub rows: u32,
    pub row_size: usize,
    pub data: &'a [u8],
    pub cols: Vec<(usize, usize)>, // (offset, size)
}

pub struct Metadata<'a> {
    pub version: String,
    pub strings: &'a [u8],
    pub us: &'a [u8],
    pub blob: &'a [u8],
    pub guid: &'a [u8],
    pub tables: Vec<Option<Table<'a>>>,
    pub uncompressed: bool,
    pub streams: Vec<(String, usize, usize)>,
    pub warnings: Vec<String>,
}

impl<'a> Metadata<'a> {
    pub fn parse(md: &'a [u8], md_file_off: usize) -> Result<Metadata<'a>, String> {
        let mut r = Rd::new(md);
        if r.u32le() != Some(0x424a_5342) {
            return Err("firma de metadatos BSJB ausente".into());
        }
        r.skip(8).ok_or("raíz truncada")?;
        let vlen = r.u32le().ok_or("raíz truncada")? as usize;
        let version = String::from_utf8_lossy(r.bytes(vlen).ok_or("raíz truncada")?)
            .trim_end_matches('\0')
            .to_string();
        r.skip(2).ok_or("raíz truncada")?;
        let n = r.u16le().ok_or("raíz truncada")?;
        let mut streams = Vec::new();
        let empty: &[u8] = &[];
        let (mut strings, mut us, mut blob, mut guid, mut tabs) =
            (empty, empty, empty, empty, empty);
        let mut uncompressed = false;
        for _ in 0..n.min(16) {
            let off = r.u32le().ok_or("cabecera de stream truncada")? as usize;
            let size = r.u32le().ok_or("cabecera de stream truncada")? as usize;
            let start = r.pos;
            let mut name = String::new();
            while let Some(c) = r.u8() {
                if c == 0 {
                    break;
                }
                name.push(c as char);
                if name.len() > 32 {
                    break;
                }
            }
            r.pos = start + (r.pos - start).div_ceil(4) * 4;
            let data = md.get(off..off.saturating_add(size)).unwrap_or(&[]);
            streams.push((name.clone(), md_file_off + off, size));
            // Como el CLR: si hay duplicados gana el primero (técnica anti-análisis frecuente).
            match name.as_str() {
                "#Strings" if strings.is_empty() => strings = data,
                "#US" if us.is_empty() => us = data,
                "#Blob" if blob.is_empty() => blob = data,
                "#GUID" if guid.is_empty() => guid = data,
                "#~" | "#-" if tabs.is_empty() => {
                    uncompressed = name == "#-";
                    tabs = data;
                }
                _ => {}
            }
        }
        let mut m = Metadata {
            version,
            strings,
            us,
            blob,
            guid,
            tables: (0..64).map(|_| None).collect(),
            uncompressed,
            streams,
            warnings: vec![],
        };
        m.parse_tables(tabs)?;
        Ok(m)
    }

    fn parse_tables(&mut self, t: &'a [u8]) -> Result<(), String> {
        let mut r = Rd::new(t);
        r.skip(6).ok_or("#~ truncado")?;
        let heap = r.u8().ok_or("#~ truncado")?;
        r.skip(1);
        let valid = r.u64le().ok_or("#~ truncado")?;
        let _sorted = r.u64le();
        let mut rows = [0u32; 64];
        for (k, row) in rows.iter_mut().enumerate() {
            if valid & (1 << k) != 0 {
                *row = r.u32le().ok_or("número de filas truncado")?;
            }
        }
        if heap & 0x40 != 0 {
            r.skip(4); // extra data
        }
        let str_w = if heap & 1 != 0 { 4 } else { 2 };
        let guid_w = if heap & 2 != 0 { 4 } else { 2 };
        let blob_w = if heap & 4 != 0 { 4 } else { 2 };
        let tw = |t: u8| {
            if rows.get(usize::from(t)).copied().unwrap_or(0) > 0xffff {
                4
            } else {
                2
            }
        };
        let cw = |c: Coded| {
            let (bits, tabs) = c.spec();
            let max = tabs
                .iter()
                .filter(|&&x| x != NONE)
                .map(|&x| rows[usize::from(x)])
                .max()
                .unwrap_or(0);
            if max < (1 << (16 - bits)) {
                2
            } else {
                4
            }
        };
        let mut pos = r.pos;
        for k in 0..64u8 {
            if valid & (1 << k) == 0 {
                continue;
            }
            let sch = schema(k);
            if sch.is_empty() {
                self.warnings.push(format!(
                    "tabla desconocida {k:#x}: no se puede continuar con las siguientes"
                ));
                break;
            }
            let mut cols = Vec::new();
            let mut off = 0usize;
            for c in sch {
                let w: usize = match c {
                    Col::U16 => 2,
                    Col::U32 => 4,
                    Col::Str => str_w,
                    Col::Guid => guid_w,
                    Col::Blob => blob_w,
                    Col::T(t) => tw(*t),
                    Col::C(c) => cw(*c),
                };
                cols.push((off, w));
                off += w;
            }
            let n = rows[usize::from(k)];
            let len = off.saturating_mul(n as usize);
            let data = t.get(pos..pos.saturating_add(len)).unwrap_or_else(|| {
                self.warnings.push(format!(
                    "tabla {} truncada",
                    TABLE_NAMES.get(usize::from(k)).unwrap_or(&"?")
                ));
                &[]
            });
            let rows_ok = if data.is_empty() && len > 0 { 0 } else { n };
            self.tables[usize::from(k)] = Some(Table {
                rows: rows_ok,
                row_size: off,
                data,
                cols,
            });
            pos += len;
        }
        Ok(())
    }

    pub fn rows(&self, t: u8) -> u32 {
        self.tables
            .get(usize::from(t))
            .and_then(Option::as_ref)
            .map_or(0, |x| x.rows)
    }

    /// Valor de la columna `c` de la fila `row` (1-based).
    pub fn get(&self, t: u8, row: u32, c: usize) -> u32 {
        let Some(Some(tab)) = self.tables.get(usize::from(t)) else {
            return 0;
        };
        if row == 0 || row > tab.rows {
            return 0;
        }
        let Some(&(o, w)) = tab.cols.get(c) else {
            return 0;
        };
        let base = (row as usize - 1) * tab.row_size + o;
        let Some(b) = tab.data.get(base..base + w) else {
            return 0;
        };
        if w == 2 {
            u32::from(u16::from_le_bytes([b[0], b[1]]))
        } else {
            u32::from_le_bytes([b[0], b[1], b[2], b[3]])
        }
    }

    pub fn string(&self, idx: u32) -> String {
        reva_artifacts::util::cstr_at(self.strings, idx as usize, 4096).unwrap_or_default()
    }

    pub fn blob(&self, idx: u32) -> &'a [u8] {
        let mut r = Rd::at(self.blob, idx as usize);
        let Some(n) = compressed(&mut r) else {
            return &[];
        };
        r.bytes(n as usize).unwrap_or(&[])
    }

    pub fn user_string(&self, idx: u32) -> Option<String> {
        let mut r = Rd::at(self.us, idx as usize);
        let n = compressed(&mut r)? as usize;
        let b = r.bytes(n)?;
        let u: Vec<u16> = b
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        Some(String::from_utf16_lossy(&u))
    }

    pub fn guid(&self, idx: u32) -> Option<String> {
        if idx == 0 {
            return None;
        }
        let o = (idx as usize - 1) * 16;
        let g = self.guid.get(o..o + 16)?;
        Some(format!(
            "{:08x}-{:04x}-{:04x}-{}-{}",
            u32::from_le_bytes([g[0], g[1], g[2], g[3]]),
            u16::from_le_bytes([g[4], g[5]]),
            u16::from_le_bytes([g[6], g[7]]),
            reva_artifacts::util::hex(&g[8..10]),
            reva_artifacts::util::hex(&g[10..16])
        ))
    }

    /// Todas las cadenas de #US (para búsquedas), con su índice.
    pub fn all_user_strings(&self, max: usize) -> Vec<(u32, String)> {
        let mut out = Vec::new();
        let mut r = Rd::at(self.us, 1);
        while r.left() > 0 && out.len() < max {
            let idx = r.pos as u32;
            let Some(n) = compressed(&mut r) else { break };
            let Some(b) = r.bytes(n as usize) else { break };
            if n > 1 {
                let u: Vec<u16> = b[..b.len() - 1]
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                out.push((idx, String::from_utf16_lossy(&u)));
            }
        }
        out
    }

    /// Rango de filas hijo [start, end) para listas (FieldList, MethodList, ParamList…).
    pub fn list_range(&self, t: u8, row: u32, col: usize, child: u8) -> (u32, u32) {
        let start = self.get(t, row, col);
        let end = if row < self.rows(t) {
            self.get(t, row + 1, col)
        } else {
            self.rows(child) + 1
        };
        (start, end.max(start))
    }
}

/// Entero comprimido (ECMA-335 II.23.2).
pub fn compressed(r: &mut Rd<'_>) -> Option<u32> {
    let a = r.u8()?;
    if a & 0x80 == 0 {
        Some(u32::from(a))
    } else if a & 0xc0 == 0x80 {
        Some((u32::from(a & 0x3f) << 8) | u32::from(r.u8()?))
    } else if a & 0xe0 == 0xc0 {
        let (b, c, d) = (r.u8()?, r.u8()?, r.u8()?);
        Some(
            (u32::from(a & 0x1f) << 24) | (u32::from(b) << 16) | (u32::from(c) << 8) | u32::from(d),
        )
    } else {
        None
    }
}
