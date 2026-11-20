//! Modelo de exportación: lo que se vuelca a txt / md / json / html.

use reva_analysis::listing::Line;
use reva_core::Va;
use serde::Serialize;

/// Qué funciones son las raíces de la exportación.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Selection {
    /// Todo el binario.
    All,
    /// Nombre (o `-[Clase sel]`) que empieza por el prefijo, p. ej. `-[AuthGateViewController`.
    Prefix(String),
    /// Nombre que contiene el texto.
    Contains(String),
    /// Todos los métodos de una clase ObjC (incluidas sus categorías, `+` y `-`).
    Class(String),
    /// Funciones que empiezan en `[start, end)`.
    Range { start: Va, end: Va },
    /// Funciones concretas por nombre o dirección.
    Names(Vec<String>),
}

impl Selection {
    pub fn describe(&self) -> String {
        match self {
            Selection::All => "binario completo".into(),
            Selection::Prefix(p) => format!("prefijo \"{p}\""),
            Selection::Contains(p) => format!("contiene \"{p}\""),
            Selection::Class(c) => format!("clase {c}"),
            Selection::Range { start, end } => format!("rango {start:#x}-{end:#x}"),
            Selection::Names(n) => format!("funciones: {}", n.join(", ")),
        }
    }

    /// Fragmento seguro para nombres de fichero.
    pub fn slug(&self) -> String {
        let raw = match self {
            Selection::All => "all".to_string(),
            Selection::Prefix(p) | Selection::Contains(p) | Selection::Class(p) => p.clone(),
            Selection::Range { start, end } => format!("{start:x}-{end:x}"),
            Selection::Names(n) => n.first().cloned().unwrap_or_else(|| "funcs".into()),
        };
        let s: String = raw
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let s = s.trim_matches('_').to_string();
        if s.is_empty() {
            "export".into()
        } else {
            s.chars().take(60).collect()
        }
    }
}

/// Opciones de exportación.
#[derive(Debug, Clone, Serialize)]
pub struct Options {
    pub selection: Selection,
    /// Niveles de dependencias (llamados) a incluir con su desensamblado.
    pub depth: u32,
    /// Tope de funciones exportadas (protección para `--all` en binarios enormes).
    pub max_functions: usize,
    /// Incluir el desensamblado (si no, solo índice + referencias).
    pub disassembly: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            selection: Selection::All,
            depth: 1,
            max_functions: 250_000,
            disassembly: true,
        }
    }
}

/// Metadatos del binario.
#[derive(Debug, Clone, Serialize)]
pub struct BinaryInfo {
    pub file: String,
    pub arch: String,
    pub filetype: String,
    pub uuid: Option<String>,
    pub platform: Option<String>,
    pub install_name: Option<String>,
    pub functions_total: usize,
    pub coverage_percent: f64,
}

/// Referencia a otra función (llamante o llamada).
#[derive(Debug, Clone, Serialize)]
pub struct FuncRef {
    pub address: Va,
    pub name: String,
    /// Desde dónde (para llamantes: instrucción concreta).
    pub site: Va,
    pub kind: String,
    /// La función destino está incluida en la exportación (enlazable).
    pub included: bool,
    /// Es un import (stub) y no una función local.
    pub external: bool,
}

/// String usada por una función.
#[derive(Debug, Clone, Serialize)]
pub struct StrUse {
    pub address: Va,
    pub value: String,
    pub category: String,
    pub kind: String,
    /// Instrucciones que la usan.
    pub sites: Vec<Va>,
}

/// Dato referenciado (no string) con su valor resuelto.
#[derive(Debug, Clone, Serialize)]
pub struct DataUse {
    pub address: Va,
    pub name: String,
    pub section: String,
    /// `sel "foo:"`, `class NSObject`, `&_printf`, bytes hex…
    pub value: String,
    pub access: String,
    pub sites: Vec<Va>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MsgUse {
    pub site: Va,
    pub label: String,
    pub imp: Option<Va>,
    pub unique: bool,
}

/// Una función exportada.
#[derive(Debug, Clone, Serialize)]
pub struct ExportFunction {
    pub address: Va,
    pub end: Va,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub objc_method: Option<String>,
    /// 0 = raíz; n = dependencia de nivel n.
    pub depth: u32,
    /// Función que la trajo (para dependencias).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub via: Option<Va>,
    pub size: u64,
    pub insn_count: usize,
    pub blocks: usize,
    pub source: String,
    pub flags: Vec<String>,
    pub callers: Vec<FuncRef>,
    pub callees: Vec<FuncRef>,
    pub strings: Vec<StrUse>,
    pub data: Vec<DataUse>,
    pub msgsends: Vec<MsgUse>,
    pub ivars: Vec<(Va, String)>,
    pub lines: Vec<Line>,
}

/// Uso global de un import.
#[derive(Debug, Clone, Serialize)]
pub struct ImportUse {
    pub name: String,
    pub stub: Va,
    /// Funciones exportadas que lo usan.
    pub users: Vec<Va>,
}

/// Documento completo.
#[derive(Debug, Clone, Serialize)]
pub struct ExportDoc {
    pub tool: String,
    pub binary: BinaryInfo,
    pub selection: Selection,
    pub depth: u32,
    pub roots: Vec<Va>,
    pub truncated: bool,
    pub functions: Vec<ExportFunction>,
    /// Todas las strings usadas por las funciones exportadas (únicas).
    pub strings: Vec<StrUse>,
    pub imports: Vec<ImportUse>,
    /// Selectores enviados (únicos).
    pub selectors: Vec<String>,
    /// Clases referenciadas (classrefs + receptores conocidos).
    pub classes: Vec<String>,
    /// Aristas del grafo de llamadas entre funciones exportadas.
    pub edges: Vec<(Va, Va)>,
}

impl ExportDoc {
    /// Índice para búsquedas O(1)/O(log n) al renderizar.
    pub fn index(&self) -> DocIndex<'_> {
        let mut ranges: Vec<(Va, Va, usize)> = self
            .functions
            .iter()
            .enumerate()
            .map(|(i, f)| (f.address, f.end, i))
            .collect();
        ranges.sort_unstable();
        DocIndex {
            doc: self,
            by_addr: self
                .functions
                .iter()
                .enumerate()
                .map(|(i, f)| (f.address, i))
                .collect(),
            ranges,
        }
    }
}

/// Índice de un [`ExportDoc`].
pub struct DocIndex<'d> {
    pub doc: &'d ExportDoc,
    by_addr: std::collections::HashMap<Va, usize>,
    ranges: Vec<(Va, Va, usize)>,
}

impl<'d> DocIndex<'d> {
    pub fn function(&self, va: Va) -> Option<&'d ExportFunction> {
        self.by_addr
            .get(&va)
            .and_then(|&i| self.doc.functions.get(i))
    }

    /// Función exportada que contiene `va`.
    pub fn containing(&self, va: Va) -> Option<&'d ExportFunction> {
        let i = self.ranges.partition_point(|r| r.0 <= va);
        let &(s, e, idx) = self.ranges.get(i.checked_sub(1)?)?;
        if va >= s && va < e {
            self.doc.functions.get(idx)
        } else {
            None
        }
    }

    pub fn name_of(&self, va: Va) -> String {
        self.function(va)
            .map(|f| f.name.clone())
            .unwrap_or_else(|| format!("{va:#x}"))
    }
}
