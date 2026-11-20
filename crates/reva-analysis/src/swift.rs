//! Metadatos Swift 5: tipos nominales (`__swift5_types`), campos
//! (`__swift5_fieldmd`), protocolos (`__swift5_protos`) y conformidades
//! (`__swift5_proto`). Todo con punteros relativos de 32 bits.

use crate::demangle::demangle;
use reva_core::Va;
use reva_macho::MachO;
use serde::Serialize;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SwiftKind {
    Module,
    Extension,
    Anonymous,
    Protocol,
    OpaqueType,
    Class,
    Struct,
    Enum,
    Other,
}

impl SwiftKind {
    fn from_flags(f: u32) -> Self {
        match f & 0x1f {
            0 => SwiftKind::Module,
            1 => SwiftKind::Extension,
            2 => SwiftKind::Anonymous,
            3 => SwiftKind::Protocol,
            4 => SwiftKind::OpaqueType,
            16 => SwiftKind::Class,
            17 => SwiftKind::Struct,
            18 => SwiftKind::Enum,
            _ => SwiftKind::Other,
        }
    }
    pub fn keyword(self) -> &'static str {
        match self {
            SwiftKind::Class => "class",
            SwiftKind::Struct => "struct",
            SwiftKind::Enum => "enum",
            SwiftKind::Protocol => "protocol",
            SwiftKind::Module => "module",
            SwiftKind::Extension => "extension",
            _ => "type",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SwiftField {
    pub name: String,
    /// Tipo legible (`Swift.String`, `Demo.Config?`…).
    pub type_name: String,
    /// Nombre de tipo mangled tal cual.
    pub mangled: String,
    /// `var` (mutable) frente a `let`; en enums: caso indirecto.
    pub is_var: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SwiftMethod {
    pub imp: Va,
    pub kind: &'static str,
    pub is_instance: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SwiftType {
    /// Dirección del descriptor (`…Mn`).
    pub address: Va,
    pub kind: SwiftKind,
    pub name: String,
    /// `Módulo.Padre.Nombre`.
    pub full_name: String,
    pub generic: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub access_function: Option<Va>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub superclass: Option<String>,
    pub fields: Vec<SwiftField>,
    /// Entradas de la vtable (clases).
    pub methods: Vec<SwiftMethod>,
    /// Protocolos a los que conforma.
    pub conformances: Vec<String>,
    /// Enums: casos con payload / sin payload.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enum_cases: Option<(u32, u32)>,
}

impl SwiftType {
    /// Declaración tipo Swift (para el panel de clases y la exportación).
    pub fn declaration(&self) -> String {
        self.declaration_with(|_| None)
    }

    /// Igual que [`declaration`], con nombre para las implementaciones de la vtable.
    pub fn declaration_with(&self, name_of: impl Fn(Va) -> Option<String>) -> String {
        let mut s = format!("{} {}", self.kind.keyword(), self.full_name);
        let mut inh: Vec<String> = Vec::new();
        if let Some(sc) = &self.superclass {
            inh.push(sc.clone());
        }
        inh.extend(self.conformances.iter().cloned());
        if !inh.is_empty() {
            s.push_str(&format!(": {}", inh.join(", ")));
        }
        s.push_str(" {\n");
        for f in &self.fields {
            if self.kind == SwiftKind::Enum {
                if f.mangled.is_empty() {
                    s.push_str(&format!("    case {}\n", f.name));
                } else {
                    s.push_str(&format!(
                        "    {}case {}({})\n",
                        if f.is_var { "indirect " } else { "" },
                        f.name,
                        f.type_name
                    ));
                }
            } else {
                s.push_str(&format!(
                    "    {} {}: {}\n",
                    if f.is_var { "var" } else { "let" },
                    f.name,
                    f.type_name
                ));
            }
        }
        for m in &self.methods {
            match name_of(m.imp) {
                Some(n) => s.push_str(&format!("    // vtable {}: {n}  @ {:#x}\n", m.kind, m.imp)),
                None => s.push_str(&format!("    // vtable {}: {:#x}\n", m.kind, m.imp)),
            }
        }
        s.push('}');
        s
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SwiftProtocol {
    pub address: Va,
    pub name: String,
    pub full_name: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SwiftMetadata {
    pub types: Vec<SwiftType>,
    pub protocols: Vec<SwiftProtocol>,
    /// `(tipo, protocolo, witness table)`.
    pub conformances: Vec<(String, String, Option<Va>)>,
}

impl SwiftMetadata {
    pub fn is_empty(&self) -> bool {
        self.types.is_empty() && self.protocols.is_empty()
    }
}

struct Rd<'i, 'a> {
    img: &'i MachO<'a>,
    /// Descriptor → nombre completo (memo).
    names: HashMap<Va, String>,
}

impl Rd<'_, '_> {
    fn rel(&self, at: Va) -> Option<Va> {
        let off = self.img.read_i32(at)?;
        if off == 0 {
            return None;
        }
        Some(at.wrapping_add(off as i64 as u64))
    }
    /// Puntero relativo "indirectable": bit 0 = a través de un puntero (GOT).
    fn rel_ind(&self, at: Va) -> Option<Va> {
        let off = self.img.read_i32(at)?;
        if off == 0 {
            return None;
        }
        let t = at.wrapping_add((off & !1) as i64 as u64);
        if off & 1 != 0 {
            self.img.ptr(t).addr()
        } else {
            Some(t)
        }
    }
    fn str_at(&self, at: Va) -> Option<String> {
        self.img.cstring(self.rel(at)?, 512)
    }
    fn ctx_name(&mut self, d: Va, depth: u32) -> String {
        if let Some(n) = self.names.get(&d) {
            return n.clone();
        }
        let flags = self.img.read_u32(d).unwrap_or(0);
        let kind = SwiftKind::from_flags(flags);
        let own = match kind {
            SwiftKind::Module
            | SwiftKind::Protocol
            | SwiftKind::Class
            | SwiftKind::Struct
            | SwiftKind::Enum => self.str_at(d + 8).unwrap_or_default(),
            SwiftKind::Extension => "(extension)".into(),
            _ => String::new(),
        };
        let parent = if depth < 8 { self.rel_ind(d + 4) } else { None };
        let full = match parent {
            Some(p) => {
                let pn = self.ctx_name(p, depth + 1);
                if pn.is_empty() {
                    own
                } else if own.is_empty() {
                    pn
                } else {
                    format!("{pn}.{own}")
                }
            }
            None => own,
        };
        self.names.insert(d, full.clone());
        full
    }

    /// Nombre de tipo mangled (puede llevar referencias simbólicas `\x01`/`\x02`).
    fn type_name(&mut self, at: Va) -> (String, String) {
        let Some(p) = self.rel(at) else {
            return (String::new(), String::new());
        };
        let Some(raw) = self.img.read_bytes(p, self.img.readable_len(p, 256)) else {
            return (String::new(), String::new());
        };
        let mut mangled = String::new();
        let mut i = 0usize;
        let mut symbolic: Vec<String> = Vec::new();
        while let Some(&b) = raw.get(i) {
            match b {
                0 => break,
                1..=0x17 => {
                    // Referencia simbólica: 1 = directa a contexto, 2 = indirecta.
                    let at = p + i as u64 + 1;
                    let t = if b == 2 {
                        self.img.ptr(self.rel(at).unwrap_or(0)).addr()
                    } else {
                        self.rel(at)
                    };
                    let n = t.map(|t| self.ctx_name(t, 0)).unwrap_or_else(|| "?".into());
                    mangled.push_str(&format!("<{n}>"));
                    symbolic.push(n);
                    i += 5;
                    continue;
                }
                0x18..=0x1f => {
                    i += 9;
                    continue;
                }
                c => mangled.push(c as char),
            }
            i += 1;
        }
        if !symbolic.is_empty() && mangled.starts_with('<') {
            // Caso habitual: `<Tipo>` + sufijos (`Sg` = opcional, `Sa…` …).
            let mut out = symbolic.first().cloned().unwrap_or_default();
            let rest = mangled.split_once('>').map(|x| x.1).unwrap_or("");
            if rest == "Sg" {
                out.push('?');
            } else if !rest.is_empty() {
                out.push_str(&format!(" /*{rest}*/"));
            }
            return (out, mangled);
        }
        let out = std_type(&mangled)
            .map(str::to_string)
            .or_else(|| demangle(&format!("$s{mangled}D")))
            .map(|s| pretty_type(&s))
            .unwrap_or_else(|| mangled.clone());
        (out, mangled)
    }
}

fn std_type(m: &str) -> Option<&'static str> {
    Some(match m {
        "Si" => "Int",
        "Su" => "UInt",
        "Sb" => "Bool",
        "SS" => "String",
        "Sd" => "Double",
        "Sf" => "Float",
        "SSSg" => "String?",
        "SiSg" => "Int?",
        "SbSg" => "Bool?",
        "10Foundation4DataV" => "Data",
        "10Foundation4DateV" => "Date",
        "10Foundation3URLV" => "URL",
        _ => return None,
    })
}

/// `Swift.String` → `String`, `Swift.Optional<X>` → `X?`, `Swift.Array<X>` → `[X]`.
fn pretty_type(s: &str) -> String {
    let mut t = s.replace("Swift.", "");
    for _ in 0..4 {
        if let Some(i) = t.find("Optional<") {
            if let Some(j) = matching(&t, i + 8) {
                let inner = t.get(i + 9..j).unwrap_or("").to_string();
                t = format!(
                    "{}{inner}?{}",
                    t.get(..i).unwrap_or(""),
                    t.get(j + 1..).unwrap_or("")
                );
                continue;
            }
        }
        if let Some(i) = t.find("Array<") {
            if let Some(j) = matching(&t, i + 5) {
                let inner = t.get(i + 6..j).unwrap_or("").to_string();
                t = format!(
                    "{}[{inner}]{}",
                    t.get(..i).unwrap_or(""),
                    t.get(j + 1..).unwrap_or("")
                );
                continue;
            }
        }
        if let Some(i) = t.find("Dictionary<") {
            if let Some(j) = matching(&t, i + 10) {
                let inner = t.get(i + 11..j).unwrap_or("").replacen(", ", ": ", 1);
                t = format!(
                    "{}[{inner}]{}",
                    t.get(..i).unwrap_or(""),
                    t.get(j + 1..).unwrap_or("")
                );
                continue;
            }
        }
        break;
    }
    t
}

fn matching(s: &str, open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, c) in s.char_indices().skip(open) {
        match c {
            '<' => depth += 1,
            '>' => {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
    }
    None
}

const METHOD_KINDS: [&str; 6] = ["method", "init", "getter", "setter", "modify", "read"];

/// Lee todos los metadatos Swift del binario (vacío si no es Swift).
pub fn parse_swift(img: &MachO) -> SwiftMetadata {
    let mut md = SwiftMetadata::default();
    let mut rd = Rd {
        img,
        names: HashMap::new(),
    };
    let records = |sect: &str| -> Vec<Va> {
        let mut v = Vec::new();
        for s in img.sections().filter(|s| s.sectname == sect) {
            let n = img.readable_len(s.addr, s.size) / 4;
            for i in 0..n {
                v.push(s.addr + i * 4);
            }
        }
        v
    };

    // Protocolos.
    for r in records("__swift5_protos") {
        if let Some(d) = rd.rel_ind(r) {
            let name = rd.str_at(d + 8).unwrap_or_default();
            let full = rd.ctx_name(d, 0);
            md.protocols.push(SwiftProtocol {
                address: d,
                name,
                full_name: full,
            });
        }
    }

    // Conformidades.
    let mut conf_by_type: HashMap<Va, Vec<String>> = HashMap::new();
    for r in records("__swift5_proto") {
        let Some(c) = rd.rel(r) else { continue };
        let proto = rd.rel_ind(c).map(|p| rd.ctx_name(p, 0)).unwrap_or_default();
        let flags = img.read_u32(c + 12).unwrap_or(0);
        let tref_kind = (flags >> 3) & 7;
        let ty = match tref_kind {
            0 => rd.rel(c + 4),
            1 => rd.rel(c + 4).and_then(|g| img.ptr(g).addr()),
            _ => None,
        };
        let tname = ty.map(|t| rd.ctx_name(t, 0)).unwrap_or_else(|| "?".into());
        if let Some(t) = ty {
            conf_by_type.entry(t).or_default().push(proto.clone());
        }
        md.conformances.push((tname, proto, rd.rel(c + 8)));
    }

    // Tipos nominales.
    for r in records("__swift5_types") {
        let raw = img.read_i32(r).unwrap_or(0);
        if raw == 0 {
            continue;
        }
        let tgt = r.wrapping_add((raw & !3) as i64 as u64);
        let d = if raw & 3 == 1 {
            img.ptr(tgt).addr()
        } else {
            Some(tgt)
        };
        let Some(d) = d else { continue };
        let flags = img.read_u32(d).unwrap_or(0);
        let kind = SwiftKind::from_flags(flags);
        if !matches!(kind, SwiftKind::Class | SwiftKind::Struct | SwiftKind::Enum) {
            continue;
        }
        let name = rd.str_at(d + 8).unwrap_or_default();
        let full_name = rd.ctx_name(d, 0);
        let access_function = rd.rel(d + 12);
        let mut ty = SwiftType {
            address: d,
            kind,
            name,
            full_name,
            generic: flags & 0x80 != 0,
            access_function,
            superclass: None,
            fields: Vec::new(),
            methods: Vec::new(),
            conformances: conf_by_type.remove(&d).unwrap_or_default(),
            enum_cases: None,
        };
        // Campos.
        if let Some(fd) = rd.rel(d + 16) {
            let rec_size = u64::from(img.read_u32(fd + 8).map_or(12, |x| x >> 16).max(12));
            let n = img.read_u32(fd + 12).unwrap_or(0).min(4096);
            if kind == SwiftKind::Class {
                let (sc, _) = rd.type_name(fd + 4);
                if !sc.is_empty() {
                    ty.superclass = Some(sc);
                }
            }
            for i in 0..u64::from(n) {
                let at = fd + 16 + i * rec_size;
                let fl = img.read_u32(at).unwrap_or(0);
                let (type_name, mangled) = rd.type_name(at + 4);
                let name = rd.str_at(at + 8).unwrap_or_default();
                ty.fields.push(SwiftField {
                    name,
                    type_name,
                    mangled,
                    is_var: fl & 2 != 0 || (kind == SwiftKind::Enum && fl & 1 != 0),
                });
            }
        }
        match kind {
            SwiftKind::Enum => {
                let p = img.read_u32(d + 20).unwrap_or(0) & 0x00ff_ffff;
                let e = img.read_u32(d + 24).unwrap_or(0);
                ty.enum_cases = Some((p, e));
            }
            SwiftKind::Class => {
                // TypeContextDescriptor (20) + superclass, neg, pos, nimm, nfields, foff (24) = 44.
                let mut at = d + 44;
                let generic = flags & 0x80 != 0;
                let has_vtable = flags & 0x8000_0000 != 0;
                let has_resilient_super = flags & 0x2000_0000 != 0;
                if generic || has_resilient_super {
                    // Las cabeceras genéricas/resilientes cambian el layout: no leemos la vtable.
                } else if has_vtable {
                    let size = img.read_u32(at + 4).unwrap_or(0).min(4096);
                    at += 8;
                    for i in 0..u64::from(size) {
                        let m = at + i * 8;
                        let mf = img.read_u32(m).unwrap_or(0);
                        if let Some(imp) = rd.rel(m + 4) {
                            ty.methods.push(SwiftMethod {
                                imp,
                                kind: METHOD_KINDS
                                    .get((mf & 0xf) as usize)
                                    .copied()
                                    .unwrap_or("method"),
                                is_instance: mf & 0x10 != 0,
                            });
                        }
                    }
                }
            }
            _ => {}
        }
        md.types.push(ty);
    }
    md
}
