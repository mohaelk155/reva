//! Notas ELF (PT_NOTE / SHT_NOTE): build-id, ABI tag, propiedades GNU,
//! notas de paquete (JSON), Android, Go, Gold…

use crate::util::{hex, Rd};
use crate::{Input, Report};
use reva_core::evidence::Location;
use serde_json::{json, Value};

pub fn sniff(i: &Input) -> bool {
    i.bytes.starts_with(b"\x7fELF")
}

pub struct Note {
    pub owner: String,
    pub kind: u32,
    pub desc: Vec<u8>,
    pub offset: usize,
    pub source: String,
}

/// Notas de todas las secciones SHT_NOTE (o de los PT_NOTE si no hay secciones).
pub fn notes(b: &[u8]) -> Vec<Note> {
    let Ok(e) = goblin::elf::Elf::parse(b) else {
        return vec![];
    };
    let le = e.little_endian;
    let mut regions: Vec<(String, usize, usize, usize)> = Vec::new();
    for s in &e.section_headers {
        if s.sh_type == goblin::elf::section_header::SHT_NOTE {
            let name = e.shdr_strtab.get_at(s.sh_name).unwrap_or("").to_string();
            regions.push((
                name,
                s.sh_offset as usize,
                s.sh_size as usize,
                (s.sh_addralign as usize).max(4),
            ));
        }
    }
    if regions.is_empty() {
        for p in &e.program_headers {
            if p.p_type == goblin::elf::program_header::PT_NOTE {
                regions.push((
                    "PT_NOTE".into(),
                    p.p_offset as usize,
                    p.p_filesz as usize,
                    (p.p_align as usize).max(4),
                ));
            }
        }
    }
    let mut out = Vec::new();
    for (src, off, size, align) in regions {
        let Some(sec) = b.get(off..off.saturating_add(size)) else {
            continue;
        };
        let align = if align == 8 { 8 } else { 4 };
        let pad = |n: usize| (n + align - 1) & !(align - 1);
        let mut r = Rd::new(sec);
        while r.left() >= 12 {
            let rd = |r: &mut Rd| if le { r.u32le() } else { r.u32be() };
            let (Some(nsz), Some(dsz), Some(ty)) = (rd(&mut r), rd(&mut r), rd(&mut r)) else {
                break;
            };
            let at = r.pos;
            let Some(name) = r.bytes(nsz as usize) else {
                break;
            };
            if r.skip(pad(nsz as usize) - nsz as usize).is_none() && r.left() > 0 {
                break;
            }
            let Some(desc) = r.bytes(dsz as usize) else {
                break;
            };
            let _ = r.skip(pad(dsz as usize) - dsz as usize);
            out.push(Note {
                owner: String::from_utf8_lossy(name)
                    .trim_end_matches('\0')
                    .to_string(),
                kind: ty,
                desc: desc.to_vec(),
                offset: off + at - 12,
                source: src.clone(),
            });
            if out.len() > 4096 {
                return out;
            }
        }
    }
    out
}

/// Bits de GNU_PROPERTY_X86_FEATURE_1_AND (IBT=1, SHSTK=2) o AArch64 (BTI=1, PAC=2).
pub fn gnu_properties(b: &[u8]) -> Option<u32> {
    for n in notes(b) {
        if n.owner == "GNU" && n.kind == 5 {
            let mut r = Rd::new(&n.desc);
            while r.left() >= 8 {
                let pt = r.u32le()?;
                let sz = r.u32le()? as usize;
                let d = r.bytes(sz)?;
                let _ = r.skip((8 - sz % 8) % 8);
                if pt == 0xc000_0002 || pt == 0xc000_0000 {
                    return d
                        .get(..4)
                        .and_then(|x| x.try_into().ok())
                        .map(u32::from_le_bytes);
                }
            }
        }
    }
    None
}

fn describe(n: &Note) -> (String, Value) {
    let le32 = |d: &[u8], i: usize| {
        d.get(i..i + 4)
            .and_then(|x| x.try_into().ok())
            .map(u32::from_le_bytes)
            .unwrap_or(0)
    };
    match (n.owner.as_str(), n.kind) {
        ("GNU", 3) => (
            "NT_GNU_BUILD_ID".into(),
            json!({ "build_id": hex(&n.desc) }),
        ),
        ("GNU", 1) => {
            let os = match le32(&n.desc, 0) {
                0 => "Linux",
                1 => "Hurd",
                2 => "Solaris",
                3 => "FreeBSD",
                _ => "?",
            };
            (
                "NT_GNU_ABI_TAG".into(),
                json!({ "os": os, "min_kernel": format!("{}.{}.{}", le32(&n.desc, 4), le32(&n.desc, 8), le32(&n.desc, 12)) }),
            )
        }
        ("GNU", 4) => (
            "NT_GNU_GOLD_VERSION".into(),
            json!({ "version": String::from_utf8_lossy(&n.desc).trim_end_matches('\0') }),
        ),
        ("GNU", 5) => (
            "NT_GNU_PROPERTY_TYPE_0".into(),
            json!({ "feature_1_and": gnu_properties_desc(&n.desc) }),
        ),
        ("FDO", 0xcafe_1a7e) => (
            "NT_FDO_PACKAGING_METADATA".into(),
            serde_json::from_slice(n.desc.split(|&c| c == 0).next().unwrap_or(&[]))
                .unwrap_or(json!({ "raw": String::from_utf8_lossy(&n.desc) })),
        ),
        ("Android", 1) => (
            "NT_ANDROID_TYPE_IDENT".into(),
            json!({ "api_level": le32(&n.desc, 0) }),
        ),
        ("Go", 4) => (
            "Go build ID".into(),
            json!({ "build_id": String::from_utf8_lossy(&n.desc) }),
        ),
        ("stapsdt", 3) => ("NT_STAPSDT".into(), json!({ "probe_bytes": n.desc.len() })),
        ("CORE", t) => (format!("NT_CORE({t})"), json!({ "bytes": n.desc.len() })),
        _ => (
            format!("type {}", n.kind),
            json!({ "desc_hex": hex(n.desc.get(..64).unwrap_or(&n.desc)) }),
        ),
    }
}

fn gnu_properties_desc(d: &[u8]) -> Value {
    let mut r = Rd::new(d);
    let mut v = Vec::new();
    while r.left() >= 8 {
        let (Some(pt), Some(sz)) = (r.u32le(), r.u32le()) else {
            break;
        };
        let Some(x) = r.bytes(sz as usize) else { break };
        let _ = r.skip((8 - sz as usize % 8) % 8);
        let bits = x
            .get(..4)
            .and_then(|y| y.try_into().ok())
            .map(u32::from_le_bytes)
            .unwrap_or(0);
        let name = match pt {
            0xc000_0002 => "X86_FEATURE_1_AND",
            0xc000_0000 => "AARCH64_FEATURE_1_AND",
            0xc000_8002 => "X86_ISA_1_NEEDED",
            _ => "other",
        };
        v.push(
            json!({ "type": format!("{pt:#x}"), "name": name, "bits": format!("{bits:#x}"),
            "ibt_or_bti": bits & 1 != 0, "shstk_or_pac": bits & 2 != 0 }),
        );
    }
    json!(v)
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let ns = notes(&i.bytes);
    if goblin::elf::Elf::parse(&i.bytes).is_err() {
        return Err("no es un ELF válido".into());
    }
    let mut r = Report::new("elf_notes", format!("{} notas", ns.len()), Value::Null);
    let list: Vec<Value> = ns
        .iter()
        .map(|n| {
            let (ty, d) = describe(n);
            json!({ "owner": n.owner, "type": n.kind, "type_name": ty, "section": n.source, "offset": n.offset, "size": n.desc.len(), "decoded": d })
        })
        .collect();
    for n in &ns {
        r = r.loc(
            Location::at_offset(n.offset as u64)
                .path(n.source.clone())
                .fact(format!("{} note type {}", n.owner, n.kind)),
        );
    }
    r.data = json!({ "notes": list });
    Ok(r)
}
