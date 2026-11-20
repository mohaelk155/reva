//! Metadatos Objective-C: clases, metaclases, métodos (con IMP real),
//! ivars, propiedades, protocolos y categorías.
//!
//! Soporta:
//! * method lists absolutas (`entsize = 3*ptr`) y **relativas**
//!   (`entsize & 0x80000000`, entradas de 12 bytes con offsets `i32`);
//! * punteros con chained fixups / binds clásicos / PAC vía [`MachO::ptr`];
//! * superclases externas (`_OBJC_CLASS_$_NSObject` importado);
//! * 32 y 64 bits.

use crate::image::{MachO, Ptr};
use reva_core::{Diagnostics, Va};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// Flag de method list relativa (`method_t::smallMethodListFlag`).
pub const METHOD_LIST_IS_SMALL: u32 = 0x8000_0000;
/// Selectores directos (solo en la caché compartida de dyld).
pub const METHOD_LIST_USES_DIRECT_SELS: u32 = 0x4000_0000;
const METHOD_LIST_FLAGS_MASK: u32 = 0xffff_0003;

pub const RO_META: u32 = 1 << 0;
pub const RO_ROOT: u32 = 1 << 1;
pub const RO_HAS_CXX_STRUCTORS: u32 = 1 << 2;
pub const RO_HIDDEN: u32 = 1 << 4;
pub const RO_EXCEPTION: u32 = 1 << 5;
pub const RO_IS_ARC: u32 = 1 << 7;
pub const RO_HAS_CXX_DTOR_ONLY: u32 = 1 << 8;

/// Límite de entradas por lista (defensa ante listas corruptas).
const MAX_LIST: u32 = 65_536;
const MAX_STR: usize = 4096;

#[derive(Debug, Clone, Serialize)]
pub struct ObjcMethod {
    /// Selector, p. ej. `initWithUnlockHandler:`.
    pub name: String,
    /// Type encoding, p. ej. `@24@0:8@16`.
    pub types: String,
    /// Dirección real de la implementación.
    pub imp: Option<Va>,
    /// Import si el IMP apunta fuera (raro: reemplazos enlazados).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imp_import: Option<String>,
    /// Dirección del selref (solo listas relativas).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selref: Option<Va>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ObjcIvar {
    pub name: String,
    pub type_encoding: String,
    /// Offset del ivar dentro del objeto.
    pub offset: Option<u32>,
    /// Dirección de la variable `_OBJC_IVAR_$_...` que guarda el offset.
    pub offset_ptr: Option<Va>,
    pub size: u32,
    pub alignment: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct ObjcProperty {
    pub name: String,
    pub attributes: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ObjcClass {
    pub address: Va,
    pub name: String,
    /// Nombre Swift demangled si aplica.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swift_name: Option<String>,
    pub superclass: Option<String>,
    /// La superclase vive en otra imagen.
    pub superclass_external: bool,
    pub superclass_address: Option<Va>,
    pub metaclass_address: Option<Va>,
    pub ro_address: Option<Va>,
    pub flags: u32,
    pub instance_start: u32,
    pub instance_size: u32,
    pub is_swift: bool,
    pub is_root: bool,
    pub is_arc: bool,
    pub has_cxx_structors: bool,
    /// Está en `__objc_nlclslist` (realizada al cargar: tiene `+load`).
    pub non_lazy: bool,
    pub uses_relative_methods: bool,
    pub instance_methods: Vec<ObjcMethod>,
    pub class_methods: Vec<ObjcMethod>,
    pub ivars: Vec<ObjcIvar>,
    pub properties: Vec<ObjcProperty>,
    pub class_properties: Vec<ObjcProperty>,
    pub protocols: Vec<String>,
}

impl ObjcClass {
    pub fn method_count(&self) -> usize {
        self.instance_methods.len() + self.class_methods.len()
    }

    pub fn has_load(&self) -> bool {
        self.class_methods.iter().any(|m| m.name == "load")
    }

    pub fn has_initialize(&self) -> bool {
        self.class_methods.iter().any(|m| m.name == "initialize")
    }

    /// Todos los métodos en orden: clase (`+`) y luego instancia (`-`).
    pub fn all_methods(&self) -> impl Iterator<Item = (char, &ObjcMethod)> {
        self.class_methods
            .iter()
            .map(|m| ('+', m))
            .chain(self.instance_methods.iter().map(|m| ('-', m)))
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ObjcCategory {
    pub address: Va,
    pub name: String,
    pub class_name: String,
    /// La clase extendida está en otra imagen (p. ej. `NSString`).
    pub class_external: bool,
    pub class_address: Option<Va>,
    pub non_lazy: bool,
    pub instance_methods: Vec<ObjcMethod>,
    pub class_methods: Vec<ObjcMethod>,
    pub protocols: Vec<String>,
    pub properties: Vec<ObjcProperty>,
    /// Selectores que la categoría **sobrescribe** de la clase original
    /// (`-x` / `+x`). Equivale a un reemplazo de método en carga.
    pub overrides: Vec<String>,
}

impl ObjcCategory {
    pub fn all_methods(&self) -> impl Iterator<Item = (char, &ObjcMethod)> {
        self.class_methods
            .iter()
            .map(|m| ('+', m))
            .chain(self.instance_methods.iter().map(|m| ('-', m)))
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ProtocolMethod {
    pub name: String,
    pub types: String,
    pub required: bool,
    pub is_class: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ObjcProtocol {
    pub address: Va,
    pub name: String,
    pub protocols: Vec<String>,
    pub methods: Vec<ProtocolMethod>,
    pub properties: Vec<ObjcProperty>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ObjcImageInfo {
    pub version: u32,
    pub flags: u32,
    /// Versión de Swift que compiló la imagen (0 = sin Swift).
    pub swift_version: u32,
}

/// Todo lo Objective-C de una imagen.
#[derive(Debug, Clone, Serialize, Default)]
pub struct ObjcMetadata {
    pub image_info: Option<ObjcImageInfo>,
    pub classes: Vec<ObjcClass>,
    pub categories: Vec<ObjcCategory>,
    pub protocols: Vec<ObjcProtocol>,
    /// `__objc_selrefs`: dirección del selref → selector.
    pub selrefs: Vec<(Va, String)>,
    /// `__objc_classrefs`: dirección → clase referenciada.
    pub classrefs: Vec<(Va, String)>,
    pub diag: Diagnostics,
}

impl ObjcMetadata {
    pub fn class_by_name(&self, name: &str) -> Option<&ObjcClass> {
        self.classes.iter().find(|c| c.name == name)
    }

    pub fn total_methods(&self) -> usize {
        self.classes.iter().map(|c| c.method_count()).sum::<usize>()
            + self
                .categories
                .iter()
                .map(|c| c.instance_methods.len() + c.class_methods.len())
                .sum::<usize>()
    }

    /// Mapa IMP → `-[Clase selector]` (incluye categorías).
    pub fn imp_names(&self) -> HashMap<Va, String> {
        let mut m = HashMap::new();
        for c in &self.classes {
            for (k, meth) in c.all_methods() {
                if let Some(imp) = meth.imp {
                    m.entry(imp)
                        .or_insert_with(|| format!("{k}[{} {}]", c.name, meth.name));
                }
            }
        }
        for cat in &self.categories {
            for (k, meth) in cat.all_methods() {
                if let Some(imp) = meth.imp {
                    m.entry(imp).or_insert_with(|| {
                        format!("{k}[{}({}) {}]", cat.class_name, cat.name, meth.name)
                    });
                }
            }
        }
        m
    }
}

/// Demangling simple de nombres de clase Swift legacy (`_TtC5MyApp4View` → `MyApp.View`).
pub fn demangle_swift_class(name: &str) -> Option<String> {
    let rest = name
        .strip_prefix("_TtC")
        .or_else(|| name.strip_prefix("_TtCs"))?;
    let mut parts = Vec::new();
    let mut s = rest;
    // Módulo "Swift" abreviado como `s`.
    if name.starts_with("_TtCs") {
        parts.push("Swift".to_string());
    }
    while !s.is_empty() {
        let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() {
            return None;
        }
        let n: usize = digits.parse().ok()?;
        let after = s.get(digits.len()..)?;
        parts.push(after.get(..n)?.to_string());
        s = after.get(n..)?;
    }
    (parts.len() >= 2).then(|| parts.join("."))
}

/// Lector de metadatos ObjC sobre una imagen.
struct Reader<'m, 'a> {
    img: &'m MachO<'a>,
    p: u64,
    diag: Diagnostics,
    /// Cache dirección de clase → nombre.
    class_names: HashMap<Va, String>,
}

impl Reader<'_, '_> {
    fn ptr(&self, va: Va) -> Ptr {
        self.img.ptr(va)
    }

    fn u32(&self, va: Va) -> Option<u32> {
        self.img.read_u32(va)
    }

    /// Acota un `count` leído del binario a las entradas que caben en el fichero.
    fn bounded(&self, list: Va, count: u32, entsize: u64) -> u64 {
        if entsize == 0 {
            return 0;
        }
        let want = u64::from(count.min(MAX_LIST));
        want.min(
            self.img
                .readable_len(list + 8, want.saturating_mul(entsize))
                / entsize,
        )
    }

    /// Puntero a C-string.
    fn str_at_ptr(&self, va: Va) -> Option<String> {
        self.ptr(va)
            .addr()
            .and_then(|a| self.img.cstring(a, MAX_STR))
    }

    /// Nombre de una clase (local o importada) a partir del puntero en `va`.
    fn class_ref_name(&mut self, va: Va) -> (Option<String>, bool, Option<Va>) {
        match self.ptr(va) {
            Ptr::Addr { va: cls, .. } => (self.class_name(cls), false, Some(cls)),
            Ptr::Import { name, .. } => {
                let n = name
                    .strip_prefix("_OBJC_CLASS_$_")
                    .or_else(|| name.strip_prefix("_OBJC_METACLASS_$_"))
                    .unwrap_or(&name)
                    .to_string();
                (Some(n), true, None)
            }
            _ => (None, false, None),
        }
    }

    /// `class_t.data` → `class_ro_t` (bits bajos son flags Swift).
    fn class_ro(&self, cls: Va) -> Option<(Va, bool)> {
        let data = self.ptr(cls + 4 * self.p).addr()?;
        let swift = data & 3 != 0;
        Some((data & !7, swift))
    }

    fn class_name(&mut self, cls: Va) -> Option<String> {
        if let Some(n) = self.class_names.get(&cls) {
            return Some(n.clone());
        }
        let (ro, _) = self.class_ro(cls)?;
        let name_field = if self.p == 8 { ro + 24 } else { ro + 16 };
        let n = self.str_at_ptr(name_field)?;
        self.class_names.insert(cls, n.clone());
        Some(n)
    }

    fn method_list(&mut self, list: Va, owner: &str) -> (Vec<ObjcMethod>, bool) {
        let mut out = Vec::new();
        let (Some(entsize_flags), Some(count)) = (self.u32(list), self.u32(list + 4)) else {
            self.diag
                .warn_at("objc", list, format!("{owner}: method list ilegible"));
            return (out, false);
        };
        let relative = entsize_flags & METHOD_LIST_IS_SMALL != 0;
        let entsize = u64::from(entsize_flags & !METHOD_LIST_FLAGS_MASK);
        if count > MAX_LIST {
            self.diag.warn_at(
                "objc",
                list,
                format!("{owner}: count={count} sospechoso; se trunca"),
            );
        }
        let min = if relative { 12 } else { 3 * self.p };
        if entsize < min {
            self.diag
                .warn_at("objc", list, format!("{owner}: entsize={entsize} inválido"));
            return (out, relative);
        }
        for i in 0..self.bounded(list, count, entsize) {
            let e = list + 8 + i * entsize;
            let m = if relative {
                let (Some(name_off), Some(types_off), Some(imp_off)) = (
                    self.img.read_i32(e),
                    self.img.read_i32(e + 4),
                    self.img.read_i32(e + 8),
                ) else {
                    break;
                };
                let name_field = e.wrapping_add_signed(i64::from(name_off));
                let (name, selref) = if entsize_flags & METHOD_LIST_USES_DIRECT_SELS != 0 {
                    // Selector directo: el offset apunta al string.
                    (self.img.cstring(name_field, MAX_STR), None)
                } else {
                    // El offset apunta al selref, que contiene el puntero al string.
                    (self.str_at_ptr(name_field), Some(name_field))
                };
                ObjcMethod {
                    name: name.unwrap_or_else(|| format!("<sel@{name_field:#x}>")),
                    types: self
                        .img
                        .cstring((e + 4).wrapping_add_signed(i64::from(types_off)), MAX_STR)
                        .unwrap_or_default(),
                    imp: (imp_off != 0).then(|| (e + 8).wrapping_add_signed(i64::from(imp_off))),
                    imp_import: None,
                    selref,
                }
            } else {
                let (imp, imp_import) = match self.ptr(e + 2 * self.p) {
                    Ptr::Addr { va, .. } => (Some(va), None),
                    Ptr::Import { name, .. } => (None, Some(name)),
                    _ => (None, None),
                };
                ObjcMethod {
                    name: self
                        .str_at_ptr(e)
                        .unwrap_or_else(|| format!("<sel@{e:#x}>")),
                    types: self.str_at_ptr(e + self.p).unwrap_or_default(),
                    imp,
                    imp_import,
                    selref: None,
                }
            };
            out.push(m);
        }
        (out, relative)
    }

    fn methods_at(&mut self, field: Va, owner: &str) -> (Vec<ObjcMethod>, bool) {
        match self.ptr(field).addr() {
            Some(list) => self.method_list(list, owner),
            None => (vec![], false),
        }
    }

    fn ivars_at(&mut self, field: Va, owner: &str) -> Vec<ObjcIvar> {
        let Some(list) = self.ptr(field).addr() else {
            return vec![];
        };
        let (Some(entsize), Some(count)) = (self.u32(list), self.u32(list + 4)) else {
            return vec![];
        };
        let entsize = u64::from(entsize);
        let min = 3 * self.p + 8;
        if entsize < min {
            self.diag.warn_at(
                "objc",
                list,
                format!("{owner}: ivar entsize={entsize} inválido"),
            );
            return vec![];
        }
        let mut out = Vec::new();
        for i in 0..self.bounded(list, count, entsize) {
            let e = list + 8 + i * entsize;
            let offset_ptr = self.ptr(e).addr();
            out.push(ObjcIvar {
                offset: offset_ptr.and_then(|a| self.u32(a)),
                offset_ptr,
                name: self.str_at_ptr(e + self.p).unwrap_or_default(),
                type_encoding: self.str_at_ptr(e + 2 * self.p).unwrap_or_default(),
                alignment: self
                    .u32(e + 3 * self.p)
                    .map(|a| {
                        if a == u32::MAX {
                            0
                        } else {
                            1u32.checked_shl(a).unwrap_or(0)
                        }
                    })
                    .unwrap_or(0),
                size: self.u32(e + 3 * self.p + 4).unwrap_or(0),
            });
        }
        out
    }

    fn properties_at(&mut self, field: Va) -> Vec<ObjcProperty> {
        let Some(list) = self.ptr(field).addr() else {
            return vec![];
        };
        let (Some(entsize), Some(count)) = (self.u32(list), self.u32(list + 4)) else {
            return vec![];
        };
        let entsize = u64::from(entsize);
        if entsize < 2 * self.p {
            return vec![];
        }
        (0..self.bounded(list, count, entsize))
            .map(|i| {
                let e = list + 8 + i * entsize;
                ObjcProperty {
                    name: self.str_at_ptr(e).unwrap_or_default(),
                    attributes: self.str_at_ptr(e + self.p).unwrap_or_default(),
                }
            })
            .collect()
    }

    /// `protocol_list_t`: `uintptr_t count` + punteros a `protocol_t`.
    fn protocol_list(&self, field: Va) -> Vec<(Va, String)> {
        let Some(list) = self.ptr(field).addr() else {
            return vec![];
        };
        let count = if self.p == 8 {
            self.img.read_u64(list)
        } else {
            self.u32(list).map(u64::from)
        };
        let Some(count) = count else { return vec![] };
        let count = count.min(u64::from(MAX_LIST));
        let count = count.min(
            self.img
                .readable_len(list + self.p, count.saturating_mul(self.p))
                / self.p,
        );
        (0..count)
            .filter_map(|i| {
                let proto = self.ptr(list + self.p + i * self.p).addr()?;
                let name = self.str_at_ptr(proto + self.p)?;
                Some((proto, name))
            })
            .collect()
    }

    fn pointer_list(&self, sectname: &str) -> Vec<(Va, Ptr)> {
        let mut out = Vec::new();
        let secs: Vec<_> = self
            .img
            .sections_named(sectname)
            .filter(|s| s.segname.starts_with("__DATA") || s.segname == "__OBJC")
            .cloned()
            .collect();
        for s in secs {
            // `size` viene del binario: se acota a lo que existe en el fichero.
            let n = self.img.readable_len(s.addr, s.size) / self.p;
            for i in 0..n {
                let at = s.addr + i * self.p;
                out.push((at, self.ptr(at)));
            }
        }
        out
    }

    fn parse_class(&mut self, cls: Va, non_lazy: bool) -> Option<ObjcClass> {
        let p = self.p;
        let Some((ro, is_swift)) = self.class_ro(cls) else {
            self.diag.warn_at("objc", cls, "class_t.data ilegible");
            return None;
        };
        let name = self
            .class_name(cls)
            .unwrap_or_else(|| format!("<class@{cls:#x}>"));
        let (superclass, superclass_external, superclass_address) = self.class_ref_name(cls + p);
        let flags = self.u32(ro).unwrap_or(0);
        if flags & RO_META != 0 {
            self.diag.warn_at(
                "objc",
                cls,
                format!("{name}: classlist apunta a una metaclase"),
            );
        }
        // Offsets dentro de class_ro_t.
        let (o_methods, o_protocols, o_ivars, o_props) = if p == 8 {
            (32, 40, 48, 64)
        } else {
            (20, 24, 28, 36)
        };
        let (instance_methods, rel) = self.methods_at(ro + o_methods, &name);
        let ivars = self.ivars_at(ro + o_ivars, &name);
        let properties = self.properties_at(ro + o_props);
        let protocols = self
            .protocol_list(ro + o_protocols)
            .into_iter()
            .map(|(_, n)| n)
            .collect();

        // Metaclase: isa → su class_ro_t → métodos de clase.
        let metaclass_address = self.ptr(cls).addr();
        let (class_methods, class_properties, rel2) =
            match metaclass_address.and_then(|m| self.class_ro(m)) {
                Some((mro, _)) => {
                    let (cm, r) = self.methods_at(mro + o_methods, &name);
                    (cm, self.properties_at(mro + o_props), r)
                }
                None => (vec![], vec![], false),
            };
        Some(ObjcClass {
            address: cls,
            swift_name: demangle_swift_class(&name),
            name,
            superclass,
            superclass_external,
            superclass_address,
            metaclass_address,
            ro_address: Some(ro),
            flags,
            instance_start: self.u32(ro + 4).unwrap_or(0),
            instance_size: self.u32(ro + 8).unwrap_or(0),
            is_swift,
            is_root: flags & RO_ROOT != 0,
            is_arc: flags & RO_IS_ARC != 0,
            has_cxx_structors: flags & RO_HAS_CXX_STRUCTORS != 0,
            non_lazy,
            uses_relative_methods: rel || rel2,
            instance_methods,
            class_methods,
            ivars,
            properties,
            class_properties,
            protocols,
        })
    }

    fn parse_category(&mut self, cat: Va, non_lazy: bool) -> ObjcCategory {
        let p = self.p;
        let name = self
            .str_at_ptr(cat)
            .unwrap_or_else(|| format!("<category@{cat:#x}>"));
        let (class_name, class_external, class_address) = self.class_ref_name(cat + p);
        let class_name = class_name.unwrap_or_else(|| "<unknown>".into());
        let owner = format!("{class_name}({name})");
        let (instance_methods, _) = self.methods_at(cat + 2 * p, &owner);
        let (class_methods, _) = self.methods_at(cat + 3 * p, &owner);
        ObjcCategory {
            address: cat,
            name,
            class_name,
            class_external,
            class_address,
            non_lazy,
            instance_methods,
            class_methods,
            protocols: self
                .protocol_list(cat + 4 * p)
                .into_iter()
                .map(|(_, n)| n)
                .collect(),
            properties: self.properties_at(cat + 5 * p),
            overrides: vec![],
        }
    }

    fn parse_protocol(&mut self, proto: Va) -> ObjcProtocol {
        let p = self.p;
        let name = self
            .str_at_ptr(proto + p)
            .unwrap_or_else(|| format!("<protocol@{proto:#x}>"));
        let mut methods = Vec::new();
        // instanceMethods, classMethods, optionalInstanceMethods, optionalClassMethods
        for (k, required, is_class) in [
            (3u64, true, false),
            (4, true, true),
            (5, false, false),
            (6, false, true),
        ] {
            let (ms, _) = self.methods_at(proto + k * p, &name);
            methods.extend(ms.into_iter().map(|m| ProtocolMethod {
                name: m.name,
                types: m.types,
                required,
                is_class,
            }));
        }
        ObjcProtocol {
            address: proto,
            name,
            protocols: self
                .protocol_list(proto + 2 * p)
                .into_iter()
                .map(|(_, n)| n)
                .collect(),
            methods,
            properties: self.properties_at(proto + 7 * p),
        }
    }
}

/// Extrae todos los metadatos ObjC de la imagen.
pub fn parse_objc(img: &MachO) -> ObjcMetadata {
    let mut r = Reader {
        img,
        p: img.ptr_size(),
        diag: Diagnostics::default(),
        class_names: HashMap::new(),
    };
    let mut meta = ObjcMetadata::default();

    if let Some(ii) = img.sections_named("__objc_imageinfo").next() {
        if let (Some(version), Some(flags)) = (img.read_u32(ii.addr), img.read_u32(ii.addr + 4)) {
            meta.image_info = Some(ObjcImageInfo {
                version,
                flags,
                swift_version: (flags >> 8) & 0xff,
            });
        }
    }

    // Clases y categorías non-lazy (tienen +load).
    let nlcls: HashSet<Va> = r
        .pointer_list("__objc_nlclslist")
        .into_iter()
        .filter_map(|(_, p)| p.addr())
        .collect();
    let nlcat: HashSet<Va> = r
        .pointer_list("__objc_nlcatlist")
        .into_iter()
        .filter_map(|(_, p)| p.addr())
        .collect();

    let mut seen = HashSet::new();
    for (at, p) in r.pointer_list("__objc_classlist") {
        match p {
            Ptr::Addr { va: cls, .. } => {
                if !seen.insert(cls) {
                    continue;
                }
                if let Some(c) = r.parse_class(cls, nlcls.contains(&cls)) {
                    meta.classes.push(c);
                }
            }
            Ptr::Null => {}
            other => r.diag.warn_at(
                "objc",
                at,
                format!("entrada de classlist no local: {other:?}"),
            ),
        }
    }

    for (at, p) in r
        .pointer_list("__objc_catlist")
        .into_iter()
        .chain(r.pointer_list("__objc_catlist2"))
    {
        match p {
            Ptr::Addr { va, .. } => {
                let c = r.parse_category(va, nlcat.contains(&va));
                meta.categories.push(c);
            }
            Ptr::Null => {}
            other => r.diag.warn_at(
                "objc",
                at,
                format!("entrada de catlist no local: {other:?}"),
            ),
        }
    }

    let mut seen_proto = HashSet::new();
    for (_, p) in r.pointer_list("__objc_protolist") {
        if let Some(va) = p.addr() {
            if seen_proto.insert(va) {
                let pr = r.parse_protocol(va);
                meta.protocols.push(pr);
            }
        }
    }

    for (at, p) in r.pointer_list("__objc_selrefs") {
        if let Some(s) = p.addr().and_then(|a| img.cstring(a, MAX_STR)) {
            meta.selrefs.push((at, s));
        }
    }
    for (at, _) in r.pointer_list("__objc_classrefs") {
        if let (Some(n), _, _) = r.class_ref_name(at) {
            meta.classrefs.push((at, n));
        }
    }

    // Overrides de categorías sobre clases locales.
    let by_addr: HashMap<Va, &ObjcClass> = meta.classes.iter().map(|c| (c.address, c)).collect();
    for cat in &mut meta.categories {
        let Some(cls) = cat.class_address.and_then(|a| by_addr.get(&a)) else {
            continue;
        };
        let inst: HashSet<&str> = cls
            .instance_methods
            .iter()
            .map(|m| m.name.as_str())
            .collect();
        let class: HashSet<&str> = cls.class_methods.iter().map(|m| m.name.as_str()).collect();
        for m in &cat.instance_methods {
            if inst.contains(m.name.as_str()) {
                cat.overrides.push(format!("-{}", m.name));
            }
        }
        for m in &cat.class_methods {
            if class.contains(m.name.as_str()) {
                cat.overrides.push(format!("+{}", m.name));
            }
        }
    }

    if img.is_encrypted() && meta.classes.iter().any(|c| c.name.starts_with("<class@")) {
        r.diag.warn(
            "objc",
            "nombres ObjC ilegibles: probablemente por el cifrado de __TEXT",
        );
    }
    meta.diag = r.diag;
    meta
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swift_demangle() {
        assert_eq!(
            demangle_swift_class("_TtC5MyApp14ViewController").as_deref(),
            Some("MyApp.ViewController")
        );
        assert_eq!(demangle_swift_class("_TtC5MyApp4ViewC5Inner"), None); // anidada con C: no soportado
        assert_eq!(demangle_swift_class("NSObject"), None);
    }
}
