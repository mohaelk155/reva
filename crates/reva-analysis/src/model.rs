//! Tipos de resultado del análisis (serializables para GUI / exportadores).

use reva_core::Va;
use serde::Serialize;

/// De dónde salió una función.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FuncSource {
    Entry,
    Symbol,
    Export,
    ObjcImp,
    FunctionStarts,
    InitFunc,
    Call,
    TailCall,
    DataPointer,
    Prologue,
}

/// Cómo termina un bloque básico.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockEnd {
    Fallthrough,
    Jump,
    CondJump,
    Return,
    TailCall,
    IndirectJump,
    JumpTable,
    NoReturnCall,
    Trap,
    /// Se salió del código válido (bytes no decodificables / fin de sección).
    Invalid,
}

#[derive(Debug, Clone, Serialize)]
pub struct Block {
    pub start: Va,
    /// Exclusivo.
    pub end: Va,
    pub succs: Vec<Va>,
    pub kind: BlockEnd,
}

#[derive(Debug, Clone, Serialize)]
pub struct JumpTable {
    /// Dirección del `br`.
    pub branch: Va,
    pub table: Va,
    pub entry_size: u8,
    pub targets: Vec<Va>,
    /// El número de entradas salió de un `cmp` + `b.hi/b.hs` (si no, es heurístico).
    pub bounded: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Function {
    pub start: Va,
    /// Fin exclusivo (máx. de los bloques).
    pub end: Va,
    pub name: String,
    pub source: FuncSource,
    pub blocks: Vec<Block>,
    pub insn_count: usize,
    pub noreturn: bool,
    /// Thunk: la función es solo `b destino` (resuelto hasta el final de la cadena).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thunk_to: Option<Va>,
    /// Funciones llamadas (directas, resueltas o vía objc_msgSend resuelto).
    pub callees: Vec<Va>,
    pub jump_tables: Vec<JumpTable>,
    /// `-[Clase selector]` si es un IMP ObjC.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub objc_method: Option<String>,
}

impl Function {
    pub fn size(&self) -> u64 {
        self.end.saturating_sub(self.start)
    }

    pub fn is_leaf(&self) -> bool {
        self.callees.is_empty()
    }

    pub fn contains(&self, va: Va) -> bool {
        self.blocks.iter().any(|b| va >= b.start && va < b.end)
    }
}

/// Tipo de stub de importación.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StubKind {
    /// `__stubs` / `__auth_stubs`: salto a un símbolo importado.
    Import,
    /// `__objc_stubs`: `objc_msgSend$selector`.
    ObjcSelector,
}

#[derive(Debug, Clone, Serialize)]
pub struct Stub {
    pub address: Va,
    pub size: u64,
    pub kind: StubKind,
    /// Símbolo importado (`_printf`) o `_objc_msgSend$sel`.
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selector: Option<String>,
    /// Entrada de la GOT que usa.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub got: Option<Va>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum XrefKind {
    Call,
    TailCall,
    Jump,
    CondJump,
    JumpTable,
    /// Llamada `objc_msgSend` resuelta a su IMP.
    ObjcMsgSend,
    /// Lectura de datos (`ldr`).
    Read,
    /// Escritura (`str`).
    Write,
    /// Dirección tomada (`adrp+add`, `adr`).
    AddrOf,
    /// Puntero en una sección de datos.
    DataPtr,
}

impl XrefKind {
    pub fn is_code(self) -> bool {
        matches!(
            self,
            XrefKind::Call
                | XrefKind::TailCall
                | XrefKind::Jump
                | XrefKind::CondJump
                | XrefKind::JumpTable
                | XrefKind::ObjcMsgSend
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub struct Xref {
    pub from: Va,
    pub to: Va,
    pub kind: XrefKind,
}

/// Receptor de un `objc_msgSend`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "class", rename_all = "snake_case")]
pub enum Receiver {
    /// `self` del método actual (clase conocida).
    SelfInstance(String),
    SelfClass(String),
    /// `[super …]`
    Super(String),
    /// Objeto clase (`[NSObject alloc]`).
    Class(String),
    /// Instancia de una clase conocida (`[[X alloc] init]`).
    Instance(String),
    Unknown,
}

/// Una llamada `objc_msgSend` resuelta.
#[derive(Debug, Clone, Serialize)]
pub struct MsgSend {
    pub call: Va,
    pub selector: String,
    pub receiver: Receiver,
    /// Etiqueta legible: `-[Clase sel]`, `+[NSObject alloc]`, `-[? sel]`.
    pub label: String,
    /// IMP local, si se pudo resolver.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imp: Option<Va>,
    /// Resuelto por ser el único implementador del selector (receptor desconocido).
    pub by_unique_impl: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StringKind {
    CString,
    CFString,
    Utf16,
    ObjcMethName,
    ObjcClassName,
    ObjcMethType,
    /// Encontrada por heurística en una sección de datos.
    Data,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StringCategory {
    Url,
    Domain,
    Path,
    Format,
    Base64,
    HighEntropy,
    Selector,
    ClassName,
    TypeEncoding,
    Error,
    Text,
}

impl StringCategory {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "url" => Self::Url,
            "domain" => Self::Domain,
            "path" => Self::Path,
            "format" => Self::Format,
            "base64" => Self::Base64,
            "entropy" | "high_entropy" => Self::HighEntropy,
            "selector" => Self::Selector,
            "class" | "class_name" => Self::ClassName,
            "type" | "type_encoding" => Self::TypeEncoding,
            "error" => Self::Error,
            "text" => Self::Text,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct StringItem {
    pub address: Va,
    pub value: String,
    pub kind: StringKind,
    pub category: StringCategory,
    pub section: String,
    /// Para CFStrings: dirección de los bytes del string.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_address: Option<Va>,
    /// Entropía de Shannon (bits/carácter).
    pub entropy: f32,
}

/// Cobertura del análisis sobre las secciones de código.
#[derive(Debug, Clone, Serialize, Default)]
pub struct Coverage {
    pub code_bytes: u64,
    pub analyzed_bytes: u64,
    /// Bytes de relleno reconocido (nop/udf/0) entre funciones.
    pub padding_bytes: u64,
    /// Huecos no analizados `(inicio, tamaño)`.
    pub holes: Vec<(Va, u64)>,
}

impl Coverage {
    pub fn percent(&self) -> f64 {
        if self.code_bytes == 0 {
            return 100.0;
        }
        (self.analyzed_bytes + self.padding_bytes) as f64 * 100.0 / self.code_bytes as f64
    }
}
