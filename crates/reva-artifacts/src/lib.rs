//! Inventario estático de artefactos que no son "solo código nativo".
//!
//! Cada formato expone `inspect(&Input) -> Result<Report, String>`. Todo es
//! estático y sin herramientas externas; lo que no se puede determinar se
//! declara en `limitations` y la cobertura va en `coverage`.

// Los parsers indexan buffers ya acotados; la robustez frente a entradas
// truncadas o corruptas se comprueba en tests/robustness.rs (sin pánicos).
#![allow(clippy::indexing_slicing)]

pub mod util;

pub mod apksig;
pub mod axml;
pub mod beam;
pub mod core;
pub mod dos;
pub mod jeb;
pub mod deno;
pub mod der;
pub mod dwarf;
pub mod elfdeps;
pub mod elfnotes;
pub mod evm;
pub mod flutter;
pub mod godot;
pub mod golang;
pub mod gpu;
pub mod hardening;
pub mod il2cpp;
pub mod ips;
pub mod kmod;
pub mod lnk;
pub mod model;
pub mod nuget;
pub mod pecert;
pub mod peimports;
pub mod pyinstaller;
pub mod rustbin;
pub mod sqlite;
pub mod wasm;

use reva_core::evidence::{Coverage, Limitation, Location};
use serde::Serialize;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Artefacto a inspeccionar.
pub struct Input {
    pub name: String,
    pub path: Option<PathBuf>,
    pub bytes: Vec<u8>,
}

impl Input {
    pub fn from_path(p: &Path) -> Result<Input, String> {
        let bytes = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
        Ok(Input {
            name: p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path: Some(p.to_path_buf()),
            bytes,
        })
    }
    pub fn from_bytes(name: &str, bytes: Vec<u8>) -> Input {
        Input {
            name: name.into(),
            path: None,
            bytes,
        }
    }
    pub fn ext(&self) -> String {
        self.name
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default()
    }
}

/// Resultado de una inspección.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub kind: String,
    /// Resumen legible de una línea.
    pub summary: String,
    pub data: Value,
    pub locations: Vec<Location>,
    pub limitations: Vec<Limitation>,
    pub coverage: Coverage,
}

impl Report {
    pub fn new(kind: &str, summary: impl Into<String>, data: Value) -> Self {
        Report {
            kind: kind.into(),
            summary: summary.into(),
            data,
            locations: vec![],
            limitations: vec![],
            coverage: Coverage::complete(1),
        }
    }
    pub fn limit(mut self, code: &str, msg: impl Into<String>) -> Self {
        self.limitations.push(Limitation::new(code, msg));
        self
    }
    pub fn loc(mut self, l: Location) -> Self {
        self.locations.push(l);
        self
    }
    pub fn cov(mut self, c: Coverage) -> Self {
        self.coverage = c;
        self
    }
}

/// Un formato soportado.
pub struct Kind {
    pub id: &'static str,
    pub title: &'static str,
    pub inspect: fn(&Input) -> Result<Report, String>,
    /// ¿Parece de este formato? (barato; el más específico gana)
    pub sniff: fn(&Input) -> bool,
}

/// Todos los formatos, del más específico al más genérico.
pub fn kinds() -> Vec<Kind> {
    vec![
        Kind {
            id: "linux_core",
            title: "Linux core dump (ELF ET_CORE: signal, threads, registers, mappings)",
            inspect: core::inspect_core,
            sniff: core::sniff_core,
        },
        Kind {
            id: "apport_crash",
            title: "Ubuntu apport crash report (.crash)",
            inspect: core::inspect_apport,
            sniff: core::sniff_apport,
        },
        Kind {
            id: "dos_mz",
            title: "DOS 16-bit executable (MZ/NE/.COM, 8086 entry disassembly)",
            inspect: dos::inspect,
            sniff: dos::sniff,
        },
        Kind {
            id: "jeb_project",
            title: "JEB project (.jdb2)",
            inspect: jeb::inspect,
            sniff: jeb::sniff,
        },
        Kind {
            id: "flutter_apk",
            title: "Flutter APK (Dart snapshot, engine)",
            inspect: flutter::inspect,
            sniff: flutter::sniff,
        },
        Kind {
            id: "android_resources",
            title: "Android resources (manifest, strings, locales)",
            inspect: axml::inspect,
            sniff: axml::sniff,
        },
        Kind {
            id: "apk_signature",
            title: "APK signatures (v1/v2/v3/v3.1)",
            inspect: apksig::inspect,
            sniff: apksig::sniff,
        },
        Kind {
            id: "nuget",
            title: "NuGet package (.nupkg)",
            inspect: nuget::inspect,
            sniff: nuget::sniff,
        },
        Kind {
            id: "gguf",
            title: "GGUF model",
            inspect: model::inspect_gguf,
            sniff: model::sniff_gguf,
        },
        Kind {
            id: "safetensors",
            title: "safetensors model",
            inspect: model::inspect_safetensors,
            sniff: model::sniff_safetensors,
        },
        Kind {
            id: "il2cpp_metadata",
            title: "Unity IL2CPP global-metadata.dat",
            inspect: il2cpp::inspect,
            sniff: il2cpp::sniff,
        },
        Kind {
            id: "godot_pck",
            title: "Godot PCK",
            inspect: godot::inspect,
            sniff: godot::sniff,
        },
        Kind {
            id: "lnk",
            title: "Windows shortcut (.lnk)",
            inspect: lnk::inspect,
            sniff: lnk::sniff,
        },
        Kind {
            id: "ips_crash",
            title: "Apple IPS crash report",
            inspect: ips::inspect,
            sniff: ips::sniff,
        },
        Kind {
            id: "beam",
            title: "Erlang BEAM",
            inspect: beam::inspect,
            sniff: beam::sniff,
        },
        Kind {
            id: "wasm",
            title: "WebAssembly module",
            inspect: wasm::inspect,
            sniff: wasm::sniff,
        },
        Kind {
            id: "sqlite",
            title: "SQLite database",
            inspect: sqlite::inspect,
            sniff: sqlite::sniff,
        },
        Kind {
            id: "evm",
            title: "EVM bytecode",
            inspect: evm::inspect,
            sniff: evm::sniff,
        },
        Kind {
            id: "pyinstaller",
            title: "PyInstaller CArchive",
            inspect: pyinstaller::inspect,
            sniff: pyinstaller::sniff,
        },
        Kind {
            id: "deno",
            title: "Deno compile binary",
            inspect: deno::inspect,
            sniff: deno::sniff,
        },
        Kind {
            id: "gpu",
            title: "GPU code object (CUDA / HIP)",
            inspect: gpu::inspect,
            sniff: gpu::sniff,
        },
        Kind {
            id: "kernel_module",
            title: "Linux kernel module (.ko)",
            inspect: kmod::inspect,
            sniff: kmod::sniff,
        },
        Kind {
            id: "go_binary",
            title: "Go binary (buildinfo)",
            inspect: golang::inspect,
            sniff: golang::sniff,
        },
        Kind {
            id: "rust_binary",
            title: "Rust binary (cargo-auditable)",
            inspect: rustbin::inspect,
            sniff: rustbin::sniff,
        },
        Kind {
            id: "pe_certificates",
            title: "PE Authenticode certificates",
            inspect: pecert::inspect,
            sniff: pecert::sniff,
        },
        Kind {
            id: "pe_imports",
            title: "PE imports + imphash",
            inspect: peimports::inspect,
            sniff: peimports::sniff,
        },
        Kind {
            id: "dwarf_units",
            title: "DWARF compile units",
            inspect: dwarf::inspect,
            sniff: dwarf::sniff,
        },
        Kind {
            id: "elf_dependencies",
            title: "ELF dependencies",
            inspect: elfdeps::inspect,
            sniff: elfdeps::sniff,
        },
        Kind {
            id: "elf_notes",
            title: "ELF notes",
            inspect: elfnotes::inspect,
            sniff: elfnotes::sniff,
        },
        Kind {
            id: "binary_hardening",
            title: "Binary hardening (ELF/PE/Mach-O)",
            inspect: hardening::inspect,
            sniff: hardening::sniff,
        },
    ]
}

/// Formato detectado (el más específico).
pub fn detect(inp: &Input) -> Option<&'static str> {
    kinds().into_iter().find(|k| (k.sniff)(inp)).map(|k| k.id)
}

/// Inspecciona con el formato pedido o el detectado.
pub fn inspect(inp: &Input, kind: Option<&str>) -> Result<Report, String> {
    let ks = kinds();
    let k = match kind {
        Some(id) => ks.iter().find(|k| k.id == id).ok_or_else(|| {
            format!(
                "formato desconocido: {id} (disponibles: {})",
                ks.iter().map(|k| k.id).collect::<Vec<_>>().join(", ")
            )
        })?,
        None => ks
            .iter()
            .find(|k| (k.sniff)(inp))
            .ok_or("formato no reconocido")?,
    };
    (k.inspect)(inp)
}

/// ¿Es un ejecutable nativo (ELF/PE/Mach-O)?
pub fn is_native(b: &[u8]) -> bool {
    let elf_core = b.starts_with(b"\x7fELF") && b.get(0x10..0x12) == Some(&[4, 0]);
    let pe = b.starts_with(b"MZ")
        && b.get(0x3c..0x40)
            .and_then(|x| x.try_into().ok())
            .map(u32::from_le_bytes)
            .and_then(|o| b.get(o as usize..o as usize + 4))
            == Some(b"PE\0\0");
    (b.starts_with(b"\x7fELF") && !elf_core)
        || pe
        || matches!(
            b.get(..4),
            Some([0xcf, 0xfa, 0xed, 0xfe] | [0xce, 0xfa, 0xed, 0xfe] | [0xca, 0xfe, 0xba, 0xbe])
        )
}
