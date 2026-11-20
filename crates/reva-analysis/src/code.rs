//! Mapa de código: secciones ejecutables y lectura de instrucciones.

use reva_core::Va;
use reva_macho::commands::Section;
use reva_macho::MachO;

/// Secciones de stubs: se tratan aparte (no contienen funciones del usuario).
pub const STUB_SECTIONS: &[&str] = &[
    "__stubs",
    "__auth_stubs",
    "__objc_stubs",
    "__stub_helper",
    "__auth_got",
];

#[derive(Clone)]
pub struct CodeRange<'a> {
    pub start: Va,
    pub end: Va,
    pub name: String,
    pub bytes: &'a [u8],
}

/// Rangos de código analizables (sin stubs).
pub struct CodeMap<'a> {
    pub ranges: Vec<CodeRange<'a>>,
}

impl<'a> CodeMap<'a> {
    pub fn new(img: &MachO<'a>) -> Self {
        let mut ranges = Vec::new();
        for s in img
            .sections()
            .filter(|s| is_code_section(s) && !STUB_SECTIONS.contains(&s.sectname.as_str()))
        {
            let len = img.readable_len(s.addr, s.size);
            if let Some(bytes) = img.read_bytes(s.addr, len) {
                ranges.push(CodeRange {
                    start: s.addr,
                    end: s.addr + len,
                    name: s.full_name(),
                    bytes,
                });
            }
        }
        ranges.sort_by_key(|r| r.start);
        CodeMap { ranges }
    }

    fn range(&self, va: Va) -> Option<&CodeRange<'a>> {
        let i = self.ranges.partition_point(|r| r.end <= va);
        self.ranges.get(i).filter(|r| va >= r.start && va < r.end)
    }

    pub fn contains(&self, va: Va) -> bool {
        va & 3 == 0 && self.range(va).is_some()
    }

    /// Palabra de instrucción en `va` (alineada a 4).
    pub fn word(&self, va: Va) -> Option<u32> {
        if va & 3 != 0 {
            return None;
        }
        let r = self.range(va)?;
        let off = usize::try_from(va - r.start).ok()?;
        let b = r.bytes.get(off..off + 4)?;
        Some(u32::from_le_bytes([
            *b.first()?,
            *b.get(1)?,
            *b.get(2)?,
            *b.get(3)?,
        ]))
    }

    /// Fin del rango que contiene `va`.
    pub fn range_end(&self, va: Va) -> Option<Va> {
        self.range(va).map(|r| r.end)
    }

    pub fn total_bytes(&self) -> u64 {
        self.ranges.iter().map(|r| r.end - r.start).sum()
    }
}

pub fn is_code_section(s: &Section) -> bool {
    s.has_code() || (s.segname == "__TEXT" && s.sectname == "__text")
}

/// ¿Es relleno típico entre funciones? (`udf #0`, `nop`, `brk`)
pub fn is_padding(w: u32) -> bool {
    w == 0 || w == 0xd503_201f || w & 0xffe0_001f == 0xd420_0000
}
