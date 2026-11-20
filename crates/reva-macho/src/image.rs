//! Imagen Mach-O completa (un slice) y apertura de ficheros thin/fat.

use crate::commands::{
    parse_load_commands, BuildVersion, DyldInfoCmd, DylibRef, DysymtabCmd, EncryptionInfo,
    LinkeditData, LoadCommand, Section, Segment, SymtabCmd,
};
use crate::dyld_info::{parse_binds, Bind, BindStream};
use crate::error::{MachoError, Result};
use crate::fat::{is_fat, parse_fat, FatSlice};
use crate::fixups::{
    decode_pointer, parse_chained_fixups, ChainedFixups, FixupKind, PacInfo, PointerFormat,
};
use crate::header::MachHeader;
use crate::reader::Bytes;
use crate::symbols::{
    parse_export_trie, parse_function_starts, parse_symtab, Export, Symbol, SymbolKind,
};
use reva_core::{Arch, Diagnostics, Va};
use serde::Serialize;
use std::collections::HashMap;

/// Resultado de leer un puntero del binario, con fixups aplicados.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Ptr {
    Null,
    /// Dirección interna (vmaddr sin slide).
    Addr {
        va: Va,
        #[serde(skip_serializing_if = "Option::is_none")]
        pac: Option<PacInfo>,
    },
    /// Símbolo de otra imagen.
    Import {
        name: String,
        library: Option<String>,
        addend: i64,
    },
    /// No se pudo leer (fuera del fichero, zerofill...).
    Unreadable,
}

impl Ptr {
    /// Dirección interna, si la hay.
    pub fn addr(&self) -> Option<Va> {
        match self {
            Ptr::Addr { va, .. } => Some(*va),
            _ => None,
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Ptr::Null)
    }
}

/// Cómo se aplican las relocaciones de carga en esta imagen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FixupStyle {
    ChainedFixups,
    DyldInfoOpcodes,
    /// arm64e pre-iOS 13 (opcodes + punteros encadenados "threaded").
    ThreadedArm64e,
    None,
}

/// Formato del fichero original.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    MachO,
    /// ELF (Linux / Android: `.so`, ejecutables).
    Elf,
    /// PE/COFF (Windows: `.exe`, `.dll`).
    Pe,
}

/// Un slice Mach-O parseado (o un ELF/PE traducido a la misma estructura).
pub struct MachO<'a> {
    /// Formato de origen.
    pub format: Format,
    /// Punteros resueltos por relocaciones (ELF `RELATIVE`, PE base relocations).
    pub relocs: HashMap<Va, u64>,
    /// Descripción del tipo para mostrar ("ELF shared object", "PE DLL"…).
    pub kind_label: String,
    pub data: Bytes<'a>,
    /// Offset del slice dentro del fichero (0 si no es fat).
    pub fat_offset: u64,
    pub header: MachHeader,
    pub commands: Vec<LoadCommand>,
    pub segments: Vec<Segment>,
    /// Dylibs en orden de carga (ordinal 1 = índice 0).
    pub dylibs: Vec<DylibRef>,
    pub id_dylib: Option<DylibRef>,
    pub uuid: Option<String>,
    pub build: Option<BuildVersion>,
    pub min_version: Option<(String, String)>,
    pub source_version: Option<String>,
    pub encryption: Option<EncryptionInfo>,
    /// Entry point (`LC_MAIN`) como vmaddr.
    pub entry: Option<Va>,
    pub rpaths: Vec<String>,
    pub dylinker: Option<String>,
    pub symtab: Option<SymtabCmd>,
    pub dysymtab: Option<DysymtabCmd>,
    pub dyld_info: Option<DyldInfoCmd>,
    pub linkedit: HashMap<String, LinkeditData>,
    pub symbols: Vec<Symbol>,
    pub exports: Vec<Export>,
    pub function_starts: Vec<Va>,
    pub chained: Option<ChainedFixups>,
    /// Binds clásicos ordenados por ubicación.
    pub binds: Vec<Bind>,
    pub fixup_style: FixupStyle,
    /// vmaddr base de la imagen (segmento con fileoff 0, normalmente `__TEXT`).
    pub base: Va,
    pub diag: Diagnostics,
    /// Índice dirección → nombre (símbolos definidos).
    names: HashMap<Va, usize>,
}

impl<'a> MachO<'a> {
    /// Parsea un slice thin. `data` debe empezar en la cabecera Mach-O.
    pub fn parse(data: &'a [u8], fat_offset: u64) -> Result<MachO<'a>> {
        let (header, be) = MachHeader::parse(data)?;
        let b = if be { Bytes::be(data) } else { Bytes::le(data) };
        let mut diag = Diagnostics::default();
        let cmds = parse_load_commands(
            b,
            header.size(),
            header.ncmds,
            header.sizeofcmds,
            header.is_64,
            &mut diag,
        );

        let mut img = MachO {
            format: Format::MachO,
            relocs: HashMap::new(),
            kind_label: String::new(),
            data: b,
            fat_offset,
            header,
            commands: Vec::with_capacity(cmds.len()),
            segments: vec![],
            dylibs: vec![],
            id_dylib: None,
            uuid: None,
            build: None,
            min_version: None,
            source_version: None,
            encryption: None,
            entry: None,
            rpaths: vec![],
            dylinker: None,
            symtab: None,
            dysymtab: None,
            dyld_info: None,
            linkedit: HashMap::new(),
            symbols: vec![],
            exports: vec![],
            function_starts: vec![],
            chained: None,
            binds: vec![],
            fixup_style: FixupStyle::None,
            base: 0,
            diag: Diagnostics::default(),
            names: HashMap::new(),
        };

        let mut entryoff = None;
        for (_, c) in cmds {
            match &c {
                LoadCommand::Segment(s) => img.segments.push(s.clone()),
                LoadCommand::Dylib(d) => img.dylibs.push(d.clone()),
                LoadCommand::IdDylib(d) => img.id_dylib = Some(d.clone()),
                LoadCommand::Uuid { uuid } => img.uuid = Some(uuid.clone()),
                LoadCommand::BuildVersion(bv) => img.build = Some(bv.clone()),
                LoadCommand::VersionMin {
                    platform, version, ..
                } => img.min_version = Some((platform.clone(), version.clone())),
                LoadCommand::SourceVersion { version } => {
                    img.source_version = Some(version.clone())
                }
                LoadCommand::Encryption(e) => img.encryption = Some(*e),
                LoadCommand::Main { entryoff: e, .. } => entryoff = Some(*e),
                LoadCommand::Rpath { path } => img.rpaths.push(path.clone()),
                LoadCommand::Dylinker { name } => img.dylinker = Some(name.clone()),
                LoadCommand::Symtab(s) => img.symtab = Some(*s),
                LoadCommand::Dysymtab(s) => img.dysymtab = Some(*s),
                LoadCommand::DyldInfo(d) => img.dyld_info = Some(*d),
                LoadCommand::Linkedit { name, data } => {
                    img.linkedit.insert(name.clone(), *data);
                }
                _ => {}
            }
            img.commands.push(c);
        }

        img.base = img
            .segments
            .iter()
            .find(|s| s.fileoff == 0 && s.filesize > 0)
            .or_else(|| img.segments.iter().find(|s| s.segname == "__TEXT"))
            .map(|s| s.vmaddr)
            .unwrap_or(0);
        img.entry = entryoff.map(|e| img.base.wrapping_add(e));

        if let Some(e) = img.encryption {
            if e.cryptid != 0 {
                diag.warn(
                    "encryption",
                    format!(
                        "binario CIFRADO (cryptid={}, {:#x}+{:#x}): el código y las strings de __TEXT no son legibles; descífralo antes",
                        e.cryptid, e.cryptoff, e.cryptsize
                    ),
                );
            }
        }

        img.parse_symbols(&mut diag);
        img.parse_fixups(&mut diag);
        img.diag = diag;
        img.kind_label = format!("Mach-O {}", img.header.filetype.name());
        Ok(img)
    }

    /// Construye la estructura a partir de un ELF/PE ya leído (ver `foreign`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn synthetic(
        data: &'a [u8],
        format: Format,
        kind_label: String,
        header: MachHeader,
        segments: Vec<Segment>,
        symbols: Vec<crate::symbols::Symbol>,
        exports: Vec<crate::symbols::Export>,
        binds: Vec<crate::dyld_info::Bind>,
        relocs: HashMap<Va, u64>,
        dylibs: Vec<DylibRef>,
        entry: Option<Va>,
        function_starts: Vec<Va>,
        diag: Diagnostics,
    ) -> MachO<'a> {
        let base = segments
            .iter()
            .filter(|s| s.vmsize > 0)
            .map(|s| s.vmaddr)
            .min()
            .unwrap_or(0);
        let mut img = MachO {
            format,
            relocs,
            kind_label,
            data: Bytes::le(data),
            fat_offset: 0,
            header,
            commands: vec![],
            segments,
            dylibs,
            id_dylib: None,
            uuid: None,
            build: None,
            min_version: None,
            source_version: None,
            encryption: None,
            entry,
            rpaths: vec![],
            dylinker: None,
            symtab: None,
            dysymtab: None,
            dyld_info: None,
            linkedit: HashMap::new(),
            symbols,
            exports,
            function_starts,
            chained: None,
            binds,
            fixup_style: FixupStyle::None,
            base,
            diag,
            names: HashMap::new(),
        };
        img.binds.sort_by_key(|b| b.location);
        img.binds.dedup_by_key(|b| b.location);
        for (i, s) in img.symbols.iter().enumerate() {
            if matches!(s.kind, SymbolKind::Local | SymbolKind::External)
                && !s.name.is_empty()
                && s.address != 0
            {
                let e = img.names.entry(s.address).or_insert(i);
                if s.kind == SymbolKind::External {
                    *e = i;
                }
            }
        }
        img
    }

    fn linkedit_blob(
        &self,
        d: LinkeditData,
        what: &'static str,
        diag: &mut Diagnostics,
    ) -> Option<&'a [u8]> {
        if d.datasize == 0 {
            return None;
        }
        match self
            .data
            .slice(u64::from(d.dataoff), u64::from(d.datasize), what)
        {
            Ok(s) => Some(s),
            Err(e) => {
                diag.error("linkedit", e.to_string());
                None
            }
        }
    }

    fn parse_symbols(&mut self, diag: &mut Diagnostics) {
        if let Some(st) = self.symtab {
            self.symbols = parse_symtab(
                self.data,
                st.symoff,
                st.nsyms,
                st.stroff,
                st.strsize,
                self.header.is_64,
                diag,
            );
        }
        let trie = self
            .linkedit
            .get("exports_trie")
            .copied()
            .or(self.dyld_info.map(|d| d.export));
        if let Some(t) = trie {
            if let Some(blob) = self.linkedit_blob(t, "exports trie", diag) {
                self.exports = parse_export_trie(blob, self.base, diag);
            }
        }
        if let Some(fs) = self.linkedit.get("function_starts").copied() {
            let text = self
                .segments
                .iter()
                .find(|s| s.segname == "__TEXT")
                .map(|s| s.vmaddr)
                .unwrap_or(self.base);
            if let Some(blob) = self.linkedit_blob(fs, "function starts", diag) {
                self.function_starts = parse_function_starts(blob, text);
            }
        }
        // Índice de nombres: preferimos símbolos externos sobre locales.
        for (i, s) in self.symbols.iter().enumerate() {
            if matches!(s.kind, SymbolKind::Local | SymbolKind::External) && !s.name.is_empty() {
                let e = self.names.entry(s.address).or_insert(i);
                if s.kind == SymbolKind::External {
                    *e = i;
                }
            }
        }
    }

    fn parse_fixups(&mut self, diag: &mut Diagnostics) {
        if let Some(cf) = self.linkedit.get("chained_fixups").copied() {
            if let Some(blob) = self.linkedit_blob(cf, "chained fixups", diag) {
                self.chained = Some(parse_chained_fixups(
                    blob,
                    self.data,
                    &self.segments,
                    self.base,
                    diag,
                ));
                self.fixup_style = FixupStyle::ChainedFixups;
            }
            return;
        }
        let Some(di) = self.dyld_info else { return };
        let ptr = if self.header.is_64 { 8 } else { 4 };
        let mut binds = Vec::new();
        // Nunca más binds que punteros caben en el fichero.
        let limit = (self.data.len() as u64 / ptr) as usize + 1024;
        for (d, stream, what) in [
            (di.bind, BindStream::Regular, "bind opcodes"),
            (di.weak_bind, BindStream::Weak, "weak bind opcodes"),
            (di.lazy_bind, BindStream::Lazy, "lazy bind opcodes"),
        ] {
            if let Some(blob) = self.linkedit_blob(d, what, diag) {
                parse_binds(blob, stream, &self.segments, ptr, limit, &mut binds, diag);
            }
        }
        binds.sort_by_key(|b| b.location);
        // Si una ubicación tiene bind regular y lazy, gana el regular.
        binds.dedup_by_key(|b| b.location);
        self.binds = binds;
        self.fixup_style = if self.header.is_ptrauth() {
            FixupStyle::ThreadedArm64e
        } else {
            FixupStyle::DyldInfoOpcodes
        };
    }

    // ------------------------------------------------------------------
    // Traducción de direcciones y lectura
    // ------------------------------------------------------------------

    /// vmaddr → offset dentro del slice. `None` si no está respaldada por fichero.
    pub fn va_to_offset(&self, va: Va) -> Option<u64> {
        self.segments.iter().find_map(|s| {
            if va >= s.vmaddr && va - s.vmaddr < s.filesize {
                Some(s.fileoff + (va - s.vmaddr))
            } else {
                None
            }
        })
    }

    /// Offset → vmaddr.
    pub fn offset_to_va(&self, off: u64) -> Option<Va> {
        self.segments
            .iter()
            .find(|s| s.filesize > 0 && off >= s.fileoff && off - s.fileoff < s.filesize)
            .map(|s| s.vmaddr + (off - s.fileoff))
    }

    /// Cuántos de los `len` bytes desde `va` existen realmente en el fichero.
    /// Úsalo para acotar cualquier bucle guiado por un tamaño leído del binario.
    pub fn readable_len(&self, va: Va, len: u64) -> u64 {
        let Some(off) = self.va_to_offset(va) else {
            return 0;
        };
        let in_file = (self.data.len() as u64).saturating_sub(off);
        let in_seg = self
            .segments
            .iter()
            .find(|s| va >= s.vmaddr && va - s.vmaddr < s.filesize)
            .map(|s| s.filesize - (va - s.vmaddr))
            .unwrap_or(0);
        len.min(in_file).min(in_seg)
    }

    pub fn ptr_size(&self) -> u64 {
        if self.header.is_64 {
            8
        } else {
            4
        }
    }

    pub fn read_u32(&self, va: Va) -> Option<u32> {
        self.data.u32(self.va_to_offset(va)?, "u32@va").ok()
    }

    pub fn read_i32(&self, va: Va) -> Option<i32> {
        self.read_u32(va).map(|v| v as i32)
    }

    pub fn read_u64(&self, va: Va) -> Option<u64> {
        self.data.u64(self.va_to_offset(va)?, "u64@va").ok()
    }

    pub fn read_bytes(&self, va: Va, len: u64) -> Option<&'a [u8]> {
        self.data
            .slice(self.va_to_offset(va)?, len, "bytes@va")
            .ok()
    }

    /// C-string en una vmaddr (máx. `max` bytes).
    pub fn cstring(&self, va: Va, max: usize) -> Option<String> {
        self.data.cstring(self.va_to_offset(va)?, max)
    }

    /// Lee un puntero en `va` aplicando fixups (chained, binds clásicos o
    /// punteros threaded de arm64e).
    pub fn ptr(&self, va: Va) -> Ptr {
        let raw = if self.header.is_64 {
            self.read_u64(va)
        } else {
            self.read_u32(va).map(u64::from)
        };
        if let Some(ch) = &self.chained {
            if let Some(f) = ch.at(va) {
                return match f.kind {
                    FixupKind::Rebase { target, pac } => Ptr::Addr {
                        va: target & 0x00ff_ffff_ffff_ffff,
                        pac,
                    },
                    FixupKind::Bind { import, addend, .. } => self.import_ptr(ch, import, addend),
                };
            }
        } else if !self.binds.is_empty() {
            if let Ok(i) = self.binds.binary_search_by_key(&va, |b| b.location) {
                if let Some(b) = self.binds.get(i) {
                    return Ptr::Import {
                        name: b.symbol.clone(),
                        library: self.library_name(b.lib_ordinal),
                        addend: b.addend,
                    };
                }
            }
        }
        if let Some(&v) = self.relocs.get(&va) {
            return Ptr::Addr { va: v, pac: None };
        }
        let Some(raw) = raw else {
            return Ptr::Unreadable;
        };
        if raw == 0 {
            return Ptr::Null;
        }
        // arm64e sin chained fixups: los rebases van "threaded" en formato ARM64E.
        if self.fixup_style == FixupStyle::ThreadedArm64e && raw >> 62 != 0 {
            if let Some((FixupKind::Rebase { target, pac }, _)) =
                decode_pointer(PointerFormat(1), raw, self.base, 0)
            {
                return Ptr::Addr { va: target, pac };
            }
        }
        Ptr::Addr { va: raw, pac: None }
    }

    fn import_ptr(&self, ch: &ChainedFixups, import: u32, addend: i64) -> Ptr {
        match ch.imports.get(import as usize) {
            Some(imp) => Ptr::Import {
                name: imp.name.clone(),
                library: self.library_name(imp.lib_ordinal),
                addend: addend.wrapping_add(imp.addend),
            },
            None => Ptr::Import {
                name: format!("<import#{import}>"),
                library: None,
                addend,
            },
        }
    }

    /// Nombre de la librería de un ordinal.
    pub fn library_name(&self, ordinal: i32) -> Option<String> {
        match ordinal {
            0 => Some("<self>".into()),
            -1 => Some("<main executable>".into()),
            -2 => Some("<flat namespace>".into()),
            -3 => Some("<weak lookup>".into()),
            n if n > 0 => self.dylibs.get((n - 1) as usize).map(|d| d.name.clone()),
            _ => None,
        }
    }

    // ------------------------------------------------------------------
    // Secciones y símbolos
    // ------------------------------------------------------------------

    /// Tipo legible: `MH_EXECUTE`… en Mach-O, `ELF shared object (x86_64)`/`PE DLL…` en el resto.
    pub fn type_label(&self) -> String {
        match self.format {
            Format::MachO => self.header.filetype.name().to_string(),
            _ => self.kind_label.clone(),
        }
    }

    pub fn sections(&self) -> impl Iterator<Item = &Section> {
        self.segments.iter().flat_map(|s| s.sections.iter())
    }

    /// Primera sección con ese nombre (cualquier segmento), p. ej. `__objc_classlist`.
    pub fn section_named(&self, sectname: &str) -> Option<&Section> {
        self.sections().find(|s| s.sectname == sectname)
    }

    /// Todas las secciones con ese nombre (puede haber en `__DATA` y `__DATA_CONST`).
    pub fn sections_named<'s>(
        &'s self,
        sectname: &'s str,
    ) -> impl Iterator<Item = &'s Section> + 's {
        self.sections().filter(move |s| s.sectname == sectname)
    }

    pub fn section(&self, segname: &str, sectname: &str) -> Option<&Section> {
        self.sections()
            .find(|s| s.segname == segname && s.sectname == sectname)
    }

    pub fn section_containing(&self, va: Va) -> Option<&Section> {
        self.sections().find(|s| s.contains(va))
    }

    pub fn segment_containing(&self, va: Va) -> Option<&Segment> {
        self.segments.iter().find(|s| s.contains(va))
    }

    /// Nombre de símbolo definido exactamente en `va`.
    pub fn symbol_name_at(&self, va: Va) -> Option<&str> {
        self.names
            .get(&va)
            .and_then(|&i| self.symbols.get(i))
            .map(|s| s.name.as_str())
    }

    /// Número total de secciones.
    pub fn section_count(&self) -> usize {
        self.segments.iter().map(|s| s.sections.len()).sum()
    }

    pub fn arch(&self) -> Arch {
        self.header.arch
    }

    /// `true` si `__TEXT` está cifrado (FairPlay).
    pub fn is_encrypted(&self) -> bool {
        self.encryption.is_some_and(|e| e.cryptid != 0)
    }
}

/// Contenedor del fichero: thin o fat.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Container {
    Thin,
    Fat { slices: Vec<FatSlice> },
}

/// Fichero Mach-O abierto (thin o fat), sin parsear aún ningún slice.
pub struct MachFile<'a> {
    pub data: &'a [u8],
    pub container: Container,
    /// ELF o PE (se traducen con `foreign`).
    pub foreign: Option<Format>,
}

impl<'a> MachFile<'a> {
    pub fn open(data: &'a [u8]) -> Result<MachFile<'a>> {
        if let Some(f) = crate::foreign::detect(data) {
            // Valida ya (para dar el error al abrir, no al analizar).
            crate::foreign::parse(data, f)?;
            return Ok(MachFile {
                data,
                container: Container::Thin,
                foreign: Some(f),
            });
        }
        if is_fat(data) {
            let slices = parse_fat(data)?;
            Ok(MachFile {
                data,
                container: Container::Fat { slices },
                foreign: None,
            })
        } else {
            // Valida que es Mach-O.
            MachHeader::parse(data)?;
            Ok(MachFile {
                data,
                container: Container::Thin,
                foreign: None,
            })
        }
    }

    /// Arquitecturas disponibles.
    pub fn archs(&self) -> Vec<Arch> {
        if let Some(f) = self.foreign {
            return crate::foreign::parse(self.data, f)
                .map(|i| vec![i.arch()])
                .unwrap_or_default();
        }
        match &self.container {
            Container::Thin => MachHeader::parse(self.data)
                .map(|(h, _)| vec![h.arch])
                .unwrap_or_default(),
            Container::Fat { slices } => slices.iter().map(|s| s.arch).collect(),
        }
    }

    /// Parsea el slice de `arch`, o el preferido (arm64e > arm64 > x86_64 > primero).
    pub fn image(&self, arch: Option<Arch>) -> Result<MachO<'a>> {
        if let Some(f) = self.foreign {
            let img = crate::foreign::parse(self.data, f)?;
            if let Some(a) = arch {
                if a != img.arch() {
                    return Err(MachoError::ArchNotFound(
                        a.to_string(),
                        img.arch().to_string(),
                    ));
                }
            }
            return Ok(img);
        }
        match &self.container {
            Container::Thin => {
                let img = MachO::parse(self.data, 0)?;
                if let Some(a) = arch {
                    if a != img.arch() {
                        return Err(MachoError::ArchNotFound(
                            a.to_string(),
                            img.arch().to_string(),
                        ));
                    }
                }
                Ok(img)
            }
            Container::Fat { slices } => {
                let pick = match arch {
                    Some(a) => slices.iter().find(|s| s.arch == a).ok_or_else(|| {
                        let avail: Vec<String> =
                            slices.iter().map(|s| s.arch.to_string()).collect();
                        MachoError::ArchNotFound(a.to_string(), avail.join(", "))
                    })?,
                    None => [Arch::Arm64e, Arch::Arm64, Arch::X86_64]
                        .iter()
                        .find_map(|a| slices.iter().find(|s| s.arch == *a))
                        .or(slices.first())
                        .ok_or(MachoError::EmptyFat)?,
                };
                let d = Bytes::le(self.data).slice(pick.offset, pick.size, "fat slice")?;
                MachO::parse(d, pick.offset)
            }
        }
    }
}
