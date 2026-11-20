//! # reva-export
//!
//! Exportación "todo en uno" de un análisis: funciones raíz elegidas por
//! prefijo, clase, rango o nombre, más sus dependencias hasta N niveles, con
//! desensamblado anotado, strings, selectores, imports, datos con su valor
//! resuelto, llamantes/llamados y grafo de llamadas.
//!
//! Formatos: txt (estilo IDA), Markdown (con grafo mermaid), JSON y HTML
//! navegable (índice filtrable, enlaces entre funciones e instrucciones).

pub mod build;
pub mod model;
pub mod render;

pub use build::{build, select_roots};
pub use model::{ExportDoc, Options, Selection};
pub use render::{render, Format};
