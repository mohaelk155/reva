//! Ejecutables DOS de 16 bits (MZ sin cabecera PE, y .COM): cabecera,
//! relocaciones, overlay, empaquetadores (LZEXE, PKLITE, EXEPACK, DIET,
//! UPX), cabecera NE de Windows 16 bits y desensamblado 8086 del punto de
//! entrada con las llamadas a INT 21h resueltas.

use crate::util::{ascii_strings, Rd};
use crate::{Input, Report};
use reva_core::evidence::{Coverage, Location};
use serde_json::{json, Value};
use yaxpeax_arch::{Decoder, LengthedInstruction, U8Reader};

fn new_header(b: &[u8]) -> Option<(u32, [u8; 2])> {
    let reloc = u16::from_le_bytes([*b.get(0x18)?, *b.get(0x19)?]);
    if reloc < 0x40 && b.len() < 0x40 {
        return None;
    }
    let off = u32::from_le_bytes(b.get(0x3c..0x40)?.try_into().ok()?);
    let sig = b.get(off as usize..off as usize + 2)?;
    Some((off, [sig[0], sig[1]]))
}

/// MZ "puro" (sin PE/LE/LX): DOS de 16 bits o NE de Windows 3.x.
pub fn sniff(i: &Input) -> bool {
    let b = &i.bytes;
    if b.starts_with(b"MZ") || b.starts_with(b"ZM") {
        return !matches!(new_header(b), Some((_, [b'P', b'E'])));
    }
    i.ext() == "com" && !b.is_empty() && b.len() <= 0xff00
}

fn dos_fn(ah: u8) -> &'static str {
    match ah {
        0x01 => "leer carácter con eco",
        0x02 => "escribir carácter",
        0x06 => "E/S directa de consola",
        0x09 => "escribir cadena ($)",
        0x0a => "leer línea",
        0x19 => "unidad actual",
        0x1a => "fijar DTA",
        0x25 => "fijar vector de interrupción",
        0x2a => "leer fecha",
        0x2c => "leer hora",
        0x30 => "versión de DOS",
        0x35 => "leer vector de interrupción",
        0x3b => "cambiar directorio",
        0x3c => "crear fichero",
        0x3d => "abrir fichero",
        0x3e => "cerrar fichero",
        0x3f => "leer de fichero",
        0x40 => "escribir en fichero",
        0x41 => "borrar fichero",
        0x42 => "mover puntero (lseek)",
        0x43 => "atributos de fichero",
        0x44 => "IOCTL",
        0x47 => "directorio actual",
        0x48 => "reservar memoria",
        0x49 => "liberar memoria",
        0x4a => "redimensionar memoria",
        0x4b => "ejecutar programa",
        0x4c => "terminar con código",
        0x4e => "buscar primero",
        0x4f => "buscar siguiente",
        0x56 => "renombrar fichero",
        0x62 => "PSP actual",
        _ => "?",
    }
}

fn packer(b: &[u8]) -> Option<&'static str> {
    let h = &b[..b.len().min(0x200)];
    let has = |n: &[u8]| crate::util::find(h, n).is_some();
    if b.get(0x1c..0x20) == Some(b"LZ09") || b.get(0x1c..0x20) == Some(b"LZ91") {
        Some("LZEXE")
    } else if has(b"PKLITE") || b.get(0x1e..0x20) == Some(b"PK") {
        Some("PKLITE")
    } else if has(b"diet") || has(b"dlz") {
        Some("DIET")
    } else if crate::util::find(b, b"UPX!").is_some() {
        Some("UPX")
    } else if crate::util::find(b, b"Packed file is corrupt").is_some() {
        Some("EXEPACK")
    } else {
        None
    }
}

/// Desensambla código 8086 desde `off`, siguiendo la secuencia lineal.
pub fn disasm16(code: &[u8], base_ip: u16, cs: u16, max: usize) -> (Vec<Value>, Vec<Value>) {
    let dec = yaxpeax_x86::real_mode::InstDecoder::default();
    let mut out = Vec::new();
    let mut calls = Vec::new();
    let mut pos = 0usize;
    let mut last_ah: Option<u8> = None;
    while out.len() < max && pos < code.len() {
        let slice = &code[pos..];
        let mut rd = U8Reader::new(slice);
        let Ok(ins) = dec.decode(&mut rd) else {
            out.push(json!({ "addr": format!("{cs:04x}:{:04x}", base_ip as usize + pos), "bytes": format!("{:02x}", slice[0]), "text": "db ?" }));
            pos += 1;
            continue;
        };
        let len = ins.len().to_const() as usize;
        let bytes = &slice[..len.min(slice.len())];
        let text = ins.to_string();
        let ip = base_ip as usize + pos;
        // seguimiento de AH para INT 21h
        let t = text.to_lowercase();
        if let Some(v) = t.strip_prefix("mov ah, ") {
            last_ah = u8::from_str_radix(v.trim_start_matches("0x").trim_end_matches('h'), 16).ok();
        } else if let Some(v) = t.strip_prefix("mov ax, ") {
            last_ah = u16::from_str_radix(v.trim_start_matches("0x").trim_end_matches('h'), 16).ok().map(|x| (x >> 8) as u8);
        }
        let mut comment = None;
        if bytes == [0xcd, 0x21] {
            if let Some(ah) = last_ah {
                comment = Some(format!("DOS {ah:02X}h: {}", dos_fn(ah)));
                calls.push(json!({ "addr": format!("{cs:04x}:{ip:04x}"), "interrupt": "21h", "ah": format!("{ah:02X}h"), "function": dos_fn(ah) }));
            }
        } else if bytes.first() == Some(&0xcd) {
            if let Some(n) = bytes.get(1) {
                calls.push(json!({ "addr": format!("{cs:04x}:{ip:04x}"), "interrupt": format!("{n:02X}h") }));
            }
        }
        out.push(json!({ "addr": format!("{cs:04x}:{ip:04x}"), "bytes": crate::util::hex(bytes), "text": text, "comment": comment }));
        pos += len.max(1);
        // fin del bloque lineal: retorno, salto incondicional o fin del programa (INT 21h/4Ch, INT 20h)
        if t.starts_with("ret") || t.starts_with("jmp ") || t.starts_with("iret") || (bytes == [0xcd, 0x21] && last_ah == Some(0x4c)) || bytes == [0xcd, 0x20] {
            break;
        }
    }
    (out, calls)
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let b = &i.bytes;
    if !(b.starts_with(b"MZ") || b.starts_with(b"ZM")) {
        // .COM: imagen plana cargada en CS:0100
        let (dis, calls) = disasm16(b, 0x100, 0, 80);
        let strings: Vec<Value> = ascii_strings(b, 5, 200).into_iter().map(|(o, s)| json!({ "offset": o, "value": s })).collect();
        let mut rep = Report::new("dos_mz", format!("programa .COM de DOS: {} bytes, {} llamadas a interrupciones en la entrada", b.len(), calls.len()), json!({
            "format": "COM", "size": b.len(), "entry": "CS:0100", "entry_disassembly": dis, "interrupt_calls": calls, "strings": strings, "packer": packer(b),
        }));
        rep = rep.limit("linear_disassembly", "desensamblado lineal desde la entrada; usa Ghidra (reva tools install ghidra) para el análisis completo de 16 bits");
        return Ok(rep);
    }
    let mut r = Rd::at(b, 2);
    let last_page = r.u16le().unwrap_or(0);
    let pages = r.u16le().unwrap_or(0);
    let nrelocs = r.u16le().unwrap_or(0);
    let hdr_paras = r.u16le().unwrap_or(0);
    let min_alloc = r.u16le().unwrap_or(0);
    let max_alloc = r.u16le().unwrap_or(0);
    let ss = r.u16le().unwrap_or(0);
    let sp = r.u16le().unwrap_or(0);
    let checksum = r.u16le().unwrap_or(0);
    let ip = r.u16le().unwrap_or(0);
    let cs = r.u16le().unwrap_or(0);
    let reloc_off = r.u16le().unwrap_or(0);
    let overlay_no = r.u16le().unwrap_or(0);
    let image_size = if pages == 0 {
        0
    } else {
        (pages as usize - 1) * 512 + if last_page == 0 { 512 } else { last_page as usize }
    };
    let hdr = hdr_paras as usize * 16;
    let mut relocs = Vec::new();
    let mut rr = Rd::at(b, reloc_off as usize);
    for _ in 0..nrelocs.min(4096) {
        let (Some(o), Some(s)) = (rr.u16le(), rr.u16le()) else { break };
        relocs.push(format!("{s:04x}:{o:04x}"));
    }
    let entry = hdr + cs as usize * 16 + ip as usize;
    let (dis, calls) = match b.get(entry..) {
        Some(code) if entry < b.len() => disasm16(&code[..code.len().min(4096)], ip, cs, 80),
        _ => (vec![], vec![]),
    };
    let overlay = (image_size > 0 && image_size < b.len()).then(|| json!({ "offset": image_size, "size": b.len() - image_size }));
    let ne = match new_header(b) {
        Some((off, [b'N', b'E'])) => {
            let mut n = Rd::at(b, off as usize + 2);
            let lv = n.u8().unwrap_or(0);
            let rv = n.u8().unwrap_or(0);
            let mut n2 = Rd::at(b, off as usize + 0x1c);
            let segs = n2.u16le().unwrap_or(0);
            let modrefs = n2.u16le().unwrap_or(0);
            let target_os = b.get(off as usize + 0x36).copied().unwrap_or(0);
            // nombre del módulo: primera entrada de la tabla de nombres residentes
            let resn = Rd::at(b, off as usize + 0x26).u16le().unwrap_or(0) as usize + off as usize;
            let name = b.get(resn).and_then(|&l| b.get(resn + 1..resn + 1 + l as usize)).map(|s| String::from_utf8_lossy(s).into_owned());
            Some(json!({ "format": "NE (Windows/OS2 de 16 bits)", "offset": off, "linker": format!("{lv}.{rv}"), "segments": segs, "module_references": modrefs, "target_os": match target_os { 1 => "OS/2", 2 => "Windows", 3 => "DOS 4", 4 => "Windows 386", _ => "?" }, "module_name": name }))
        }
        Some((off, s)) if s == *b"LE" || s == *b"LX" => Some(json!({ "format": format!("{} (VxD / DOS extender de 32 bits)", String::from_utf8_lossy(&s)), "offset": off })),
        _ => None,
    };
    let strings: Vec<Value> = ascii_strings(b, 5, 300).into_iter().map(|(o, s)| json!({ "offset": o, "value": s })).collect();
    let pk = packer(b);
    let mut rep = Report::new("dos_mz", "", Value::Null);
    rep.summary = format!(
        "ejecutable MZ de DOS{}: entrada {cs:04x}:{ip:04x}, {} relocaciones, imagen {} bytes{}{}",
        ne.as_ref().map(|n| format!(" ({})", n["format"].as_str().unwrap_or(""))).unwrap_or_default(),
        relocs.len(),
        image_size,
        overlay.as_ref().map(|_| ", con overlay").unwrap_or(""),
        pk.map(|p| format!(", empaquetado con {p}")).unwrap_or_default()
    );
    rep = rep.loc(Location::at_offset(entry as u64).fact(format!("punto de entrada CS:IP {cs:04x}:{ip:04x}")));
    if let Some(p) = pk {
        rep = rep.limit("packed", format!("empaquetado con {p}: el código de la entrada es el descompresor; desempaqueta (UNLZEXE, UNP, upx -d) antes de analizar"));
    }
    rep = rep.limit("linear_disassembly", "desensamblado lineal desde la entrada; para el análisis completo de 16 bits usa Ghidra (`reva external ghidra <fichero>`), que importa MZ/NE");
    rep.data = json!({
        "format": if ne.is_some() { "MZ+NE" } else { "MZ" },
        "header": { "bytes_last_page": last_page, "pages": pages, "relocations": nrelocs, "header_paragraphs": hdr_paras, "min_alloc_paragraphs": min_alloc, "max_alloc_paragraphs": max_alloc,
                    "initial_ss_sp": format!("{ss:04x}:{sp:04x}"), "checksum": format!("{checksum:04x}"), "initial_cs_ip": format!("{cs:04x}:{ip:04x}"), "reloc_table_offset": reloc_off, "overlay_number": overlay_no },
        "image_size": image_size, "entry_file_offset": entry, "overlay": overlay, "packer": pk,
        "relocations": relocs.iter().take(500).collect::<Vec<_>>(),
        "new_executable": ne,
        "entry_disassembly": dis, "interrupt_calls": calls,
        "strings": strings,
    });
    rep.coverage = Coverage::partial(dis.len() as u64, "desensamblado lineal limitado a la entrada");
    Ok(rep)
}
