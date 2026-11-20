//! Errores tipados del parser Mach-O.

use thiserror::Error;

/// Error fatal al abrir un binario. Los problemas recuperables
/// no usan este tipo: van a [`reva_core::Diagnostics`].
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum MachoError {
    #[error("lectura fuera de rango: {what} en offset {offset:#x} (+{len}) con tamaño {size:#x}")]
    OutOfBounds {
        what: &'static str,
        offset: u64,
        len: u64,
        size: u64,
    },

    #[error("magic desconocido {0:#010x}: no es Mach-O ni fat binary")]
    BadMagic(u32),

    #[error("fat binary sin slices")]
    EmptyFat,

    #[error("la arquitectura '{0}' no está en el fat binary (disponibles: {1})")]
    ArchNotFound(String, String),

    #[error("estructura inválida en {area}: {msg}")]
    Malformed { area: &'static str, msg: String },
}

pub type Result<T> = std::result::Result<T, MachoError>;

impl MachoError {
    pub(crate) fn malformed(area: &'static str, msg: impl Into<String>) -> Self {
        MachoError::Malformed {
            area,
            msg: msg.into(),
        }
    }
}
