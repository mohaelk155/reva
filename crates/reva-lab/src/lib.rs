//! Laboratorio de Reva: lo que convierte el análisis en resultados
//! comprobables. Parches binarios, verificación de reconstrucciones
//! (ejecución diferencial, oráculos tipo keygen y comparación de código
//! compilado), generación de tweaks Theos/Logos, auditoría de exposición de
//! releases y entornos reproducibles para agentes.
#![allow(clippy::indexing_slicing)] // índices sobre slices ya acotados

pub mod envbuild;
pub mod exposure;
pub mod patch;
pub mod reconstruct;
pub mod theos;
