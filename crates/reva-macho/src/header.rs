//! Cabecera Mach-O (`mach_header` / `mach_header_64`) y tipos de CPU.

use crate::error::{MachoError, Result};
use crate::reader::Bytes;
use reva_core::Arch;
use serde::Serialize;

pub const MH_MAGIC: u32 = 0xfeed_face;
pub const MH_CIGAM: u32 = 0xcefa_edfe;
pub const MH_MAGIC_64: u32 = 0xfeed_facf;
pub const MH_CIGAM_64: u32 = 0xcffa_edfe;

pub const CPU_ARCH_ABI64: u32 = 0x0100_0000;
pub const CPU_ARCH_ABI64_32: u32 = 0x0200_0000;
pub const CPU_TYPE_X86: u32 = 7;
pub const CPU_TYPE_X86_64: u32 = CPU_TYPE_X86 | CPU_ARCH_ABI64;
pub const CPU_TYPE_ARM: u32 = 12;
pub const CPU_TYPE_ARM64: u32 = CPU_TYPE_ARM | CPU_ARCH_ABI64;
pub const CPU_TYPE_ARM64_32: u32 = CPU_TYPE_ARM | CPU_ARCH_ABI64_32;

pub const CPU_SUBTYPE_MASK: u32 = 0xff00_0000;
pub const CPU_SUBTYPE_ARM64E: u32 = 2;
pub const CPU_SUBTYPE_ARM_V7: u32 = 9;
pub const CPU_SUBTYPE_ARM_V7S: u32 = 11;
/// Bit de ABI de punteros autenticados versionada (arm64e).
pub const CPU_SUBTYPE_PTRAUTH_ABI: u32 = 0x8000_0000;

/// Traduce `cputype`/`cpusubtype` a [`Arch`].
pub fn arch_from_cpu(cputype: u32, cpusubtype: u32) -> Arch {
    let sub = cpusubtype & !CPU_SUBTYPE_MASK;
    match cputype {
        CPU_TYPE_ARM64 if sub == CPU_SUBTYPE_ARM64E => Arch::Arm64e,
        CPU_TYPE_ARM64 => Arch::Arm64,
        CPU_TYPE_ARM64_32 => Arch::Arm64_32,
        CPU_TYPE_ARM if sub == CPU_SUBTYPE_ARM_V7S => Arch::Armv7s,
        CPU_TYPE_ARM => Arch::Armv7,
        CPU_TYPE_X86_64 => Arch::X86_64,
        CPU_TYPE_X86 => Arch::X86,
        _ => Arch::Unknown,
    }
}

/// Tipo de fichero Mach-O (`filetype`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileType {
    Object,
    Execute,
    FvmLib,
    Core,
    Preload,
    Dylib,
    Dylinker,
    Bundle,
    DylibStub,
    Dsym,
    KextBundle,
    FileSet,
    GpuExecute,
    GpuDylib,
    Unknown(u32),
}

impl FileType {
    pub fn from_raw(v: u32) -> Self {
        match v {
            1 => Self::Object,
            2 => Self::Execute,
            3 => Self::FvmLib,
            4 => Self::Core,
            5 => Self::Preload,
            6 => Self::Dylib,
            7 => Self::Dylinker,
            8 => Self::Bundle,
            9 => Self::DylibStub,
            10 => Self::Dsym,
            11 => Self::KextBundle,
            12 => Self::FileSet,
            13 => Self::GpuExecute,
            14 => Self::GpuDylib,
            o => Self::Unknown(o),
        }
    }

    pub fn name(self) -> String {
        match self {
            Self::Object => "MH_OBJECT".into(),
            Self::Execute => "MH_EXECUTE".into(),
            Self::FvmLib => "MH_FVMLIB".into(),
            Self::Core => "MH_CORE".into(),
            Self::Preload => "MH_PRELOAD".into(),
            Self::Dylib => "MH_DYLIB".into(),
            Self::Dylinker => "MH_DYLINKER".into(),
            Self::Bundle => "MH_BUNDLE".into(),
            Self::DylibStub => "MH_DYLIB_STUB".into(),
            Self::Dsym => "MH_DSYM".into(),
            Self::KextBundle => "MH_KEXT_BUNDLE".into(),
            Self::FileSet => "MH_FILESET".into(),
            Self::GpuExecute => "MH_GPU_EXECUTE".into(),
            Self::GpuDylib => "MH_GPU_DYLIB".into(),
            Self::Unknown(v) => format!("unknown({v:#x})"),
        }
    }
}

/// Flags de cabecera más relevantes para el análisis.
pub const MH_FLAG_NAMES: &[(u32, &str)] = &[
    (0x1, "NOUNDEFS"),
    (0x4, "DYLDLINK"),
    (0x8, "BINDATLOAD"),
    (0x80, "TWOLEVEL"),
    (0x200, "NOMULTIDEFS"),
    (0x8000, "WEAK_DEFINES"),
    (0x10000, "BINDS_TO_WEAK"),
    (0x20000, "ALLOW_STACK_EXECUTION"),
    (0x200000, "PIE"),
    (0x100000, "NO_REEXPORTED_DYLIBS"),
    (0x800000, "HAS_TLV_DESCRIPTORS"),
    (0x1000000, "NO_HEAP_EXECUTION"),
    (0x2000000, "APP_EXTENSION_SAFE"),
    (0x80000000, "DYLIB_IN_CACHE"),
];

/// Cabecera Mach-O normalizada (32 y 64 bits).
#[derive(Debug, Clone, Serialize)]
pub struct MachHeader {
    pub magic: u32,
    pub is_64: bool,
    pub big_endian: bool,
    pub cputype: u32,
    pub cpusubtype: u32,
    pub arch: Arch,
    pub filetype: FileType,
    pub ncmds: u32,
    pub sizeofcmds: u32,
    pub flags: u32,
}

impl MachHeader {
    /// Tamaño en bytes de la cabecera (28 o 32).
    pub fn size(&self) -> u64 {
        if self.is_64 {
            32
        } else {
            28
        }
    }

    /// Nombres de los flags activos.
    pub fn flag_names(&self) -> Vec<&'static str> {
        MH_FLAG_NAMES
            .iter()
            .filter(|(b, _)| self.flags & b != 0)
            .map(|(_, n)| *n)
            .collect()
    }

    /// `true` si el slice usa ABI de punteros autenticados (arm64e).
    pub fn is_ptrauth(&self) -> bool {
        self.arch == Arch::Arm64e
    }

    /// Lee la cabecera al inicio de `data`. El endianness se deduce del magic.
    pub fn parse(data: &[u8]) -> Result<(MachHeader, bool)> {
        let le = Bytes::le(data);
        let magic = le.u32(0, "mach_header.magic")?;
        let (is_64, big_endian) = match magic {
            MH_MAGIC => (false, false),
            MH_MAGIC_64 => (true, false),
            MH_CIGAM => (false, true),
            MH_CIGAM_64 => (true, true),
            other => return Err(MachoError::BadMagic(other)),
        };
        let b = if big_endian {
            Bytes::be(data)
        } else {
            Bytes::le(data)
        };
        let cputype = b.u32(4, "mach_header.cputype")?;
        let cpusubtype = b.u32(8, "mach_header.cpusubtype")?;
        let h = MachHeader {
            magic,
            is_64,
            big_endian,
            cputype,
            cpusubtype,
            arch: arch_from_cpu(cputype, cpusubtype),
            filetype: FileType::from_raw(b.u32(12, "mach_header.filetype")?),
            ncmds: b.u32(16, "mach_header.ncmds")?,
            sizeofcmds: b.u32(20, "mach_header.sizeofcmds")?,
            flags: b.u32(24, "mach_header.flags")?,
        };
        Ok((h, big_endian))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arch_mapping() {
        assert_eq!(arch_from_cpu(CPU_TYPE_ARM64, 0), Arch::Arm64);
        assert_eq!(
            arch_from_cpu(CPU_TYPE_ARM64, 2 | CPU_SUBTYPE_PTRAUTH_ABI),
            Arch::Arm64e
        );
        assert_eq!(arch_from_cpu(CPU_TYPE_X86_64, 3), Arch::X86_64);
        assert_eq!(arch_from_cpu(CPU_TYPE_ARM, 11), Arch::Armv7s);
    }

    #[test]
    fn rejects_bad_magic() {
        assert!(matches!(
            MachHeader::parse(&[0u8; 32]),
            Err(MachoError::BadMagic(0))
        ));
        assert!(MachHeader::parse(&[0xcf, 0xfa]).is_err());
    }
}
