//! Idioma de la presentación (español por defecto, inglés como alternativa).
//!
//! Solo se traduce la **presentación**: los datos técnicos (secciones, símbolos,
//! mnemónicos, rutas, algoritmos) nunca pasan por aquí.
//!
//! - [`Lang::from_env`]: `REVA_LANG=es|en` (por defecto español).
//! - [`set_global`] / [`with_lang`]: idioma del proceso o de un hilo concreto
//!   (la app de escritorio fija el idioma de cada llamada IPC).
//! - [`tr`] y la macro [`t!`](crate::t): textos escritos en los dos idiomas.
//! - [`Catalog`]: traducción de textos ya formateados (plantillas `es → en`
//!   con huecos `{}`), usada en los informes para no tocar cada `format!`.

use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    #[default]
    Es,
    En,
}

impl Lang {
    /// `REVA_LANG=es|en`; si no está o no se reconoce, español.
    pub fn from_env() -> Self {
        std::env::var("REVA_LANG").ok().and_then(|v| Lang::parse(&v)).unwrap_or_default()
    }

    /// `es`, `es-ES`, `spanish`, `en`, `en_US`, `english`… (sin distinguir mayúsculas).
    pub fn parse(s: &str) -> Option<Self> {
        let l = s.trim().to_ascii_lowercase();
        if l.starts_with("es") || l.starts_with("spa") || l == "español" {
            Some(Lang::Es)
        } else if l.starts_with("en") {
            Some(Lang::En)
        } else {
            None
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Lang::Es => "es",
            Lang::En => "en",
        }
    }
}

static GLOBAL: AtomicU8 = AtomicU8::new(0);

thread_local! {
    static LOCAL: Cell<Option<Lang>> = const { Cell::new(None) };
}

/// Idioma por defecto del proceso.
pub fn set_global(l: Lang) {
    GLOBAL.store(u8::from(l == Lang::En), Ordering::Relaxed);
}

/// Idioma vigente: el del hilo si se fijó con [`with_lang`], si no el global.
pub fn current() -> Lang {
    LOCAL.with(Cell::get).unwrap_or(if GLOBAL.load(Ordering::Relaxed) == 1 { Lang::En } else { Lang::Es })
}

pub fn is_en() -> bool {
    current() == Lang::En
}

/// Ejecuta `f` con el idioma `l` en este hilo (y lo restaura después).
pub fn with_lang<R>(l: Lang, f: impl FnOnce() -> R) -> R {
    let prev = LOCAL.with(|c| c.replace(Some(l)));
    let r = f();
    LOCAL.with(|c| c.set(prev));
    r
}

/// Texto fijo en los dos idiomas.
pub fn tr(es: &'static str, en: &'static str) -> &'static str {
    if is_en() {
        en
    } else {
        es
    }
}

/// `t!("{} funciones", "{} functions", n)` → `String` en el idioma vigente.
#[macro_export]
macro_rules! t {
    ($es:literal, $en:literal $(,)?) => {
        if $crate::i18n::is_en() { format!($en) } else { format!($es) }
    };
    ($es:literal, $en:literal, $($arg:tt)+) => {
        if $crate::i18n::is_en() { format!($en, $($arg)+) } else { format!($es, $($arg)+) }
    };
}

// ---------------------------------------------------------------- catálogo de plantillas

/// ¿Parece texto en español (y no un dato técnico)?
fn looks_spanish(s: &str) -> bool {
    s.chars().any(|c| "áéíóúñÁÉÍÓÚÑ¿¡".contains(c))
        || [" de ", " con ", " sin ", " para ", " y ", " en ", " del ", " las ", " los "].iter().any(|w| s.contains(w))
}

/// Plantilla traducible: piezas literales separadas por huecos.
#[derive(Debug, Clone)]
struct Template {
    pieces: Vec<String>,
    /// Huecos `{#}`: solo aceptan números (`12`, `3.5`, `0x1f`, `40%`).
    numeric: Vec<bool>,
    en: Vec<String>,
}

fn holes(s: &str) -> Vec<bool> {
    let mut v = Vec::new();
    let mut it = s.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        if c == '{' {
            if it.peek().map(|x| x.1) == Some('{') {
                it.next();
                continue;
            }
            let rest = s.get(i + 1..).unwrap_or("");
            v.push(rest.starts_with("#}"));
        }
    }
    v
}

fn is_num(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_hexdigit() || ".,%x+-".contains(c))
}

/// Traduce textos ya formateados mediante plantillas `es → en`.
///
/// Una plantilla como `"{} rutinas de descifrado XOR"` reconoce
/// `"3 rutinas de descifrado XOR"` y produce `"3 XOR decryption routines"`.
/// Los huecos pueden ser `{}`, `{nombre}` o `{:#x}`: el texto capturado se
/// copia tal cual en el mismo orden. Si un texto no casa entero, se prueba
/// por partes (`; `, ` · `, `, `, ` — `, saltos de línea).
#[derive(Debug, Default)]
pub struct Catalog {
    exact: HashMap<String, String>,
    templates: Vec<Template>,
}

fn split_template(s: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '{' {
            if chars.peek() == Some(&'{') {
                chars.next();
                if let Some(l) = out.last_mut() {
                    l.push('{');
                }
                continue;
            }
            for d in chars.by_ref() {
                if d == '}' {
                    break;
                }
            }
            out.push(String::new());
        } else if c == '}' && chars.peek() == Some(&'}') {
            chars.next();
            if let Some(l) = out.last_mut() {
                l.push('}');
            }
        } else if let Some(l) = out.last_mut() {
            l.push(c);
        }
    }
    out
}

impl Catalog {
    pub fn new(pairs: &[(&str, &str)]) -> Self {
        let mut c = Catalog::default();
        c.extend(pairs);
        c
    }

    pub fn extend(&mut self, pairs: &[(&str, &str)]) {
        for (es, en) in pairs {
            let p = split_template(es);
            // Plantillas sin texto fijo suficiente casarían con cualquier dato.
            if p.len() > 1 && p.iter().map(|x| x.chars().filter(|c| c.is_alphanumeric()).count()).sum::<usize>() < 2 {
                continue;
            }
            if p.len() == 1 {
                self.exact.insert(p.concat(), split_template(en).concat());
            } else {
                self.templates.push(Template { numeric: holes(es), pieces: p, en: split_template(en) });
            }
        }
        // Las plantillas más específicas (más texto fijo) primero.
        self.templates.sort_by_key(|t| std::cmp::Reverse(t.pieces.iter().map(String::len).sum::<usize>()));
    }

    pub fn len(&self) -> usize {
        self.exact.len() + self.templates.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn match_template(&self, t: &Template, s: &str) -> Option<String> {
        let first = t.pieces.first()?;
        let last = t.pieces.last()?;
        if !s.starts_with(first.as_str()) || !s.ends_with(last.as_str()) || s.len() < first.len() + last.len() {
            return None;
        }
        let body = s.get(first.len()..s.len() - last.len())?;
        let mids = t.pieces.get(1..t.pieces.len() - 1).unwrap_or(&[]);
        // Búsqueda con retroceso: cada hueco toma lo máximo posible (las
        // capturas largas suelen ir delante: títulos, listas…).
        fn rec<'s>(body: &'s str, pos: usize, mids: &[String], caps: &mut Vec<&'s str>) -> bool {
            let Some((m, rest_mids)) = mids.split_first() else {
                return match body.get(pos..) {
                    Some(r) => {
                        caps.push(r);
                        true
                    }
                    None => false,
                };
            };
            let Some(rest) = body.get(pos..) else { return false };
            if m.is_empty() {
                caps.push("");
                if rec(body, pos, rest_mids, caps) {
                    return true;
                }
                caps.pop();
                return false;
            }
            let idxs: Vec<usize> = rest.match_indices(m.as_str()).map(|(i, _)| i).collect();
            for &i in idxs.iter().rev().take(16) {
                let Some(c) = rest.get(..i) else { continue };
                caps.push(c);
                if rec(body, pos + i + m.len(), rest_mids, caps) {
                    return true;
                }
                caps.pop();
            }
            false
        }
        let mut caps: Vec<&str> = Vec::new();
        if !rec(body, 0, mids, &mut caps) {
            return None;
        }
        if caps.iter().zip(&t.numeric).any(|(c, n)| *n && !is_num(c)) {
            return None;
        }
        let mut out = String::new();
        for (k, piece) in t.en.iter().enumerate() {
            out.push_str(piece);
            if k + 1 < t.en.len() {
                // Los huecos pueden contener a su vez texto traducible (listas, frases).
                let c = caps.get(k).copied().unwrap_or("");
                out.push_str(&if c.len() < s.len() { self.to_en(c) } else { c.to_string() });
            }
        }
        Some(out)
    }

    fn whole(&self, s: &str) -> Option<String> {
        if let Some(e) = self.exact.get(s) {
            return Some(e.clone());
        }
        // Listas cuyas partes se traducen todas: mejor por partes que con una plantilla.
        for sep in ["; ", ", "] {
            if s.contains(sep) {
                let parts: Vec<&str> = s.split(sep).collect();
                let tr: Vec<Option<String>> = parts
                    .iter()
                    .map(|p| match self.whole(p) {
                        Some(t) if !looks_spanish(&t) => Some(t),
                        _ if !looks_spanish(p) => Some((*p).to_string()),
                        _ => None,
                    })
                    .collect();
                if tr.iter().all(Option::is_some) {
                    let joined = tr.into_iter().flatten().collect::<Vec<_>>().join(sep);
                    if joined != s {
                        return Some(joined);
                    }
                }
            }
        }
        self.templates.iter().find_map(|t| self.match_template(t, s))
    }

    /// Traducción al inglés (o el texto tal cual si no hay plantilla).
    pub fn to_en(&self, s: &str) -> String {
        if s.is_empty() {
            return String::new();
        }
        if let Some(t) = self.whole(s) {
            return t;
        }
        let trimmed = s.trim_end_matches(['.', ':']);
        if trimmed.len() != s.len() {
            if let Some(t) = self.whole(trimmed) {
                return format!("{t}{}", s.get(trimmed.len()..).unwrap_or(""));
            }
        }
        for sep in ["\n", "; ", " · ", " — ", " ← ", " → ", ": ", ", "] {
            if s.contains(sep) {
                let parts: Vec<String> = s.split(sep).map(|p| self.to_en(p)).collect();
                let joined = parts.join(sep);
                if joined != s {
                    return joined;
                }
            }
        }
        s.to_string()
    }

    /// Traduce si el idioma vigente es inglés.
    pub fn localize(&self, s: &str) -> String {
        if is_en() {
            self.to_en(s)
        } else {
            s.to_string()
        }
    }
}

/// Mensajes de error y diagnósticos comunes a todos los crates (es → en).
pub const MESSAGES_EN: &[(&str, &str)] = &[
    ("{}: dirección inválida", "{}: invalid address"),
    ("{}: dirección inválida: {}", "{}: invalid address: {}"),
    ("falta el parámetro '{}'", "missing parameter '{}'"),
    ("falta el parámetro '{}' (texto)", "missing parameter '{}' (text)"),
    ("{} no está dentro de ninguna función", "{} is not inside any function"),
    ("{} no es una función", "{} is not a function"),
    ("no se pudo llegar a {} desde el inicio de su función", "could not reach {} from the start of its function"),
    ("método desconocido: {}", "unknown method: {}"),
    ("nombre inválido: {}", "invalid name: {}"),
    ("número inválido: {}", "invalid number: {}"),
    ("argumento no válido: {}", "invalid argument: {}"),
    ("byte inválido en el patrón: {}", "invalid byte in pattern: {}"),
    ("intérprete vacío", "empty interpreter"),
    ("no respondió", "did not respond"),
    ("Python se detuvo (script detenido o proceso cerrado); se reinicia en la próxima ejecución", "Python stopped (script stopped or process closed); it restarts on the next run"),
    ("El proceso Python terminó:", "The Python process ended:"),
    ("las notas necesitan la base de datos (REVA_DB está desactivada)", "notes need the database (REVA_DB is disabled)"),
    ("bytes inválidos: {}", "invalid bytes: {}"),
    ("tamaño inválido: {}", "invalid size: {}"),
    ("argumento inválido: {} (usa 123, 0x10, \"texto\", hex:.., buf:N)", "invalid argument: {} (use 123, 0x10, \"text\", hex:.., buf:N)"),
    ("montículo agotado", "heap exhausted"),
    ("x{} = {} (búfer de {} bytes)", "x{} = {} ({}-byte buffer)"),
    ("límite de {} instrucciones", "limit of {} instructions"),
    ("demasiada recursión", "too much recursion"),
    ("instrucción no soportada en {}: {} {} ({})", "unsupported instruction at {}: {} {} ({})"),
    ("el emulador solo soporta arm64 (este binario es {})", "the emulator only supports arm64 (this binary is {})"),
    ("el decompilador soporta ARM64 (este binario es {})", "the decompiler supports ARM64 (this binary is {})"),
    ("{} no pertenece a ninguna función", "{} does not belong to any function"),
    ("función sin bloques", "function without blocks"),
    ("hay instrucciones sin traducir (se muestran como __asm__)", "some instructions were not translated (shown as __asm__)"),
    ("la detección de funciones no convergió en 8 rondas", "function detection did not converge in 8 rounds"),
    ("arquitectura {} aún no soportada por el análisis de código (arm64/arm64e/x86/x86_64)", "architecture {} not yet supported by code analysis (arm64/arm64e/x86/x86_64)"),
    ("__TEXT cifrado: el análisis de código no es fiable hasta descifrar el binario", "__TEXT encrypted: code analysis is unreliable until the binary is decrypted"),
    ("sizeofcmds excede el tamaño del fichero", "sizeofcmds exceeds the file size"),
    ("comando #{} ({}) con cmdsize={} inválido", "command #{} ({}) with invalid cmdsize={}"),
    ("bind de '{}' en segmento inválido", "bind of '{}' in an invalid segment"),
    ("lectura fuera de rango: {} en offset {} (+{}) con tamaño {}", "out-of-range read: {} at offset {} (+{}) with size {}"),
    ("la arquitectura '{}' no está en el fat binary (disponibles: {})", "architecture '{}' is not in the fat binary (available: {})"),
    ("estructura inválida en {}: {}", "invalid structure in {}: {}"),
    ("binario corrupto (el parser ELF/PE abortó)", "corrupt binary (the ELF/PE parser aborted)"),
    ("binario CIFRADO (cryptid={}, {}+{}): el código y las strings de __TEXT no son legibles; descífralo antes", "ENCRYPTED binary (cryptid={}, {}+{}): __TEXT code and strings are unreadable; decrypt it first"),
    ("no se encontró la carpeta de datos del usuario", "user data folder not found"),
    ("{} métodos", "{} methods"),
    ("estado bloqueado", "state locked"),
    ("no hay ningún binario abierto", "no binary is open"),
    ("ANALIZAR TODO ya está en marcha", "ANALYZE ALL is already running"),
    ("abre primero la versión antigua", "open the old version first"),
    ("abre un binario primero", "open a binary first"),
    ("categoría desconocida: {}", "unknown category: {}"),
    ("dirección inválida: {}", "invalid address: {}"),
    ("la clase {} no tiene métodos implementados", "class {} has no implemented methods"),
    ("la dirección no pertenece a ninguna función", "the address does not belong to any function"),
    ("ninguna función coincide", "no function matches"),
    ("no encuentro '{}'", "cannot find '{}'"),
    ("no existe: {}", "not found: {}"),
    ("no hay camino de llamadas entre {} y {}", "there is no call path between {} and {}"),
    ("no hay ningún diff abierto", "no diff is open"),
    ("primero pulsa ANALIZAR TODO", "press ANALYZE ALL first"),
    ("selección desconocida: {}", "unknown selection: {}"),
    ("formato desconocido: {}", "unknown format: {}"),
    ("Clase {}: {} métodos", "Class {}: {} methods"),
    ("Llamadas de {}", "Calls of {}"),
    (" (invertido: el destino llama al origen)", " (reversed: the target calls the source)"),
];

/// Catálogo de [`MESSAGES_EN`].
pub fn messages() -> &'static Catalog {
    static C: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
    C.get_or_init(|| Catalog::new(MESSAGES_EN))
}

/// Sustituye frases fijas (cabeceras, etiquetas) en un texto ya generado.
/// Pensado para informes con marcado (HTML/Markdown) donde no hay líneas
/// completas que casen con plantillas; las frases más largas van primero.
pub fn replace_phrases(text: &str, pairs: &[(&str, &str)]) -> String {
    let mut v: Vec<&(&str, &str)> = pairs.iter().collect();
    v.sort_by_key(|p| std::cmp::Reverse(p.0.len()));
    let mut out = text.to_string();
    for (es, en) in v {
        if out.contains(es) {
            out = out.replace(es, en);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn parse_env_and_scopes() {
        assert_eq!(Lang::parse("EN_us"), Some(Lang::En));
        assert_eq!(Lang::parse("es-ES"), Some(Lang::Es));
        assert_eq!(Lang::parse("fr"), None);
        assert_eq!(with_lang(Lang::En, || tr("Hola", "Hello")), "Hello");
        assert_eq!(with_lang(Lang::Es, || t!("{} funciones", "{} functions", 3)), "3 funciones");
        assert_eq!(with_lang(Lang::En, || t!("{} funciones", "{} functions", 3)), "3 functions");
    }

    #[test]
    fn catalog_templates() {
        let c = Catalog::new(&[
            ("{} rutinas de descifrado XOR", "{} XOR decryption routines"),
            ("emulado desde {caller} → \"{}\"", "emulated from {} → \"{}\""),
            ("Tipo", "Type"),
            ("{n} de {total} ({:.1}%)", "{} of {} ({}%)"),
            ("{#} de {#}", "{} of {}"),
        ]);
        assert_eq!(c.to_en("3 rutinas de descifrado XOR"), "3 XOR decryption routines");
        assert_eq!(c.to_en("emulado desde _main+0x40 → \"https://x\""), "emulated from _main+0x40 → \"https://x\"");
        assert_eq!(c.to_en("Tipo"), "Type");
        assert_eq!(c.to_en("5 de 9 (55.6%)"), "5 of 9 (55.6%)");
        assert_eq!(c.to_en("Tipo · Tipo"), "Type · Type");
        assert_eq!(c.to_en("__text"), "__text");
        assert_eq!(c.to_en("0 de 22"), "0 of 22");
        assert_eq!(c.to_en("Ruta de acceso"), "Ruta de acceso");
    }
}
#[cfg(test)]
mod dbg_tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    #[test]
    fn nested() {
        let c = Catalog::new(&[("reva: {}", "reva: {}"), ("no encuentro '{}' (usa 0x…, un nombre o -[Clase sel])", "cannot find '{}' (use 0x…, a name or -[Class sel])")]);
        assert_eq!(c.to_en("reva: no encuentro 'nope' (usa 0x…, un nombre o -[Clase sel])"), "reva: cannot find 'nope' (use 0x…, a name or -[Class sel])");
    }
}
