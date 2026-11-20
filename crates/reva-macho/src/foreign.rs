//! ELF y PE: se leen con `goblin` y se traducen a la estructura interna
//! ([`MachO`]) para que análisis, ANALIZAR TODO, grafos, Python, diff y emulador
//! funcionen igual.
//!
//! - **ELF** (Android `.so` como `libil2cpp.so`, Linux): segmentos `PT_LOAD`,
//!   secciones, `.dynsym`/`.symtab`, relocaciones (`RELATIVE` → punteros,
//!   `GLOB_DAT`/`JUMP_SLOT`/`ABS64` → imports) y la PLT como stubs (cada entrada
//!   se nombra con el símbolo que importa).
//! - **PE** (Windows `.exe`/`.dll`): secciones, imports (IAT), exports, función
//!   de entrada y funciones de `.pdata`.
//!
//! El análisis de código (funciones, CFG, xrefs…) es ARM64; en x86/x86-64 se
//! muestran estructura, símbolos, imports/exports y strings.

use crate::commands::{
    DylibKind, DylibRef, Section, Segment, S_ATTR_PURE_INSTRUCTIONS, S_SYMBOL_STUBS, S_ZEROFILL,
};
use crate::dyld_info::{Bind, BindStream};
use crate::error::{MachoError, Result};
use crate::header::{FileType, MachHeader};
use crate::image::{Format, MachO};
use crate::symbols::{Export, ExportKind, Symbol, SymbolKind};
use reva_core::{Arch, Diagnostics, Va};
use std::collections::HashMap;

/// ¿ELF o PE?
pub fn detect(data: &[u8]) -> Option<Format> {
    if data.starts_with(b"\x7fELF") {
        Some(Format::Elf)
    } else if data.starts_with(b"MZ") && data.len() > 0x40 {
        Some(Format::Pe)
    } else {
        None
    }
}

pub fn parse(data: &[u8], f: Format) -> Result<MachO<'_>> {
    // goblin puede entrar en pánico con datos corruptos: lo convertimos en error.
    let run = || match f {
        Format::Elf => parse_elf(data),
        Format::Pe => parse_pe(data),
        Format::MachO => MachO::parse(data, 0),
    };
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
        Ok(r) => r,
        Err(_) => Err(err("parser", "binario corrupto (el parser ELF/PE abortó)")),
    }
}

fn err(area: &'static str, e: impl std::fmt::Display) -> MachoError {
    MachoError::Malformed {
        area,
        msg: e.to_string(),
    }
}

fn header(arch: Arch, is_64: bool, filetype: FileType) -> MachHeader {
    let cputype = match arch {
        Arch::Arm64 | Arch::Arm64e => 0x0100_000c,
        Arch::X86_64 => 0x0100_0007,
        Arch::X86 => 7,
        Arch::Armv7 | Arch::Armv7s => 12,
        _ => 0,
    };
    MachHeader {
        magic: 0,
        is_64,
        big_endian: false,
        cputype,
        cpusubtype: 0,
        arch,
        filetype,
        ncmds: 0,
        sizeofcmds: 0,
        flags: 0x0020_0000,
    }
}

/// Permisos ELF/PE → VM_PROT de Mach-O (r=1, w=2, x=4).
fn prot(r: bool, w: bool, x: bool) -> u32 {
    u32::from(r) | (u32::from(w) << 1) | (u32::from(x) << 2)
}

fn place_sections(segments: &mut [Segment], secs: Vec<Section>) {
    for s in secs {
        let i = segments
            .iter()
            .position(|g| s.addr >= g.vmaddr && s.addr < g.vmaddr + g.vmsize.max(1));
        match i.and_then(|i| segments.get_mut(i)) {
            Some(g) => {
                let mut s = s;
                s.segname = g.segname.clone();
                g.sections.push(s);
            }
            None => {
                // Sección fuera de cualquier segmento cargable: se ignora (no está en memoria).
            }
        }
    }
    for g in segments.iter_mut() {
        g.sections.sort_by_key(|s| s.addr);
    }
}

// ============================================================================ ELF

const PT_LOAD: u32 = 1;
const SHT_NOBITS: u32 = 8;
const SHF_ALLOC: u64 = 2;
const SHF_EXECINSTR: u64 = 4;

pub fn parse_elf(data: &[u8]) -> Result<MachO<'_>> {
    let elf = goblin::elf::Elf::parse(data).map_err(|e| err("ELF", e))?;
    let arch = match elf.header.e_machine {
        183 => Arch::Arm64,
        62 => Arch::X86_64,
        3 => Arch::X86,
        40 => Arch::Armv7,
        _ => Arch::Unknown,
    };
    let (filetype, label) = match elf.header.e_type {
        3 if elf.interpreter.is_none() || elf.is_lib => {
            (FileType::Dylib, "ELF shared object (.so)")
        }
        3 => (FileType::Execute, "ELF ejecutable (PIE)"),
        2 => (FileType::Execute, "ELF ejecutable"),
        1 => (FileType::Object, "ELF objeto (.o)"),
        _ => (FileType::Unknown(u32::from(elf.header.e_type)), "ELF"),
    };
    let mut diag = Diagnostics::default();
    if !elf.little_endian {
        diag.warn("elf", "ELF big-endian: soporte limitado");
    }
    // Segmentos
    let mut segments: Vec<Segment> = Vec::new();
    for (i, ph) in elf
        .program_headers
        .iter()
        .filter(|p| p.p_type == PT_LOAD)
        .enumerate()
    {
        let (r, w, x) = (
            ph.p_flags & 4 != 0,
            ph.p_flags & 2 != 0,
            ph.p_flags & 1 != 0,
        );
        let name = format!(
            "LOAD{i}[{}{}{}]",
            if r { 'r' } else { '-' },
            if w { 'w' } else { '-' },
            if x { 'x' } else { '-' }
        );
        segments.push(Segment {
            segname: name,
            vmaddr: ph.p_vaddr,
            vmsize: ph.p_memsz,
            fileoff: ph.p_offset,
            filesize: ph
                .p_filesz
                .min((data.len() as u64).saturating_sub(ph.p_offset)),
            maxprot: prot(r, w, x),
            initprot: prot(r, w, x),
            flags: 0,
            sections: vec![],
        });
    }
    // Secciones
    let mut plt: Option<(u64, u64)> = None;
    let mut secs = Vec::new();
    for sh in elf
        .section_headers
        .iter()
        .filter(|s| s.sh_flags & SHF_ALLOC != 0 && s.sh_size > 0)
    {
        let name = elf.shdr_strtab.get_at(sh.sh_name).unwrap_or("").to_string();
        let mut flags = 0u32;
        let mut reserved2 = 0;
        let (mut addr, mut size) = (sh.sh_addr, sh.sh_size);
        if sh.sh_flags & SHF_EXECINSTR != 0 {
            flags |= S_ATTR_PURE_INSTRUCTIONS;
        }
        if sh.sh_type == SHT_NOBITS {
            flags |= S_ZEROFILL;
        }
        let mut sectname = name.clone();
        if name == ".plt" && arch == Arch::Arm64 && size > 32 {
            // PLT de AArch64: cabecera de 32 bytes y entradas de 16 → stubs.
            plt = Some((addr, size));
            addr += 32;
            size -= 32;
            flags = S_SYMBOL_STUBS | S_ATTR_PURE_INSTRUCTIONS;
            reserved2 = 16;
            sectname = "__stubs".into();
        }
        secs.push(Section {
            sectname,
            segname: String::new(),
            addr,
            size,
            offset: (sh.sh_offset & 0xffff_ffff) as u32,
            align: 0,
            reloff: 0,
            nreloc: 0,
            flags,
            reserved1: 0,
            reserved2,
        });
    }
    if let Some((a, _)) = plt {
        // La cabecera PLT0 como sección propia para que no se tome por función.
        secs.push(Section {
            sectname: ".plt0".into(),
            segname: String::new(),
            addr: a,
            size: 32,
            offset: 0,
            align: 0,
            reloff: 0,
            nreloc: 0,
            flags: 0,
            reserved1: 0,
            reserved2: 0,
        });
    }
    place_sections(&mut segments, secs);

    // Símbolos (dynsym + symtab), sin duplicados por (nombre, dirección).
    let mut symbols: Vec<Symbol> = Vec::new();
    let mut seen: std::collections::HashSet<(String, u64)> = std::collections::HashSet::new();
    let mut add = |name: &str, sym: &goblin::elf::Sym, symbols: &mut Vec<Symbol>| {
        if name.is_empty() || sym.st_type() == 4 /* FILE */ || sym.st_type() == 3
        /* SECTION */
        {
            return;
        }
        let undefined = sym.st_shndx == 0;
        let addr = if undefined { 0 } else { sym.st_value };
        if !seen.insert((name.to_string(), addr)) {
            return;
        }
        let kind = if undefined {
            SymbolKind::Undefined
        } else if sym.st_bind() == 0 {
            SymbolKind::Local
        } else {
            SymbolKind::External
        };
        symbols.push(Symbol {
            name: name.to_string(),
            address: addr,
            kind,
            section: 0,
            weak: sym.st_bind() == 2,
            thumb: arch == Arch::Armv7 && addr & 1 == 1,
            lib_ordinal: None,
        });
    };
    let mut dynsym_names: Vec<String> = Vec::new();
    for sym in elf.dynsyms.iter() {
        let n = elf.dynstrtab.get_at(sym.st_name).unwrap_or("");
        dynsym_names.push(n.to_string());
        add(n, &sym, &mut symbols);
    }
    for sym in elf.syms.iter() {
        let n = elf.strtab.get_at(sym.st_name).unwrap_or("");
        add(n, &sym, &mut symbols);
    }
    // Exports: símbolos dinámicos definidos y globales.
    let exports: Vec<Export> = elf
        .dynsyms
        .iter()
        .filter(|s| {
            s.st_shndx != 0 && s.st_bind() != 0 && s.st_value != 0 && matches!(s.st_type(), 1 | 2)
        })
        .filter_map(|s| {
            let n = elf.dynstrtab.get_at(s.st_name)?;
            (!n.is_empty()).then(|| Export {
                name: n.to_string(),
                address: Some(s.st_value),
                flags: 0,
                kind: ExportKind::Regular,
                reexport: None,
                resolver: None,
            })
        })
        .collect();
    // Relocaciones
    let (rel_relative, rel_glob, rel_jump, rel_abs) = match arch {
        Arch::Arm64 => (1027u32, 1025u32, 1026u32, 257u32),
        Arch::X86_64 => (8, 6, 7, 1),
        Arch::X86 => (8, 6, 7, 1),
        _ => (23, 21, 22, 2), // ARM 32
    };
    let mut relocs: HashMap<Va, u64> = HashMap::new();
    let mut binds: Vec<Bind> = Vec::new();
    for (stream, set) in [
        (BindStream::Regular, &elf.dynrelas),
        (BindStream::Regular, &elf.dynrels),
        (BindStream::Lazy, &elf.pltrelocs),
    ] {
        for r in set.iter() {
            let addend = r.r_addend.unwrap_or(0);
            if r.r_type == rel_relative {
                relocs.insert(r.r_offset, addend as u64);
            } else if r.r_type == rel_glob || r.r_type == rel_jump || r.r_type == rel_abs {
                let name = dynsym_names.get(r.r_sym).cloned().unwrap_or_default();
                if name.is_empty() {
                    relocs.insert(r.r_offset, addend as u64);
                    continue;
                }
                // Símbolo definido aquí mismo: es un puntero interno.
                if let Some(d) = elf
                    .dynsyms
                    .get(r.r_sym)
                    .filter(|d| d.st_shndx != 0 && d.st_value != 0)
                {
                    relocs.insert(r.r_offset, d.st_value.wrapping_add(addend as u64));
                    continue;
                }
                binds.push(Bind {
                    location: r.r_offset,
                    symbol: name,
                    lib_ordinal: -2,
                    addend,
                    weak_import: false,
                    stream,
                });
            }
        }
    }
    let dylibs: Vec<DylibRef> = elf
        .libraries
        .iter()
        .map(|l| DylibRef {
            kind: DylibKind::Load,
            name: l.to_string(),
            current_version: String::new(),
            compatibility_version: String::new(),
        })
        .collect();
    let entry = (elf.entry != 0).then_some(elf.entry);
    let mut label = label.to_string();
    if let Some(so) = elf.soname {
        label.push_str(&format!(" · {so}"));
    }
    if data.windows(9).any(|w| w == b"il2cpp_i") {
        label.push_str(" · Unity IL2CPP");
    }
    Ok(MachO::synthetic(
        data,
        Format::Elf,
        label,
        header(arch, elf.is_64, filetype),
        segments,
        symbols,
        exports,
        binds,
        relocs,
        dylibs,
        entry,
        vec![],
        diag,
    ))
}

// ============================================================================ PE

const IMAGE_SCN_CNT_CODE: u32 = 0x20;
const IMAGE_SCN_CNT_UNINIT: u32 = 0x80;
const IMAGE_SCN_MEM_EXECUTE: u32 = 0x2000_0000;
const IMAGE_SCN_MEM_READ: u32 = 0x4000_0000;
const IMAGE_SCN_MEM_WRITE: u32 = 0x8000_0000;

pub fn parse_pe(data: &[u8]) -> Result<MachO<'_>> {
    let pe = goblin::pe::PE::parse(data).map_err(|e| err("PE", e))?;
    let base = pe.image_base;
    let arch = match pe.header.coff_header.machine {
        0xaa64 => Arch::Arm64,
        0x8664 => Arch::X86_64,
        0x14c => Arch::X86,
        0x1c4 => Arch::Armv7,
        _ => Arch::Unknown,
    };
    let mut segments = Vec::new();
    for s in &pe.sections {
        let name = s.name().unwrap_or("?").to_string();
        let c = s.characteristics;
        let va = base + u64::from(s.virtual_address);
        let vsize = u64::from(s.virtual_size.max(s.size_of_raw_data));
        let raw = u64::from(
            s.size_of_raw_data
                .min(s.virtual_size.max(s.size_of_raw_data)),
        );
        let mut flags = 0;
        if c & (IMAGE_SCN_CNT_CODE | IMAGE_SCN_MEM_EXECUTE) != 0 {
            flags |= S_ATTR_PURE_INSTRUCTIONS;
        }
        if c & IMAGE_SCN_CNT_UNINIT != 0 && raw == 0 {
            flags |= S_ZEROFILL;
        }
        let p = prot(
            c & IMAGE_SCN_MEM_READ != 0,
            c & IMAGE_SCN_MEM_WRITE != 0,
            c & IMAGE_SCN_MEM_EXECUTE != 0,
        );
        segments.push(Segment {
            segname: name.clone(),
            vmaddr: va,
            vmsize: vsize,
            fileoff: u64::from(s.pointer_to_raw_data),
            filesize: raw.min((data.len() as u64).saturating_sub(u64::from(s.pointer_to_raw_data))),
            maxprot: p,
            initprot: p,
            flags: 0,
            sections: vec![Section {
                sectname: name,
                segname: String::new(),
                addr: va,
                size: vsize,
                offset: s.pointer_to_raw_data,
                align: 0,
                reloff: 0,
                nreloc: 0,
                flags,
                reserved1: 0,
                reserved2: 0,
            }],
        });
    }
    for g in segments.iter_mut() {
        let n = g.segname.clone();
        for s in g.sections.iter_mut() {
            s.segname = n.clone();
        }
    }
    // Imports: cada entrada de la IAT es un "GOT" con bind.
    let mut symbols = Vec::new();
    let mut binds = Vec::new();
    for imp in &pe.imports {
        let name = imp.name.to_string();
        binds.push(Bind {
            location: base + imp.offset as u64,
            symbol: name.clone(),
            lib_ordinal: -2,
            addend: 0,
            weak_import: false,
            stream: BindStream::Regular,
        });
        symbols.push(Symbol {
            name: format!("{}!{}", imp.dll, name),
            address: 0,
            kind: SymbolKind::Undefined,
            section: 0,
            weak: false,
            thumb: false,
            lib_ordinal: None,
        });
    }
    let mut exports = Vec::new();
    for e in &pe.exports {
        let name = e.name.unwrap_or("").to_string();
        if name.is_empty() || e.reexport.is_some() {
            continue;
        }
        let a = base + e.rva as u64;
        exports.push(Export {
            name: name.clone(),
            address: Some(a),
            flags: 0,
            kind: ExportKind::Regular,
            reexport: None,
            resolver: None,
        });
        symbols.push(Symbol {
            name,
            address: a,
            kind: SymbolKind::External,
            section: 0,
            weak: false,
            thumb: false,
            lib_ordinal: None,
        });
    }
    // Relocaciones base: ubicaciones de punteros absolutos (valor = el que hay en disco).
    let mut relocs: HashMap<Va, u64> = HashMap::new();
    let sec_of = |va: Va| {
        segments
            .iter()
            .find(|g| va >= g.vmaddr && va < g.vmaddr + g.filesize)
            .map(|g| g.fileoff + (va - g.vmaddr))
    };
    if let Some(rd) = &pe.relocation_data {
        for b in rd.blocks().flatten() {
            for w in b.words().flatten() {
                let va = base + u64::from(b.rva) + u64::from(w.offset());
                let Some(off) = sec_of(va) else { continue };
                let val = match w.reloc_type() {
                    10 => data
                        .get(off as usize..off as usize + 8)
                        .map(|x| u64::from_le_bytes(x.try_into().unwrap_or([0; 8]))),
                    3 => data
                        .get(off as usize..off as usize + 4)
                        .map(|x| u64::from(u32::from_le_bytes(x.try_into().unwrap_or([0; 4])))),
                    _ => None,
                };
                if let Some(v) = val {
                    relocs.insert(va, v);
                }
            }
        }
    }
    let entry = (pe.entry != 0).then_some(base + u64::from(pe.entry));
    if let Some(e) = entry {
        if !symbols.iter().any(|s| s.address == e) {
            symbols.push(Symbol {
                name: "entry".into(),
                address: e,
                kind: SymbolKind::External,
                section: 0,
                weak: false,
                thumb: false,
                lib_ordinal: None,
            });
        }
    }
    // Funciones de .pdata (x64 y ARM64).
    let mut starts: Vec<Va> = Vec::new();
    // Lectura propia de RUNTIME_FUNCTION (más robusta que la de goblin ante datos corruptos).
    if let Some(dir) = pe
        .header
        .optional_header
        .as_ref()
        .and_then(|o| o.data_directories.get_exception_table().copied())
    {
        let entry = if arch == Arch::Arm64 { 8usize } else { 12 };
        let rva = dir.virtual_address;
        let off = pe.sections.iter().find_map(|s| {
            let end = s
                .virtual_address
                .checked_add(s.size_of_raw_data.max(s.virtual_size))?;
            (rva >= s.virtual_address && rva < end)
                .then(|| (rva - s.virtual_address) as usize + s.pointer_to_raw_data as usize)
        });
        if let Some(off) = off {
            let n = (dir.size as usize / entry).min(1_000_000);
            for i in 0..n {
                let at = off.saturating_add(i * entry);
                let Some(b) = data
                    .get(at..at + 4)
                    .and_then(|b| <[u8; 4]>::try_from(b).ok())
                else {
                    break;
                };
                let begin = u32::from_le_bytes(b);
                if begin != 0 {
                    starts.push(base + u64::from(begin));
                }
            }
        }
    }
    starts.sort_unstable();
    starts.dedup();
    let dylibs: Vec<DylibRef> = pe
        .libraries
        .iter()
        .map(|l| DylibRef {
            kind: DylibKind::Load,
            name: l.to_string(),
            current_version: String::new(),
            compatibility_version: String::new(),
        })
        .collect();
    let label = format!(
        "PE {} {}",
        if pe.is_lib { "DLL" } else { "EXE" },
        if pe.is_64 { "(PE32+)" } else { "(PE32)" }
    );
    let filetype = if pe.is_lib {
        FileType::Dylib
    } else {
        FileType::Execute
    };
    Ok(MachO::synthetic(
        data,
        Format::Pe,
        label,
        header(arch, pe.is_64, filetype),
        segments,
        symbols,
        exports,
        binds,
        relocs,
        dylibs,
        entry,
        starts,
        Diagnostics::default(),
    ))
}
