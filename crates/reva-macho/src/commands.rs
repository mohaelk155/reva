//! Load commands: segmentos, secciones y el resto de comandos relevantes.

use crate::error::Result;
use crate::reader::Bytes;
use reva_core::Diagnostics;
use serde::Serialize;

pub const LC_REQ_DYLD: u32 = 0x8000_0000;
pub const LC_SEGMENT: u32 = 0x1;
pub const LC_SYMTAB: u32 = 0x2;
pub const LC_THREAD: u32 = 0x4;
pub const LC_UNIXTHREAD: u32 = 0x5;
pub const LC_DYSYMTAB: u32 = 0xb;
pub const LC_LOAD_DYLIB: u32 = 0xc;
pub const LC_ID_DYLIB: u32 = 0xd;
pub const LC_LOAD_DYLINKER: u32 = 0xe;
pub const LC_ID_DYLINKER: u32 = 0xf;
pub const LC_LOAD_WEAK_DYLIB: u32 = 0x18 | LC_REQ_DYLD;
pub const LC_SEGMENT_64: u32 = 0x19;
pub const LC_UUID: u32 = 0x1b;
pub const LC_RPATH: u32 = 0x1c | LC_REQ_DYLD;
pub const LC_CODE_SIGNATURE: u32 = 0x1d;
pub const LC_SEGMENT_SPLIT_INFO: u32 = 0x1e;
pub const LC_REEXPORT_DYLIB: u32 = 0x1f | LC_REQ_DYLD;
pub const LC_LAZY_LOAD_DYLIB: u32 = 0x20;
pub const LC_ENCRYPTION_INFO: u32 = 0x21;
pub const LC_DYLD_INFO: u32 = 0x22;
pub const LC_DYLD_INFO_ONLY: u32 = 0x22 | LC_REQ_DYLD;
pub const LC_LOAD_UPWARD_DYLIB: u32 = 0x23 | LC_REQ_DYLD;
pub const LC_VERSION_MIN_MACOSX: u32 = 0x24;
pub const LC_VERSION_MIN_IPHONEOS: u32 = 0x25;
pub const LC_FUNCTION_STARTS: u32 = 0x26;
pub const LC_DYLD_ENVIRONMENT: u32 = 0x27;
pub const LC_MAIN: u32 = 0x28 | LC_REQ_DYLD;
pub const LC_DATA_IN_CODE: u32 = 0x29;
pub const LC_SOURCE_VERSION: u32 = 0x2a;
pub const LC_DYLIB_CODE_SIGN_DRS: u32 = 0x2b;
pub const LC_ENCRYPTION_INFO_64: u32 = 0x2c;
pub const LC_LINKER_OPTION: u32 = 0x2d;
pub const LC_LINKER_OPTIMIZATION_HINT: u32 = 0x2e;
pub const LC_VERSION_MIN_TVOS: u32 = 0x2f;
pub const LC_VERSION_MIN_WATCHOS: u32 = 0x30;
pub const LC_NOTE: u32 = 0x31;
pub const LC_BUILD_VERSION: u32 = 0x32;
pub const LC_DYLD_EXPORTS_TRIE: u32 = 0x33 | LC_REQ_DYLD;
pub const LC_DYLD_CHAINED_FIXUPS: u32 = 0x34 | LC_REQ_DYLD;
pub const LC_FILESET_ENTRY: u32 = 0x35 | LC_REQ_DYLD;
pub const LC_ATOM_INFO: u32 = 0x36;

/// Nombre simbólico de un load command.
pub fn lc_name(cmd: u32) -> String {
    let n = match cmd {
        LC_SEGMENT => "LC_SEGMENT",
        LC_SYMTAB => "LC_SYMTAB",
        LC_THREAD => "LC_THREAD",
        LC_UNIXTHREAD => "LC_UNIXTHREAD",
        LC_DYSYMTAB => "LC_DYSYMTAB",
        LC_LOAD_DYLIB => "LC_LOAD_DYLIB",
        LC_ID_DYLIB => "LC_ID_DYLIB",
        LC_LOAD_DYLINKER => "LC_LOAD_DYLINKER",
        LC_ID_DYLINKER => "LC_ID_DYLINKER",
        LC_LOAD_WEAK_DYLIB => "LC_LOAD_WEAK_DYLIB",
        LC_SEGMENT_64 => "LC_SEGMENT_64",
        LC_UUID => "LC_UUID",
        LC_RPATH => "LC_RPATH",
        LC_CODE_SIGNATURE => "LC_CODE_SIGNATURE",
        LC_SEGMENT_SPLIT_INFO => "LC_SEGMENT_SPLIT_INFO",
        LC_REEXPORT_DYLIB => "LC_REEXPORT_DYLIB",
        LC_LAZY_LOAD_DYLIB => "LC_LAZY_LOAD_DYLIB",
        LC_ENCRYPTION_INFO => "LC_ENCRYPTION_INFO",
        LC_DYLD_INFO => "LC_DYLD_INFO",
        LC_DYLD_INFO_ONLY => "LC_DYLD_INFO_ONLY",
        LC_LOAD_UPWARD_DYLIB => "LC_LOAD_UPWARD_DYLIB",
        LC_VERSION_MIN_MACOSX => "LC_VERSION_MIN_MACOSX",
        LC_VERSION_MIN_IPHONEOS => "LC_VERSION_MIN_IPHONEOS",
        LC_FUNCTION_STARTS => "LC_FUNCTION_STARTS",
        LC_DYLD_ENVIRONMENT => "LC_DYLD_ENVIRONMENT",
        LC_MAIN => "LC_MAIN",
        LC_DATA_IN_CODE => "LC_DATA_IN_CODE",
        LC_SOURCE_VERSION => "LC_SOURCE_VERSION",
        LC_DYLIB_CODE_SIGN_DRS => "LC_DYLIB_CODE_SIGN_DRS",
        LC_ENCRYPTION_INFO_64 => "LC_ENCRYPTION_INFO_64",
        LC_LINKER_OPTION => "LC_LINKER_OPTION",
        LC_LINKER_OPTIMIZATION_HINT => "LC_LINKER_OPTIMIZATION_HINT",
        LC_VERSION_MIN_TVOS => "LC_VERSION_MIN_TVOS",
        LC_VERSION_MIN_WATCHOS => "LC_VERSION_MIN_WATCHOS",
        LC_NOTE => "LC_NOTE",
        LC_BUILD_VERSION => "LC_BUILD_VERSION",
        LC_DYLD_EXPORTS_TRIE => "LC_DYLD_EXPORTS_TRIE",
        LC_DYLD_CHAINED_FIXUPS => "LC_DYLD_CHAINED_FIXUPS",
        LC_FILESET_ENTRY => "LC_FILESET_ENTRY",
        LC_ATOM_INFO => "LC_ATOM_INFO",
        other => return format!("LC_{other:#x}"),
    };
    n.to_string()
}

/// Versión empaquetada `xxxx.yy.zz` (nibbles) como string.
pub fn fmt_version(v: u32) -> String {
    let (a, b, c) = (v >> 16, (v >> 8) & 0xff, v & 0xff);
    if c == 0 {
        format!("{a}.{b}")
    } else {
        format!("{a}.{b}.{c}")
    }
}

/// `LC_SOURCE_VERSION`: A.B.C.D.E empaquetado en 24.10.10.10.10 bits.
pub fn fmt_source_version(v: u64) -> String {
    format!(
        "{}.{}.{}.{}.{}",
        v >> 40,
        (v >> 30) & 0x3ff,
        (v >> 20) & 0x3ff,
        (v >> 10) & 0x3ff,
        v & 0x3ff
    )
}

/// Plataforma de `LC_BUILD_VERSION`.
pub fn platform_name(p: u32) -> String {
    match p {
        1 => "macOS".into(),
        2 => "iOS".into(),
        3 => "tvOS".into(),
        4 => "watchOS".into(),
        5 => "bridgeOS".into(),
        6 => "Mac Catalyst".into(),
        7 => "iOS Simulator".into(),
        8 => "tvOS Simulator".into(),
        9 => "watchOS Simulator".into(),
        10 => "DriverKit".into(),
        11 => "visionOS".into(),
        12 => "visionOS Simulator".into(),
        o => format!("platform({o})"),
    }
}

/// Sección de un segmento.
#[derive(Debug, Clone, Serialize)]
pub struct Section {
    pub sectname: String,
    pub segname: String,
    pub addr: u64,
    pub size: u64,
    pub offset: u32,
    pub align: u32,
    pub reloff: u32,
    pub nreloc: u32,
    pub flags: u32,
    pub reserved1: u32,
    pub reserved2: u32,
}

pub const SECTION_TYPE: u32 = 0xff;
pub const S_ZEROFILL: u32 = 0x1;
pub const S_CSTRING_LITERALS: u32 = 0x2;
pub const S_NON_LAZY_SYMBOL_POINTERS: u32 = 0x6;
pub const S_LAZY_SYMBOL_POINTERS: u32 = 0x7;
pub const S_SYMBOL_STUBS: u32 = 0x8;
pub const S_MOD_INIT_FUNC_POINTERS: u32 = 0x9;
pub const S_MOD_TERM_FUNC_POINTERS: u32 = 0xa;
pub const S_GB_ZEROFILL: u32 = 0xc;
pub const S_THREAD_LOCAL_ZEROFILL: u32 = 0x12;
pub const S_INIT_FUNC_OFFSETS: u32 = 0x16;
pub const S_ATTR_PURE_INSTRUCTIONS: u32 = 0x8000_0000;
pub const S_ATTR_SOME_INSTRUCTIONS: u32 = 0x400;

impl Section {
    pub fn kind(&self) -> u32 {
        self.flags & SECTION_TYPE
    }

    /// Las secciones zerofill no ocupan bytes en el fichero.
    pub fn is_zerofill(&self) -> bool {
        matches!(
            self.kind(),
            S_ZEROFILL | S_GB_ZEROFILL | S_THREAD_LOCAL_ZEROFILL
        )
    }

    pub fn has_code(&self) -> bool {
        self.flags & (S_ATTR_PURE_INSTRUCTIONS | S_ATTR_SOME_INSTRUCTIONS) != 0
    }

    pub fn contains(&self, va: u64) -> bool {
        va >= self.addr && va - self.addr < self.size
    }

    /// Nombre completo `__SEG,__sect`.
    pub fn full_name(&self) -> String {
        if !self.segname.starts_with("__") && !self.sectname.starts_with("__") {
            // ELF/PE: el segmento es sintético; el nombre de la sección basta.
            return self.sectname.clone();
        }
        format!("{},{}", self.segname, self.sectname)
    }

    pub fn kind_name(&self) -> &'static str {
        match self.kind() {
            0x0 => "regular",
            S_ZEROFILL => "zerofill",
            S_CSTRING_LITERALS => "cstring_literals",
            0x3 => "4byte_literals",
            0x4 => "8byte_literals",
            0x5 => "literal_pointers",
            S_NON_LAZY_SYMBOL_POINTERS => "non_lazy_symbol_pointers",
            S_LAZY_SYMBOL_POINTERS => "lazy_symbol_pointers",
            S_SYMBOL_STUBS => "symbol_stubs",
            S_MOD_INIT_FUNC_POINTERS => "mod_init_func_pointers",
            S_MOD_TERM_FUNC_POINTERS => "mod_term_func_pointers",
            0xb => "coalesced",
            S_GB_ZEROFILL => "gb_zerofill",
            0xd => "interposing",
            0xe => "16byte_literals",
            0xf => "dtrace_dof",
            0x10 => "lazy_dylib_symbol_pointers",
            0x11 => "thread_local_regular",
            S_THREAD_LOCAL_ZEROFILL => "thread_local_zerofill",
            0x13 => "thread_local_variables",
            0x14 => "thread_local_variable_pointers",
            0x15 => "thread_local_init_function_pointers",
            S_INIT_FUNC_OFFSETS => "init_func_offsets",
            _ => "unknown",
        }
    }
}

/// Segmento (`LC_SEGMENT` / `LC_SEGMENT_64`) con sus secciones.
#[derive(Debug, Clone, Serialize)]
pub struct Segment {
    pub segname: String,
    pub vmaddr: u64,
    pub vmsize: u64,
    pub fileoff: u64,
    pub filesize: u64,
    pub maxprot: u32,
    pub initprot: u32,
    pub flags: u32,
    pub sections: Vec<Section>,
}

impl Segment {
    pub fn contains(&self, va: u64) -> bool {
        va >= self.vmaddr && va - self.vmaddr < self.vmsize
    }

    /// Permisos estilo `r-x`.
    pub fn prot_string(prot: u32) -> String {
        format!(
            "{}{}{}",
            if prot & 1 != 0 { 'r' } else { '-' },
            if prot & 2 != 0 { 'w' } else { '-' },
            if prot & 4 != 0 { 'x' } else { '-' }
        )
    }
}

/// Dylib referenciada (`LC_LOAD_DYLIB` y variantes).
#[derive(Debug, Clone, Serialize)]
pub struct DylibRef {
    pub kind: DylibKind,
    pub name: String,
    pub current_version: String,
    pub compatibility_version: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DylibKind {
    Load,
    Weak,
    Reexport,
    Upward,
    Lazy,
}

/// Rango `(dataoff, datasize)` dentro de `__LINKEDIT`.
#[derive(Debug, Clone, Copy, Serialize, Default)]
pub struct LinkeditData {
    pub dataoff: u32,
    pub datasize: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Default)]
pub struct SymtabCmd {
    pub symoff: u32,
    pub nsyms: u32,
    pub stroff: u32,
    pub strsize: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Default)]
pub struct DysymtabCmd {
    pub ilocalsym: u32,
    pub nlocalsym: u32,
    pub iextdefsym: u32,
    pub nextdefsym: u32,
    pub iundefsym: u32,
    pub nundefsym: u32,
    pub indirectsymoff: u32,
    pub nindirectsyms: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Default)]
pub struct DyldInfoCmd {
    pub rebase: LinkeditData,
    pub bind: LinkeditData,
    pub weak_bind: LinkeditData,
    pub lazy_bind: LinkeditData,
    pub export: LinkeditData,
}

#[derive(Debug, Clone, Serialize)]
pub struct BuildVersion {
    pub platform: String,
    pub minos: String,
    pub sdk: String,
    /// Herramientas (`clang`, `ld`...) con su versión.
    pub tools: Vec<(String, String)>,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct EncryptionInfo {
    pub cryptoff: u32,
    pub cryptsize: u32,
    pub cryptid: u32,
}

/// Load command ya interpretado.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LoadCommand {
    Segment(Segment),
    Symtab(SymtabCmd),
    Dysymtab(DysymtabCmd),
    Dylib(DylibRef),
    IdDylib(DylibRef),
    Dylinker {
        name: String,
    },
    Rpath {
        path: String,
    },
    Uuid {
        uuid: String,
    },
    Main {
        entryoff: u64,
        stacksize: u64,
    },
    BuildVersion(BuildVersion),
    VersionMin {
        platform: String,
        version: String,
        sdk: String,
    },
    SourceVersion {
        version: String,
    },
    Encryption(EncryptionInfo),
    DyldInfo(DyldInfoCmd),
    /// Bloques en `__LINKEDIT` (fixups, exports, firma, function starts...).
    Linkedit {
        name: String,
        data: LinkeditData,
    },
    LinkerOption {
        options: Vec<String>,
    },
    Other {
        cmd: u32,
        name: String,
        size: u32,
    },
}

/// Lector de un load command concreto.
struct Lc<'a> {
    b: Bytes<'a>,
    off: u64,
    size: u32,
}

impl Lc<'_> {
    fn u32(&self, at: u64) -> Result<u32> {
        self.b.u32(self.off + at, "load_command")
    }
    fn u64(&self, at: u64) -> Result<u64> {
        self.b.u64(self.off + at, "load_command")
    }
    /// `lc_str`: offset relativo al comando, string dentro de `cmdsize`.
    fn lc_str(&self, at: u64) -> Result<String> {
        let rel = u64::from(self.u32(at)?);
        if rel >= u64::from(self.size) {
            return Ok(String::new());
        }
        self.b
            .fixed_str(self.off + rel, u64::from(self.size) - rel, "lc_str")
    }
}

fn parse_segment(lc: &Lc, is_64: bool, file_len: u64, diag: &mut Diagnostics) -> Result<Segment> {
    let b = lc.b;
    let o = lc.off;
    let (mut seg, nsects, sect_start, sect_size) = if is_64 {
        let s = Segment {
            segname: b.fixed_str(o + 8, 16, "segname")?,
            vmaddr: lc.u64(24)?,
            vmsize: lc.u64(32)?,
            fileoff: lc.u64(40)?,
            filesize: lc.u64(48)?,
            maxprot: lc.u32(56)?,
            initprot: lc.u32(60)?,
            flags: lc.u32(68)?,
            sections: vec![],
        };
        (s, lc.u32(64)?, 72u64, 80u64)
    } else {
        let s = Segment {
            segname: b.fixed_str(o + 8, 16, "segname")?,
            vmaddr: u64::from(lc.u32(24)?),
            vmsize: u64::from(lc.u32(28)?),
            fileoff: u64::from(lc.u32(32)?),
            filesize: u64::from(lc.u32(36)?),
            maxprot: lc.u32(40)?,
            initprot: lc.u32(44)?,
            flags: lc.u32(52)?,
            sections: vec![],
        };
        (s, lc.u32(48)?, 56u64, 68u64)
    };

    if seg.fileoff.saturating_add(seg.filesize) > file_len {
        diag.warn(
            "segments",
            format!("{}: fileoff+filesize sale del fichero", seg.segname),
        );
    }
    let max_sects = (u64::from(lc.size).saturating_sub(sect_start)) / sect_size;
    if u64::from(nsects) > max_sects {
        diag.error(
            "segments",
            format!("{}: nsects={nsects} no cabe en cmdsize", seg.segname),
        );
    }
    for i in 0..u64::from(nsects).min(max_sects) {
        let so = o + sect_start + i * sect_size;
        let sect = if is_64 {
            // Layout section_64: sectname@0x00 segname@0x10 addr@0x20 size@0x28
            // offset@0x30 align@0x34 reloff@0x38 nreloc@0x3c flags@0x40 res1@0x44 res2@0x48
            Section {
                sectname: b.fixed_str(so, 16, "sectname")?,
                segname: b.fixed_str(so + 0x10, 16, "section.segname")?,
                addr: b.u64(so + 0x20, "section.addr")?,
                size: b.u64(so + 0x28, "section.size")?,
                offset: b.u32(so + 0x30, "section.offset")?,
                align: b.u32(so + 0x34, "section.align")?,
                reloff: b.u32(so + 0x38, "section.reloff")?,
                nreloc: b.u32(so + 0x3c, "section.nreloc")?,
                flags: b.u32(so + 0x40, "section.flags")?,
                reserved1: b.u32(so + 0x44, "section.reserved1")?,
                reserved2: b.u32(so + 0x48, "section.reserved2")?,
            }
        } else {
            Section {
                sectname: b.fixed_str(so, 16, "sectname")?,
                segname: b.fixed_str(so + 0x10, 16, "section.segname")?,
                addr: u64::from(b.u32(so + 0x20, "section.addr")?),
                size: u64::from(b.u32(so + 0x24, "section.size")?),
                offset: b.u32(so + 0x28, "section.offset")?,
                align: b.u32(so + 0x2c, "section.align")?,
                reloff: b.u32(so + 0x30, "section.reloff")?,
                nreloc: b.u32(so + 0x34, "section.nreloc")?,
                flags: b.u32(so + 0x38, "section.flags")?,
                reserved1: b.u32(so + 0x3c, "section.reserved1")?,
                reserved2: b.u32(so + 0x40, "section.reserved2")?,
            }
        };
        // Verificación de layout: los datos de la sección deben caer
        // dentro del fichero y de su segmento.
        if !sect.is_zerofill() && sect.size > 0 {
            let end = u64::from(sect.offset).saturating_add(sect.size);
            if end > file_len {
                diag.warn_at(
                    "sections",
                    sect.addr,
                    format!(
                        "{}: offset {:#x}+{:#x} fuera del fichero",
                        sect.full_name(),
                        sect.offset,
                        sect.size
                    ),
                );
            }
            if seg.vmsize > 0
                && (sect.addr < seg.vmaddr
                    || sect.addr.saturating_add(sect.size) > seg.vmaddr + seg.vmsize)
            {
                diag.warn_at(
                    "sections",
                    sect.addr,
                    format!("{}: fuera del rango VM de su segmento", sect.full_name()),
                );
            }
        }
        seg.sections.push(sect);
    }
    Ok(seg)
}

fn dylib(lc: &Lc, kind: DylibKind) -> Result<DylibRef> {
    Ok(DylibRef {
        kind,
        name: lc.lc_str(8)?,
        current_version: fmt_version(lc.u32(16)?),
        compatibility_version: fmt_version(lc.u32(20)?),
    })
}

fn linkedit(lc: &Lc, name: &str) -> Result<LoadCommand> {
    Ok(LoadCommand::Linkedit {
        name: name.to_string(),
        data: LinkeditData {
            dataoff: lc.u32(8)?,
            datasize: lc.u32(12)?,
        },
    })
}

fn parse_one(
    lc: &Lc,
    cmd: u32,
    is_64: bool,
    file_len: u64,
    diag: &mut Diagnostics,
) -> Result<LoadCommand> {
    Ok(match cmd {
        LC_SEGMENT_64 if is_64 => LoadCommand::Segment(parse_segment(lc, true, file_len, diag)?),
        LC_SEGMENT if !is_64 => LoadCommand::Segment(parse_segment(lc, false, file_len, diag)?),
        LC_SYMTAB => LoadCommand::Symtab(SymtabCmd {
            symoff: lc.u32(8)?,
            nsyms: lc.u32(12)?,
            stroff: lc.u32(16)?,
            strsize: lc.u32(20)?,
        }),
        LC_DYSYMTAB => LoadCommand::Dysymtab(DysymtabCmd {
            ilocalsym: lc.u32(8)?,
            nlocalsym: lc.u32(12)?,
            iextdefsym: lc.u32(16)?,
            nextdefsym: lc.u32(20)?,
            iundefsym: lc.u32(24)?,
            nundefsym: lc.u32(28)?,
            indirectsymoff: lc.u32(56)?,
            nindirectsyms: lc.u32(60)?,
        }),
        LC_LOAD_DYLIB => LoadCommand::Dylib(dylib(lc, DylibKind::Load)?),
        LC_LOAD_WEAK_DYLIB => LoadCommand::Dylib(dylib(lc, DylibKind::Weak)?),
        LC_REEXPORT_DYLIB => LoadCommand::Dylib(dylib(lc, DylibKind::Reexport)?),
        LC_LOAD_UPWARD_DYLIB => LoadCommand::Dylib(dylib(lc, DylibKind::Upward)?),
        LC_LAZY_LOAD_DYLIB => LoadCommand::Dylib(dylib(lc, DylibKind::Lazy)?),
        LC_ID_DYLIB => LoadCommand::IdDylib(dylib(lc, DylibKind::Load)?),
        LC_LOAD_DYLINKER | LC_ID_DYLINKER | LC_DYLD_ENVIRONMENT => LoadCommand::Dylinker {
            name: lc.lc_str(8)?,
        },
        LC_RPATH => LoadCommand::Rpath {
            path: lc.lc_str(8)?,
        },
        LC_UUID => {
            let u = lc.b.slice(lc.off + 8, 16, "uuid")?;
            let hex: Vec<String> = u.iter().map(|b| format!("{b:02X}")).collect();
            let h = hex.concat();
            let uuid = format!(
                "{}-{}-{}-{}-{}",
                h.get(0..8).unwrap_or_default(),
                h.get(8..12).unwrap_or_default(),
                h.get(12..16).unwrap_or_default(),
                h.get(16..20).unwrap_or_default(),
                h.get(20..32).unwrap_or_default()
            );
            LoadCommand::Uuid { uuid }
        }
        LC_MAIN => LoadCommand::Main {
            entryoff: lc.u64(8)?,
            stacksize: lc.u64(16)?,
        },
        LC_BUILD_VERSION => {
            let ntools = lc.u32(20)?;
            let mut tools = Vec::new();
            for i in 0..u64::from(ntools.min(16)) {
                let t = lc.u32(24 + i * 8)?;
                let v = lc.u32(28 + i * 8)?;
                let name = match t {
                    1 => "clang".to_string(),
                    2 => "swift".to_string(),
                    3 => "ld".to_string(),
                    4 => "lld".to_string(),
                    o => format!("tool({o})"),
                };
                tools.push((name, fmt_version(v)));
            }
            LoadCommand::BuildVersion(BuildVersion {
                platform: platform_name(lc.u32(8)?),
                minos: fmt_version(lc.u32(12)?),
                sdk: fmt_version(lc.u32(16)?),
                tools,
            })
        }
        LC_VERSION_MIN_MACOSX
        | LC_VERSION_MIN_IPHONEOS
        | LC_VERSION_MIN_TVOS
        | LC_VERSION_MIN_WATCHOS => {
            let platform = match cmd {
                LC_VERSION_MIN_MACOSX => "macOS",
                LC_VERSION_MIN_IPHONEOS => "iOS",
                LC_VERSION_MIN_TVOS => "tvOS",
                _ => "watchOS",
            };
            LoadCommand::VersionMin {
                platform: platform.into(),
                version: fmt_version(lc.u32(8)?),
                sdk: fmt_version(lc.u32(12)?),
            }
        }
        LC_SOURCE_VERSION => LoadCommand::SourceVersion {
            version: fmt_source_version(lc.u64(8)?),
        },
        LC_ENCRYPTION_INFO | LC_ENCRYPTION_INFO_64 => LoadCommand::Encryption(EncryptionInfo {
            cryptoff: lc.u32(8)?,
            cryptsize: lc.u32(12)?,
            cryptid: lc.u32(16)?,
        }),
        LC_DYLD_INFO | LC_DYLD_INFO_ONLY => {
            let ld = |at: u64| -> Result<LinkeditData> {
                Ok(LinkeditData {
                    dataoff: lc.u32(at)?,
                    datasize: lc.u32(at + 4)?,
                })
            };
            LoadCommand::DyldInfo(DyldInfoCmd {
                rebase: ld(8)?,
                bind: ld(16)?,
                weak_bind: ld(24)?,
                lazy_bind: ld(32)?,
                export: ld(40)?,
            })
        }
        LC_CODE_SIGNATURE => linkedit(lc, "code_signature")?,
        LC_SEGMENT_SPLIT_INFO => linkedit(lc, "segment_split_info")?,
        LC_FUNCTION_STARTS => linkedit(lc, "function_starts")?,
        LC_DATA_IN_CODE => linkedit(lc, "data_in_code")?,
        LC_DYLIB_CODE_SIGN_DRS => linkedit(lc, "dylib_code_sign_drs")?,
        LC_LINKER_OPTIMIZATION_HINT => linkedit(lc, "linker_optimization_hint")?,
        LC_DYLD_EXPORTS_TRIE => linkedit(lc, "exports_trie")?,
        LC_DYLD_CHAINED_FIXUPS => linkedit(lc, "chained_fixups")?,
        LC_ATOM_INFO => linkedit(lc, "atom_info")?,
        LC_LINKER_OPTION => {
            let count = lc.u32(8)?;
            let mut options = Vec::new();
            let mut p = lc.off + 12;
            let end = lc.off + u64::from(lc.size);
            for _ in 0..count.min(256) {
                let Some(s) = lc.b.cstring(p, (end.saturating_sub(p)) as usize) else {
                    break;
                };
                p += s.len() as u64 + 1;
                options.push(s);
            }
            LoadCommand::LinkerOption { options }
        }
        other => LoadCommand::Other {
            cmd: other,
            name: lc_name(other),
            size: lc.size,
        },
    })
}

/// Recorre todos los load commands tras la cabecera.
///
/// Un comando corrupto se registra en `diag` y se salta; un `cmdsize`
/// imposible detiene el recorrido (no se puede saber dónde sigue).
pub fn parse_load_commands(
    b: Bytes,
    header_size: u64,
    ncmds: u32,
    sizeofcmds: u32,
    is_64: bool,
    diag: &mut Diagnostics,
) -> Vec<(u32, LoadCommand)> {
    let mut out = Vec::new();
    let file_len = b.len() as u64;
    let end = header_size
        .saturating_add(u64::from(sizeofcmds))
        .min(file_len);
    if header_size + u64::from(sizeofcmds) > file_len {
        diag.error("load_commands", "sizeofcmds excede el tamaño del fichero");
    }
    let mut off = header_size;
    for i in 0..ncmds {
        if off + 8 > end {
            diag.error(
                "load_commands",
                format!("ncmds={ncmds} pero solo caben {i} comandos"),
            );
            break;
        }
        let (Ok(cmd), Ok(size)) = (b.u32(off, "lc.cmd"), b.u32(off + 4, "lc.cmdsize")) else {
            diag.error("load_commands", format!("comando #{i} ilegible"));
            break;
        };
        if size < 8 || off + u64::from(size) > end {
            diag.error(
                "load_commands",
                format!(
                    "comando #{i} ({}) con cmdsize={size} inválido",
                    lc_name(cmd)
                ),
            );
            break;
        }
        let lc = Lc { b, off, size };
        match parse_one(&lc, cmd, is_64, file_len, diag) {
            Ok(c) => out.push((cmd, c)),
            Err(e) => diag.error(
                "load_commands",
                format!("comando #{i} ({}): {e}", lc_name(cmd)),
            ),
        }
        off += u64::from(size);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(fmt_version(0x000F_0000), "15.0");
        assert_eq!(fmt_version(0x000E_0502), "14.5.2");
        assert_eq!(
            fmt_source_version((1 << 40) | (2 << 30) | (3 << 20)),
            "1.2.3.0.0"
        );
    }

    #[test]
    fn prot() {
        assert_eq!(Segment::prot_string(5), "r-x");
        assert_eq!(Segment::prot_string(3), "rw-");
    }
}
