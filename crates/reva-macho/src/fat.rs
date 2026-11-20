//! Fat / universal binaries (`fat_header` + `fat_arch` / `fat_arch_64`).

use crate::error::{MachoError, Result};
use crate::header::arch_from_cpu;
use crate::reader::Bytes;
use reva_core::Arch;
use serde::Serialize;

pub const FAT_MAGIC: u32 = 0xcafe_babe;
pub const FAT_MAGIC_64: u32 = 0xcafe_babf;

/// Máximo razonable de slices. `0xcafebabe` también es el magic de los
/// `.class` de Java, cuyo segundo campo (versión) suele ser > 40.
const MAX_FAT_ARCHS: u32 = 32;

/// Una arquitectura dentro de un fat binary.
#[derive(Debug, Clone, Serialize)]
pub struct FatSlice {
    pub arch: Arch,
    pub cputype: u32,
    pub cpusubtype: u32,
    pub offset: u64,
    pub size: u64,
    pub align: u32,
}

/// ¿Parece un fat binary? (sin confundirlo con un `.class` de Java)
pub fn is_fat(data: &[u8]) -> bool {
    let b = Bytes::be(data);
    match (b.u32(0, "fat.magic"), b.u32(4, "fat.nfat_arch")) {
        (Ok(FAT_MAGIC | FAT_MAGIC_64), Ok(n)) => n > 0 && n <= MAX_FAT_ARCHS,
        _ => false,
    }
}

/// Lee la tabla de slices. Comprueba que cada slice cabe en el fichero.
pub fn parse_fat(data: &[u8]) -> Result<Vec<FatSlice>> {
    let b = Bytes::be(data);
    let magic = b.u32(0, "fat.magic")?;
    let n = b.u32(4, "fat.nfat_arch")?;
    if n == 0 {
        return Err(MachoError::EmptyFat);
    }
    if n > MAX_FAT_ARCHS {
        return Err(MachoError::malformed(
            "fat",
            format!("nfat_arch={n} es demasiado alto"),
        ));
    }
    let is64 = magic == FAT_MAGIC_64;
    let entry = if is64 { 32u64 } else { 20u64 };
    let mut out = Vec::with_capacity(n as usize);
    for i in 0..u64::from(n) {
        let o = 8 + i * entry;
        let cputype = b.u32(o, "fat_arch.cputype")?;
        let cpusubtype = b.u32(o + 4, "fat_arch.cpusubtype")?;
        let (offset, size, align) = if is64 {
            (
                b.u64(o + 8, "fat_arch_64.offset")?,
                b.u64(o + 16, "fat_arch_64.size")?,
                b.u32(o + 24, "fat_arch_64.align")?,
            )
        } else {
            (
                u64::from(b.u32(o + 8, "fat_arch.offset")?),
                u64::from(b.u32(o + 12, "fat_arch.size")?),
                b.u32(o + 16, "fat_arch.align")?,
            )
        };
        // Validación: el slice debe estar entero dentro del fichero.
        b.slice(offset, size, "fat slice")?;
        out.push(FatSlice {
            arch: arch_from_cpu(cputype, cpusubtype),
            cputype,
            cpusubtype,
            offset,
            size,
            align,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_class_is_not_fat() {
        // CAFEBABE 0000 0034 (Java 8)
        let java = [0xca, 0xfe, 0xba, 0xbe, 0x00, 0x00, 0x00, 0x34];
        assert!(!is_fat(&java));
    }

    #[test]
    fn slice_out_of_range_is_rejected() {
        let mut d = vec![0u8; 8 + 20];
        d[..4].copy_from_slice(&FAT_MAGIC.to_be_bytes());
        d[4..8].copy_from_slice(&1u32.to_be_bytes());
        d[16..20].copy_from_slice(&0x1000u32.to_be_bytes()); // offset
        d[20..24].copy_from_slice(&0x1000u32.to_be_bytes()); // size
        assert!(parse_fat(&d).is_err());
    }
}
