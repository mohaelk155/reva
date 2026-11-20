//! Tipos comunes de Reva, compartidos por todos los parsers (Mach-O, ELF, PE)
//! y por las capas superiores (análisis, exportación, GUI).
//!
//! Regla de diseño: un parser **nunca** aborta por datos raros del binario.
//! Lo que no puede interpretar lo registra como [`Diagnostic`] y sigue,
//! para que un binario ofuscado o corrupto se pueda analizar igualmente.

pub mod evidence;
pub mod i18n;

use serde::Serialize;
use std::fmt;

/// Dirección virtual (VM address) dentro de la imagen, sin slide.
pub type Va = u64;

/// Arquitectura de CPU de una imagen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Arch {
    Arm64,
    Arm64e,
    Arm64_32,
    Armv7,
    Armv7s,
    X86,
    X86_64,
    Unknown,
}

impl Arch {
    /// Nombre corto estilo `lipo` (`arm64`, `arm64e`, `x86_64`...).
    pub fn name(self) -> &'static str {
        match self {
            Arch::Arm64 => "arm64",
            Arch::Arm64e => "arm64e",
            Arch::Arm64_32 => "arm64_32",
            Arch::Armv7 => "armv7",
            Arch::Armv7s => "armv7s",
            Arch::X86 => "i386",
            Arch::X86_64 => "x86_64",
            Arch::Unknown => "unknown",
        }
    }

    /// Interpreta un nombre de arquitectura escrito por el usuario.
    pub fn parse(s: &str) -> Option<Arch> {
        Some(match s.to_ascii_lowercase().as_str() {
            "arm64" | "aarch64" => Arch::Arm64,
            "arm64e" => Arch::Arm64e,
            "arm64_32" => Arch::Arm64_32,
            "armv7" => Arch::Armv7,
            "armv7s" => Arch::Armv7s,
            "i386" | "x86" => Arch::X86,
            "x86_64" | "amd64" => Arch::X86_64,
            _ => return None,
        })
    }

    /// `true` para arquitecturas de 64 bits.
    pub fn is_64(self) -> bool {
        matches!(self, Arch::Arm64 | Arch::Arm64e | Arch::X86_64)
    }
}

impl fmt::Display for Arch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Gravedad de un diagnóstico del parser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// Información útil (p. ej. "binario cifrado").
    Info,
    /// Algo inesperado pero recuperable (p. ej. puntero fuera de rango).
    Warning,
    /// Una estructura entera no se pudo leer; el resto del análisis sigue.
    Error,
}

/// Algo que el parser notó mientras leía el binario.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Diagnostic {
    pub severity: Severity,
    /// Área afectada: `"load_commands"`, `"fixups"`, `"objc"`...
    pub area: &'static str,
    pub message: String,
    /// Dirección relacionada, si la hay.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<Va>,
}

impl Diagnostic {
    pub fn new(severity: Severity, area: &'static str, message: impl Into<String>) -> Self {
        Self {
            severity,
            area,
            message: message.into(),
            address: None,
        }
    }

    pub fn at(mut self, address: Va) -> Self {
        self.address = Some(address);
        self
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sev = match self.severity {
            Severity::Info => "info",
            Severity::Warning => "warn",
            Severity::Error => "error",
        };
        match self.address {
            Some(a) => write!(f, "[{sev}] {}: {} @ {a:#x}", self.area, self.message),
            None => write!(f, "[{sev}] {}: {}", self.area, self.message),
        }
    }
}

/// Colector de diagnósticos con un tope para no inundar memoria
/// con binarios hostiles que generan millones de avisos.
#[derive(Debug, Default, Clone, Serialize)]
pub struct Diagnostics {
    pub items: Vec<Diagnostic>,
    /// Diagnósticos descartados por superar el tope.
    pub dropped: usize,
}

impl Diagnostics {
    /// Tope de diagnósticos almacenados.
    pub const LIMIT: usize = 2_000;

    pub fn push(&mut self, d: Diagnostic) {
        if self.items.len() < Self::LIMIT {
            self.items.push(d);
        } else {
            self.dropped += 1;
        }
    }

    pub fn info(&mut self, area: &'static str, msg: impl Into<String>) {
        self.push(Diagnostic::new(Severity::Info, area, msg));
    }

    pub fn warn(&mut self, area: &'static str, msg: impl Into<String>) {
        self.push(Diagnostic::new(Severity::Warning, area, msg));
    }

    pub fn warn_at(&mut self, area: &'static str, address: Va, msg: impl Into<String>) {
        self.push(Diagnostic::new(Severity::Warning, area, msg).at(address));
    }

    pub fn error(&mut self, area: &'static str, msg: impl Into<String>) {
        self.push(Diagnostic::new(Severity::Error, area, msg));
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn len(&self) -> usize {
        self.items.len() + self.dropped
    }

    pub fn extend(&mut self, other: Diagnostics) {
        for d in other.items {
            self.push(d);
        }
        self.dropped += other.dropped;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arch_roundtrip() {
        for a in [Arch::Arm64, Arch::Arm64e, Arch::X86_64, Arch::Armv7] {
            assert_eq!(Arch::parse(a.name()), Some(a));
        }
        assert_eq!(Arch::parse("aarch64"), Some(Arch::Arm64));
        assert_eq!(Arch::parse("mips"), None);
    }

    #[test]
    fn diagnostics_are_capped() {
        let mut d = Diagnostics::default();
        for i in 0..(Diagnostics::LIMIT + 10) {
            d.warn("test", format!("{i}"));
        }
        assert_eq!(d.items.len(), Diagnostics::LIMIT);
        assert_eq!(d.dropped, 10);
        assert_eq!(d.len(), Diagnostics::LIMIT + 10);
    }
}
