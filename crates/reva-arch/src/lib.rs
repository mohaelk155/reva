//! # reva-arch
//!
//! Decodificación de instrucciones. Dos capas separadas a propósito:
//!
//! * [`arm64::decode`]: **semántica propia** extraída directamente de los bits:
//!   flujo de control (saltos, llamadas, retornos, PAC), cálculo de direcciones
//!   (ADR/ADRP/ADD/LDR) y registros escritos. Es lo que usa el análisis, y no
//!   depende del formato de texto de ningún desensamblador.
//! * [`arm64::render`]: texto legible (mnemónico + operandos) vía `yaxpeax-arm`,
//!   con los saltos relativos convertidos a direcciones absolutas.
//!
//! Capstone se usa solo en tests como verificación cruzada.

pub mod arm64;
pub mod x86;
