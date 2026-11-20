//! Capacidades de alto nivel sobre sesiones nativas y artefactos: grafos de
//! llamadas, trazas (rutas, features, valores, acciones de UI), comparación
//! de funciones/binarios/artefactos, desconocidos residuales y proveedores.
// `Value[..]` de serde_json devuelve Null si falta la clave; los índices de
// listados se toman de posiciones encontradas en el mismo vector.
#![allow(clippy::indexing_slicing)]

pub mod compare;
pub mod graph;
pub mod providers;
pub mod unknowns;
pub mod values;

use reva_core::evidence::{Coverage, Limitation, Location, RelationshipCoverage};
use serde_json::Value;

/// Resultado de una operación, listo para convertirse en `Evidence`.
pub struct Outcome {
    pub result: Value,
    pub coverage: Coverage,
    pub locations: Vec<Location>,
    pub limitations: Vec<Limitation>,
    pub relationships: RelationshipCoverage,
}
