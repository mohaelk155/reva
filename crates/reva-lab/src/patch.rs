//! Parches binarios: traduce direcciones virtuales a offsets (ELF, PE,
//! Mach-O fino o fat), comprueba los bytes originales, ensambla atajos
//! comunes (nop, ret, devolver un valor, saltos y llamadas) para ARM64 y
//! x86/x86-64 y escribe SIEMPRE en un fichero nuevo salvo petición expresa.

use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Deserialize, Default)]
pub struct Patch {
    /// Dirección virtual (0x…).
    pub address: Option<String>,
    /// Offset en el fichero (alternativa a `address`).
    pub offset: Option<u64>,
    /// Bytes en hex ("1f2003d5").
    pub bytes: Option<String>,
    /// Atajo: nop | nops:N | ret | return:VALOR | jmp:0xDESTINO | call:0xDESTINO
    pub asm: Option<String>,
    /// Bytes esperados antes de parchear (hex); si no coinciden, error.
    pub expect: Option<String>,
    pub comment: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    Arm64,
    X64,
    X86,
}

struct Map {
    vaddr: u64,
    size: u64,
    offset: u64,
}

pub struct Layout {
    pub arch: Arch,
    pub format: &'static str,
    maps: Vec<Map>,
    /// Offset del slice dentro de un Mach-O fat.
    base: u64,
}

fn sha(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

pub fn hexdecode(s: &str) -> Result<Vec<u8>, String> {
    let s: String = s.chars().filter(|c| !c.is_whitespace() && *c != ':').collect();
    let s = s.trim_start_matches("0x");
    if !s.len().is_multiple_of(2) {
        return Err("hex con número impar de dígitos".into());
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2).unwrap_or(""), 16).map_err(|e| e.to_string()))
        .collect()
}

pub fn hexencode(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn parse_u64(s: &str) -> Result<u64, String> {
    let t = s.trim();
    let r = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(h, 16)
    } else if t.starts_with('-') {
        t.parse::<i64>().map(|v| v as u64)
    } else {
        t.parse::<u64>()
    };
    r.map_err(|e| format!("número inválido '{s}': {e}"))
}

/// Disposición de memoria del binario (para `arch` en ficheros fat).
pub fn layout(b: &[u8], want_arch: Option<&str>) -> Result<Layout, String> {
    use goblin::Object;
    match Object::parse(b).map_err(|e| format!("formato no soportado: {e}"))? {
        Object::Elf(e) => {
            let arch = match e.header.e_machine {
                goblin::elf::header::EM_AARCH64 => Arch::Arm64,
                goblin::elf::header::EM_X86_64 => Arch::X64,
                goblin::elf::header::EM_386 => Arch::X86,
                m => return Err(format!("arquitectura ELF no soportada para parches: {m}")),
            };
            let maps = e
                .program_headers
                .iter()
                .filter(|p| p.p_type == goblin::elf::program_header::PT_LOAD)
                .map(|p| Map { vaddr: p.p_vaddr, size: p.p_filesz, offset: p.p_offset })
                .collect();
            Ok(Layout { arch, format: "elf", maps, base: 0 })
        }
        Object::PE(p) => {
            let arch = if p.is_64 { Arch::X64 } else { Arch::X86 };
            let ib = p.image_base;
            let maps = p
                .sections
                .iter()
                .map(|s| Map { vaddr: ib + u64::from(s.virtual_address), size: u64::from(s.size_of_raw_data.min(s.virtual_size.max(s.size_of_raw_data))), offset: u64::from(s.pointer_to_raw_data) })
                .collect();
            Ok(Layout { arch, format: "pe", maps, base: 0 })
        }
        Object::Mach(goblin::mach::Mach::Binary(m)) => macho_layout(&m, 0),
        Object::Mach(goblin::mach::Mach::Fat(f)) => {
            let arches = f.arches().map_err(|e| e.to_string())?;
            let want = want_arch.unwrap_or("arm64");
            for a in arches {
                let name = match a.cputype {
                    0x0100_000c => "arm64",
                    0x0100_0007 => "x86_64",
                    _ => "?",
                };
                if name == want || (want == "arm64e" && name == "arm64") {
                    let s = a.offset as usize;
                    let sl = b.get(s..s + a.size as usize).ok_or("slice fuera del fichero")?;
                    let m = goblin::mach::MachO::parse(sl, 0).map_err(|e| e.to_string())?;
                    return macho_layout(&m, a.offset as u64);
                }
            }
            Err(format!("el binario fat no tiene la arquitectura {want}"))
        }
        _ => Err("formato no soportado para parches (ELF, PE o Mach-O)".into()),
    }
}

fn macho_layout(m: &goblin::mach::MachO, base: u64) -> Result<Layout, String> {
    let arch = match m.header.cputype {
        0x0100_000c => Arch::Arm64,
        0x0100_0007 => Arch::X64,
        7 => Arch::X86,
        c => return Err(format!("CPU Mach-O no soportada para parches: {c:#x}")),
    };
    let maps = m
        .segments
        .iter()
        .filter(|s| s.filesize > 0)
        .map(|s| Map { vaddr: s.vmaddr, size: s.filesize, offset: base + s.fileoff })
        .collect();
    Ok(Layout { arch, format: "macho", maps, base })
}

impl Layout {
    pub fn va_to_offset(&self, va: u64) -> Option<u64> {
        self.maps.iter().find(|m| va >= m.vaddr && va < m.vaddr + m.size).map(|m| m.offset + (va - m.vaddr))
    }
    pub fn offset_to_va(&self, off: u64) -> Option<u64> {
        self.maps.iter().find(|m| off >= m.offset && off < m.offset + m.size).map(|m| m.vaddr + (off - m.offset))
    }
}

/// Ensambla un atajo en la dirección `pc`.
pub fn assemble(arch: Arch, asm: &str, pc: u64) -> Result<Vec<u8>, String> {
    let (op, arg) = asm.split_once(':').map_or((asm.trim(), None), |(a, b)| (a.trim(), Some(b.trim())));
    let op = op.to_lowercase();
    let arg_u = || arg.ok_or(format!("'{op}' necesita un argumento")).and_then(parse_u64);
    let rel = |target: u64, insn_len: u64| target.wrapping_sub(pc.wrapping_add(insn_len)) as i64;
    match (arch, op.as_str()) {
        (Arch::Arm64, "nop") => Ok(0xd503_201f_u32.to_le_bytes().to_vec()),
        (Arch::Arm64, "nops") => {
            let n = arg_u()?;
            if n % 4 != 0 {
                return Err("en ARM64, nops:N necesita múltiplos de 4 bytes".into());
            }
            Ok((0..n / 4).flat_map(|_| 0xd503_201f_u32.to_le_bytes()).collect())
        }
        (Arch::Arm64, "ret") => Ok(0xd65f_03c0_u32.to_le_bytes().to_vec()),
        (Arch::Arm64, "return") => {
            let v = arg_u()?;
            let mut out = Vec::new();
            if v <= 0xffff {
                out.extend((0xd280_0000_u32 | ((v as u32) << 5)).to_le_bytes()); // movz x0, #v
            } else if (v as i64) < 0 && (v as i64) >= -0x10000 {
                let n = (!(v as i64)) as u32 & 0xffff;
                out.extend((0x9280_0000_u32 | (n << 5)).to_le_bytes()); // movn x0, #n
            } else {
                // movz + movk por fragmentos de 16 bits
                out.extend((0xd280_0000_u32 | (((v & 0xffff) as u32) << 5)).to_le_bytes());
                for sh in 1..4u32 {
                    let part = ((v >> (16 * sh)) & 0xffff) as u32;
                    if part != 0 {
                        out.extend((0xf280_0000_u32 | (sh << 21) | (part << 5)).to_le_bytes());
                    }
                }
            }
            out.extend(0xd65f_03c0_u32.to_le_bytes());
            Ok(out)
        }
        (Arch::Arm64, "jmp" | "b" | "call" | "bl") => {
            let t = arg_u()?;
            let d = t.wrapping_sub(pc) as i64;
            if d % 4 != 0 || !(-(1 << 27)..(1 << 27)).contains(&d) {
                return Err(format!("destino {t:#x} fuera de alcance de B/BL desde {pc:#x}"));
            }
            let imm = ((d >> 2) as u32) & 0x03ff_ffff;
            let opc = if op == "call" || op == "bl" { 0x9400_0000 } else { 0x1400_0000 };
            Ok((opc | imm).to_le_bytes().to_vec())
        }
        (Arch::X64 | Arch::X86, "nop") => Ok(vec![0x90]),
        (Arch::X64 | Arch::X86, "nops") => Ok(vec![0x90; arg_u()? as usize]),
        (Arch::X64 | Arch::X86, "ret") => Ok(vec![0xc3]),
        (Arch::X64 | Arch::X86, "return") => {
            let v = arg_u()?;
            let mut out = if v == 0 {
                vec![0x31, 0xc0] // xor eax, eax
            } else if v <= 0xffff_ffff {
                let mut o = vec![0xb8];
                o.extend((v as u32).to_le_bytes());
                o
            } else if arch == Arch::X64 {
                let mut o = vec![0x48, 0xb8];
                o.extend(v.to_le_bytes());
                o
            } else {
                return Err("valor de 64 bits en x86 de 32 bits".into());
            };
            out.push(0xc3);
            Ok(out)
        }
        (Arch::X64 | Arch::X86, "jmp" | "call") => {
            let t = arg_u()?;
            let d = rel(t, 5);
            if !(i32::MIN as i64..=i32::MAX as i64).contains(&d) {
                return Err("destino fuera de alcance de rel32".into());
            }
            let mut o = vec![if op == "jmp" { 0xe9 } else { 0xe8 }];
            o.extend((d as i32).to_le_bytes());
            Ok(o)
        }
        (Arch::X64 | Arch::X86, "jmp8") => {
            let t = arg_u()?;
            let d = rel(t, 2);
            if !(-128..=127).contains(&d) {
                return Err("destino fuera de alcance de jmp corto".into());
            }
            Ok(vec![0xeb, d as i8 as u8])
        }
        _ => Err(format!("atajo desconocido '{asm}' para {arch:?} (nop, nops:N, ret, return:V, jmp:0x…, call:0x…)")),
    }
}

/// Desensambla para mostrar antes/después.
pub fn disasm(arch: Arch, bytes: &[u8], pc: u64) -> Vec<String> {
    use yaxpeax_arch::{Decoder, LengthedInstruction, U8Reader};
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < bytes.len() && out.len() < 64 {
        let s = &bytes[pos..];
        let mut r = U8Reader::new(s);
        let (text, len) = match arch {
            Arch::Arm64 => {
                if s.len() < 4 {
                    break;
                }
                match yaxpeax_arm::armv8::a64::InstDecoder::default().decode(&mut r) {
                    Ok(i) => (i.to_string(), 4),
                    Err(_) => ("??".into(), 4),
                }
            }
            Arch::X64 => match yaxpeax_x86::long_mode::InstDecoder::default().decode(&mut r) {
                Ok(i) => (i.to_string(), i.len().to_const() as usize),
                Err(_) => ("??".into(), 1),
            },
            Arch::X86 => match yaxpeax_x86::protected_mode::InstDecoder::default().decode(&mut r) {
                Ok(i) => (i.to_string(), i.len().to_const() as usize),
                Err(_) => ("??".into(), 1),
            },
        };
        out.push(format!("{:#x}: {text}", pc + pos as u64));
        pos += len.max(1);
    }
    out
}

/// Aplica los parches. Escribe en `output` (por defecto `<fichero>.patched`).
pub fn apply(file: &Path, patches: &[Patch], output: Option<&Path>, arch: Option<&str>, in_place: bool) -> Result<Value, String> {
    let orig = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let lay = layout(&orig, arch)?;
    let mut data = orig.clone();
    let mut applied = Vec::new();
    for (k, p) in patches.iter().enumerate() {
        let (off, va) = match (&p.address, p.offset) {
            (Some(a), _) => {
                let va = parse_u64(a)?;
                (lay.va_to_offset(va).ok_or_else(|| format!("parche {k}: la dirección {va:#x} no está en ningún segmento con datos en el fichero"))?, va)
            }
            (None, Some(o)) => (o, lay.offset_to_va(o).unwrap_or(0)),
            _ => return Err(format!("parche {k}: indica address u offset")),
        };
        let bytes = match (&p.bytes, &p.asm) {
            (Some(h), _) => hexdecode(h)?,
            (None, Some(a)) => assemble(lay.arch, a, va)?,
            _ => return Err(format!("parche {k}: indica bytes o asm")),
        };
        let o = off as usize;
        let old = data.get(o..o + bytes.len()).ok_or_else(|| format!("parche {k}: fuera del fichero"))?.to_vec();
        if let Some(e) = &p.expect {
            let exp = hexdecode(e)?;
            if old.get(..exp.len()) != Some(exp.as_slice()) {
                return Err(format!("parche {k}: los bytes en {va:#x} son {} y se esperaba {}", hexencode(&old), hexencode(&exp)));
            }
        }
        data.get_mut(o..o + bytes.len()).ok_or("fuera del fichero")?.copy_from_slice(&bytes);
        applied.push(json!({
            "index": k, "address": format!("{va:#x}"), "file_offset": format!("{off:#x}"), "old": hexencode(&old), "new": hexencode(&bytes),
            "before": disasm(lay.arch, &old, va), "after": disasm(lay.arch, &bytes, va), "comment": p.comment,
        }));
    }
    let out: PathBuf = if in_place {
        file.to_path_buf()
    } else {
        output.map(Path::to_path_buf).unwrap_or_else(|| {
            let mut s = file.as_os_str().to_owned();
            s.push(".patched");
            PathBuf::from(s)
        })
    };
    if in_place {
        let mut bak = file.as_os_str().to_owned();
        bak.push(".orig");
        std::fs::write(PathBuf::from(&bak), &orig).map_err(|e| e.to_string())?;
    }
    std::fs::write(&out, &data).map_err(|e| format!("{}: {e}", out.display()))?;
    #[cfg(unix)]
    if let Ok(m) = std::fs::metadata(file) {
        let _ = std::fs::set_permissions(&out, m.permissions());
    }
    let mut notes = Vec::new();
    match lay.format {
        "macho" => notes.push("Mach-O: la firma de código queda invalidada; vuelve a firmar con `codesign -f -s - <fichero>` (macOS) o `ldid -S <fichero>` (iOS con jailbreak)"),
        "pe" => notes.push("PE: la firma Authenticode y el checksum dejan de ser válidos (Windows puede avisar con SmartScreen)"),
        _ => {}
    }
    Ok(json!({
        "input": file.to_string_lossy(), "output": out.to_string_lossy(), "in_place": in_place, "format": lay.format, "arch": format!("{:?}", lay.arch).to_lowercase(),
        "sha256_before": sha(&orig), "sha256_after": sha(&data), "patches": applied, "notes": notes, "fat_slice_offset": lay.base,
    }))
}
