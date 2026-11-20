//! Extracción y clasificación de strings: C-strings, CFStrings (ASCII y
//! UTF-16), nombres ObjC y strings embebidas en secciones de datos.

use crate::model::{StringCategory, StringItem, StringKind};
use reva_core::Va;
use reva_macho::commands::S_CSTRING_LITERALS;
use reva_macho::MachO;

const MAX_STRING: usize = 64 * 1024;

/// Entropía de Shannon en bits por carácter.
pub fn entropy(s: &[u8]) -> f32 {
    if s.is_empty() {
        return 0.0;
    }
    let mut counts = [0u32; 256];
    for &b in s {
        if let Some(c) = counts.get_mut(b as usize) {
            *c += 1;
        }
    }
    let n = s.len() as f32;
    counts
        .iter()
        .filter(|&&c| c > 0)
        .map(|&c| {
            let p = c as f32 / n;
            -p * p.log2()
        })
        .sum()
}

const TLDS: &[&str] = &[
    ".com", ".net", ".org", ".io", ".app", ".dev", ".xyz", ".me", ".co", ".es", ".de", ".cn",
    ".ru", ".info", ".cloud", ".tech", ".site", ".online", ".gg",
];

/// Clasifica una string por su contenido.
pub fn classify(s: &str, kind: StringKind) -> StringCategory {
    match kind {
        StringKind::ObjcMethName => return StringCategory::Selector,
        StringKind::ObjcClassName => return StringCategory::ClassName,
        StringKind::ObjcMethType => return StringCategory::TypeEncoding,
        _ => {}
    }
    let lower = s.to_ascii_lowercase();
    if lower.contains("://") {
        return StringCategory::Url;
    }
    let no_space = !s.contains(char::is_whitespace);
    // Las rutas van antes que los dominios: "/Applications/Cydia.app" no es un dominio.
    if no_space
        && (s.starts_with('/') || s.starts_with("~/") || s.starts_with("./"))
        && s.len() > 2
        && !s.contains('%')
    {
        return StringCategory::Path;
    }
    if no_space
        && s.len() >= 4
        && s.contains('.')
        && TLDS
            .iter()
            .any(|t| lower.ends_with(t) || lower.contains(&format!("{t}/")))
        && !s.starts_with('.')
    {
        return StringCategory::Domain;
    }
    if is_format(s) {
        return StringCategory::Format;
    }
    let bytes = s.as_bytes();
    let e = entropy(bytes);
    let b64 = bytes
        .iter()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/' | b'=' | b'-' | b'_'));
    if b64
        && s.len() >= 16
        && e >= 3.5
        && s.chars().any(|c| c.is_ascii_digit())
        && s.chars().any(|c| c.is_ascii_uppercase())
    {
        return StringCategory::Base64;
    }
    if no_space && s.len() >= 16 && e >= 4.2 {
        return StringCategory::HighEntropy;
    }
    let l = lower.as_str();
    if [
        "error",
        "fail",
        "invalid",
        "denied",
        "fatal",
        "exception",
        "unable",
        "cannot",
        "can't",
        "not found",
        "too many",
        "expired",
        "banned",
    ]
    .iter()
    .any(|k| l.contains(k))
    {
        return StringCategory::Error;
    }
    StringCategory::Text
}

fn is_format(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while i + 1 < b.len() {
        if b.get(i) == Some(&b'%') {
            let mut j = i + 1;
            while let Some(c) = b.get(j) {
                if c.is_ascii_digit()
                    || matches!(
                        c,
                        b'.' | b'-'
                            | b'+'
                            | b' '
                            | b'#'
                            | b'l'
                            | b'h'
                            | b'z'
                            | b'q'
                            | b'j'
                            | b't'
                            | b'L'
                    )
                {
                    j += 1;
                } else {
                    break;
                }
            }
            if let Some(c) = b.get(j) {
                if matches!(
                    c,
                    b'@' | b'd'
                        | b'i'
                        | b'u'
                        | b's'
                        | b'x'
                        | b'X'
                        | b'f'
                        | b'g'
                        | b'e'
                        | b'p'
                        | b'c'
                        | b'o'
                        | b'S'
                        | b'C'
                        | b'{'
                ) {
                    return true;
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    false
}

fn push(
    out: &mut Vec<StringItem>,
    address: Va,
    raw: &[u8],
    kind: StringKind,
    section: &str,
    data_address: Option<Va>,
) {
    let value = String::from_utf8_lossy(raw).into_owned();
    let category = classify(&value, kind);
    out.push(StringItem {
        address,
        entropy: entropy(raw),
        value,
        kind,
        category,
        section: section.to_string(),
        data_address,
    });
}

fn printable(b: u8) -> bool {
    (0x20..0x7f).contains(&b) || matches!(b, b'\n' | b'\t' | b'\r')
}

/// Extrae todas las strings de la imagen.
pub fn extract(img: &MachO) -> Vec<StringItem> {
    let mut out = Vec::new();
    let secs: Vec<_> = img.sections().cloned().collect();
    for s in &secs {
        if s.is_zerofill() {
            continue;
        }
        let len = img.readable_len(s.addr, s.size);
        let Some(bytes) = img.read_bytes(s.addr, len) else {
            continue;
        };
        let name = s.full_name();
        let kind = match s.sectname.as_str() {
            "__objc_methname" => Some(StringKind::ObjcMethName),
            "__objc_classname" => Some(StringKind::ObjcClassName),
            "__objc_methtype" => Some(StringKind::ObjcMethType),
            "__cstring" | "__oslogstring" | "__swift5_reflstr" => Some(StringKind::CString),
            _ if s.kind() == S_CSTRING_LITERALS => Some(StringKind::CString),
            _ => None,
        };
        if let Some(kind) = kind {
            let mut start = 0usize;
            for (i, &b) in bytes.iter().enumerate() {
                if b == 0 {
                    if i > start {
                        if let Some(raw) = bytes.get(start..i.min(start + MAX_STRING)) {
                            push(&mut out, s.addr + start as u64, raw, kind, &name, None);
                        }
                    }
                    start = i + 1;
                }
            }
            continue;
        }
        if s.sectname == "__cfstring" {
            let p = img.ptr_size();
            let entry = 4 * p; // isa, flags(+pad), data, length
            for i in 0..(len / entry) {
                let at = s.addr + i * entry;
                let flags = img.read_u32(at + p).unwrap_or(0);
                let data = img.ptr(at + 2 * p).addr();
                let n = if p == 8 {
                    img.read_u64(at + 3 * p)
                } else {
                    img.read_u32(at + 3 * p).map(u64::from)
                };
                let (Some(data), Some(n)) = (data, n) else {
                    continue;
                };
                let n = n.min(MAX_STRING as u64);
                // kCFStringEncodingASCII = 0x07C8, UTF-16 = 0x07D0
                if flags & 0x0010 != 0 || flags == 0x07d0 {
                    if let Some(raw) = img.read_bytes(data, n * 2) {
                        let u16s: Vec<u16> = raw
                            .chunks_exact(2)
                            .map(|c| {
                                u16::from_le_bytes([
                                    c.first().copied().unwrap_or(0),
                                    c.get(1).copied().unwrap_or(0),
                                ])
                            })
                            .collect();
                        let v = String::from_utf16_lossy(&u16s);
                        out.push(StringItem {
                            address: at,
                            entropy: entropy(v.as_bytes()),
                            category: classify(&v, StringKind::Utf16),
                            value: v,
                            kind: StringKind::CFString,
                            section: name.clone(),
                            data_address: Some(data),
                        });
                    }
                } else if let Some(raw) = img.read_bytes(data, n) {
                    push(&mut out, at, raw, StringKind::CFString, &name, Some(data));
                }
            }
            continue;
        }
        if s.sectname == "__ustring" {
            continue; // se cubre a través de las CFStrings UTF-16
        }
        // Heurística: strings imprimibles en secciones de datos constantes.
        // ELF/PE: las strings viven mezcladas en .rodata/.rdata (umbral más bajo).
        let ro = matches!(
            s.sectname.as_str(),
            ".rodata" | ".rdata" | ".data.rel.ro" | ".rodata.str1.1" | ".rodata.str1.8" | ".data"
        ) && !s.has_code();
        let is_data = ro
            || matches!(s.sectname.as_str(), "__const" | "__data" | "__objc_const")
                && !s.has_code();
        let min_run = if ro { 4 } else { 6 };
        if is_data {
            let p = img.ptr_size() as usize;
            let mut i = 0usize;
            while i < bytes.len() {
                let run_end = bytes
                    .get(i..)
                    .and_then(|r| r.iter().position(|&b| !printable(b)))
                    .map(|e| i + e)
                    .unwrap_or(bytes.len());
                let run = run_end - i;
                let nul = bytes.get(run_end) == Some(&0);
                if run >= min_run
                    && nul
                    && (i.is_multiple_of(p) || bytes.get(i.wrapping_sub(1)) == Some(&0))
                {
                    if let Some(raw) = bytes.get(i..run_end.min(i + MAX_STRING)) {
                        push(
                            &mut out,
                            s.addr + i as u64,
                            raw,
                            StringKind::Data,
                            &name,
                            None,
                        );
                    }
                }
                i = run_end + 1;
            }
        }
    }
    out.sort_by_key(|s| s.address);
    out.dedup_by_key(|s| s.address);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories() {
        assert_eq!(
            classify("https://api.example.com/v1", StringKind::CString),
            StringCategory::Url
        );
        assert_eq!(
            classify("api.example.com", StringKind::CString),
            StringCategory::Domain
        );
        assert_eq!(
            classify("/var/mobile/Library/x.plist", StringKind::CString),
            StringCategory::Path
        );
        assert_eq!(
            classify("POST %s%s\n", StringKind::CString),
            StringCategory::Format
        );
        assert_eq!(
            classify("value: %@", StringKind::CString),
            StringCategory::Format
        );
        assert_eq!(
            classify("c2VjcmV0LWtleS0xMjM0NTY3ODkwYWJjZGVm", StringKind::CString),
            StringCategory::Base64
        );
        assert_eq!(
            classify("Too many attempts", StringKind::CString),
            StringCategory::Error
        );
        assert_eq!(classify("hola", StringKind::CString), StringCategory::Text);
        assert_eq!(classify("100%", StringKind::CString), StringCategory::Text);
        assert_eq!(
            classify("init", StringKind::ObjcMethName),
            StringCategory::Selector
        );
    }

    #[test]
    fn entropy_bounds() {
        assert_eq!(entropy(b"aaaa"), 0.0);
        assert!((entropy(b"abcd") - 2.0).abs() < 1e-6);
    }
}
