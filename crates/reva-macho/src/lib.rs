//! # reva-macho
//!
//! Parser Mach-O de Reva. Robusto ante binarios corruptos u ofuscados:
//! nunca entra en pánico, nunca indexa sin comprobar, y registra todo lo
//! raro en [`reva_core::Diagnostics`] en vez de abortar.
//!
//! ```no_run
//! use reva_macho::{MachFile, objc::parse_objc};
//! let data = std::fs::read("Sample.dylib").unwrap_or_default();
//! if let Ok(file) = MachFile::open(&data) {
//!     if let Ok(img) = file.image(None) {
//!         let objc = parse_objc(&img);
//!         for c in &objc.classes {
//!             println!("{} ({} métodos)", c.name, c.method_count());
//!         }
//!     }
//! }
//! ```

pub mod commands;
pub mod dyld_info;
pub mod error;
pub mod fat;
pub mod fixups;
pub mod foreign;
pub mod header;
pub mod image;
pub mod objc;
pub mod reader;
pub mod symbols;

pub use error::{MachoError, Result};
pub use image::{Container, FixupStyle, Format, MachFile, MachO, Ptr};
