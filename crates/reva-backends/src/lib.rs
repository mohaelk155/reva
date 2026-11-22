//! Backends externos de Reva, gestionados: Ghidra, IDA y Hopper en modo
//! headless con scripts de exportación propios; puentes MCP (IDA, JEB,
//! Ghidra MCP u otros); instalación y actualización de herramientas en
//! ~/.reva/tools; `doctor`; y la caja de herramientas opcional (WABT,
//! Binwalk/unblob, capinfos, pwntools). Ninguno es obligatorio: el motor
//! nativo de Reva funciona sin ellos.
#![allow(clippy::indexing_slicing)] // índices sobre slices ya acotados

pub mod doctor;
pub mod exec;
pub mod install;
pub mod mcpclient;
pub mod providers;
pub mod registry;
pub mod toolbox;
pub mod update;
