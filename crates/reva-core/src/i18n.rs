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
        std::env::var("REVA_LANG")
            .ok()
            .and_then(|v| Lang::parse(&v))
            .unwrap_or_default()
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
    LOCAL
        .with(Cell::get)
        .unwrap_or(if GLOBAL.load(Ordering::Relaxed) == 1 {
            Lang::En
        } else {
            Lang::Es
        })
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
        || [
            " de ", " con ", " sin ", " para ", " y ", " en ", " del ", " las ", " los ",
        ]
        .iter()
        .any(|w| s.contains(w))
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
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_hexdigit() || ".,%x+-".contains(c))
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
            if p.len() > 1
                && p.iter()
                    .map(|x| x.chars().filter(|c| c.is_alphanumeric()).count())
                    .sum::<usize>()
                    < 2
            {
                continue;
            }
            if p.len() == 1 {
                self.exact.insert(p.concat(), split_template(en).concat());
            } else {
                self.templates.push(Template {
                    numeric: holes(es),
                    pieces: p,
                    en: split_template(en),
                });
            }
        }
        // Las plantillas más específicas (más texto fijo) primero.
        self.templates
            .sort_by_key(|t| std::cmp::Reverse(t.pieces.iter().map(String::len).sum::<usize>()));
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
        if !s.starts_with(first.as_str())
            || !s.ends_with(last.as_str())
            || s.len() < first.len() + last.len()
        {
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
            let Some(rest) = body.get(pos..) else {
                return false;
            };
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
                out.push_str(&if c.len() < s.len() {
                    self.to_en(c)
                } else {
                    c.to_string()
                });
            }
        }
        Some(out)
    }

    fn whole(&self, s: &str) -> Option<String> {
        if let Some(e) = self.exact.get(s) {
            return Some(e.clone());
        }
        // Plantillas largas (frases completas) antes que la traducción por partes.
        if let Some(t) = self
            .templates
            .iter()
            .filter(|t| t.pieces.iter().map(String::len).sum::<usize>() >= 40)
            .find_map(|t| self.match_template(t, s))
        {
            return Some(t);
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
        self.templates
            .iter()
            .find_map(|t| self.match_template(t, s))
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
    // --- iteración 11: en vivo, backends, laboratorio, formatos nuevos
    ("reva tools install ghidra (necesita Java 21+: reva tools install java)", "reva tools install ghidra (needs Java 21+: reva tools install java)"),
    ("instala IDA y define REVA_IDA con la ruta a idat; para el puente MCP, arranca el plugin MCP de IDA y define REVA_IDA_MCP_URL", "install IDA and set REVA_IDA to the idat path; for the MCP bridge, start IDA's MCP plugin and set REVA_IDA_MCP_URL"),
    ("descarga Hopper (macOS/Linux) con tu aprobación desde hopperapp.com y define REVA_HOPPER", "download Hopper (macOS/Linux) with your approval from hopperapp.com and set REVA_HOPPER"),
    ("arranca el servidor MCP de JEB y define REVA_JEB_MCP_URL", "start JEB's MCP server and set REVA_JEB_MCP_URL"),
    ("instala binutils o LLVM", "install binutils or LLVM"),
    ("reva tools install jadx (necesita Java)", "reva tools install jadx (needs Java)"),
    ("reva tools install apktool (necesita Java)", "reva tools install apktool (needs Java)"),
    ("reva tools install unblob (pip; Linux/macOS)", "reva tools install unblob (pip; Linux/macOS)"),
    ("instala Wireshark (incluye tshark y capinfos)", "install Wireshark (includes tshark and capinfos)"),
    ("instala sigrok-cli", "install sigrok-cli"),
    ("reva tools install frida (pip)", "reva tools install frida (pip)"),
    ("reva tools install pwntools (pip)", "reva tools install pwntools (pip)"),
    ("Ghidra 11.2+ necesita Java 21 (encontrado {}) — reva tools install java", "Ghidra 11.2+ needs Java 21 (found {}) — reva tools install java"),
    ("falta Java 21 — reva tools install java", "Java 21 missing — reva tools install java"),
    ("la prueba headless falló", "the headless test failed"),
    ("`java -version` no respondió (¿stub sin JDK?)", "`java -version` did not answer (stub without a JDK?)"),
    ("volcado de Linux ({}): {} {} en {} — {} hilos, {} ficheros mapeados", "Linux core dump ({}): {} {} at {} — {} threads, {} mapped files"),
    ("informe apport: {} {} ({})", "apport report: {} {} ({})"),
    ("ejecutable MZ de DOS{}: entrada {}, {} relocaciones, imagen {} bytes{}{}", "DOS MZ executable{}: entry {}, {} relocations, image {} bytes{}{}"),
    ("programa .COM de DOS: {} bytes, {} llamadas a interrupciones en la entrada", "DOS .COM program: {} bytes, {} interrupt calls at entry"),
    ("proyecto JEB (.jdb2), {} bytes, {} artefactos referenciados", "JEB project (.jdb2), {} bytes, {} referenced artifacts"),
    ("IPA {} {} ({}): {} frameworks, {} extensiones{}{}", "IPA {} {} ({}): {} frameworks, {} extensions{}{}"),
    ("paquete .deb {} {} ({}): {} ficheros, {} tweaks, {} métodos hookeados", ".deb package {} {} ({}): {} files, {} tweaks, {} hooked methods"),
    ("{}: salida {} (código {}), {} bytes de salida, {} creados / {} modificados / {} borrados", "{}: {} exit (code {}), {} output bytes, {} created / {} modified / {} deleted"),
    ("ejecuciones: {}", "runs: {}"),
    ("{}: «{}», {} peticiones a {} hosts, {} scripts, {} formularios, {} hallazgos", "{}: “{}”, {} requests to {} hosts, {} scripts, {} forms, {} findings"),
    ("adb {}: {} elementos", "adb {}: {} items"),
    ("Frida: {} eventos, {} hooks sin resolver", "Frida: {} events, {} unresolved hooks"),
    ("doctor: {} — {} ok, {} rotas, proveedores listos: {}", "doctor: {} — {} ok, {} broken, providers ready: {}"),
    ("herramientas: {}", "tools: {}"),
    ("actualizaciones", "updates"),
    ("{}: {} funciones, {} imports, {} strings, {} descompiladas (caché)", "{}: {} functions, {} imports, {} strings, {} decompiled (cached)"),
    ("{}: {} funciones, {} imports, {} strings, {} descompiladas", "{}: {} functions, {} imports, {} strings, {} decompiled"),
    ("{}: {} ejecutada", "{}: {} executed"),
    ("{}: {} herramientas", "{}: {} tools"),
    ("{} ficheros extraídos ({} omitidos)", "{} files extracted ({} skipped)"),
    ("{} parches aplicados → {}", "{} patches applied → {}"),
    ("verificación: {}", "verification: {}"),
    ("proyecto Theos {} con {} hooks en {}", "Theos project {} with {} hooks in {}"),
    ("exposición: {} — {} hallazgos en {} ficheros", "exposure: {} — {} findings in {} files"),
    ("entorno en {}", "environment in {}"),
    ("normal", "normal"),
    ("por tiempo", "timeout"),
    ("cifrada", "encrypted"),
    ("descifrada", "decrypted"),
    (", con dylibs inyectadas", ", with injected dylibs"),
    ("el proceso superó el límite de {}s y se terminó", "the process exceeded the {}s limit and was killed"),
    ("salida recortada a {} de {} bytes", "output truncated to {} of {} bytes"),
    ("sin PTY: stdout y stderr se mezclan en orden de llegada", "no PTY: stdout and stderr are interleaved in arrival order"),
    ("la página no terminó de cargar dentro del límite", "the page did not finish loading within the limit"),
    ("la navegación falló: {}", "navigation failed: {}"),
    ("observación acotada de una ejecución: otras entradas pueden comportarse distinto", "bounded observation of one run: other inputs may behave differently"),
    ("solo lo observado en las dos ejecuciones", "only what was observed in both runs"),
    ("una visita: el contenido dinámico puede variar entre cargas", "one visit: dynamic content can vary between loads"),
    ("solo los caminos ejecutados durante la traza", "only the paths executed during the trace"),
    ("observado en tiempo de ejecución: depende de lo que hizo el proceso durante la traza", "observed at runtime: depends on what the process did during the trace"),
    ("cobertura según el análisis del proveedor", "coverage per the provider's analysis"),
    ("resultado de {}: análisis y pseudocódigo del proveedor, no verificados por Reva", "{} result: provider analysis and pseudocode, not verified by Reva"),
    ("resultado de otro servidor MCP", "result from another MCP server"),
    ("resultado de un servidor MCP externo, no verificado por Reva", "result from an external MCP server, not verified by Reva"),
    ("salida de una herramienta externa", "output of an external tool"),
    ("resultado de {}", "{} result"),
    ("solo los casos probados", "only the tested cases"),
    ("la coincidencia en los casos probados no demuestra equivalencia total", "matching on the tested cases does not prove full equivalence"),
    ("código generado: revisa los tipos (salen del type encoding) antes de compilar", "generated code: review the types (from the type encoding) before building"),
    ("el bundle del filtro es un marcador: pon el identificador real de la app", "the filter bundle is a placeholder: set the app's real identifier"),
    ("detección por patrones", "pattern-based detection"),
    ("detección estática por patrones: confirma cada hallazgo", "static pattern-based detection: confirm each finding"),
    ("revisa los datos grabados antes de compartir el entorno", "review recorded data before sharing the environment"),
    ("{} ejecuta programas y está desactivada en este transporte; arranca el servidor HTTP con --allow-exec (o usa stdio)", "{} runs programs and is disabled on this transport; start the HTTP server with --allow-exec (or use stdio)"),
    ("el ejecutable está cifrado con FairPlay (cryptid=1): el código no es analizable hasta descifrarlo en un dispositivo (p. ej. con un dumper)", "the executable is FairPlay-encrypted (cryptid=1): code cannot be analyzed until decrypted on a device (e.g. with a dumper)"),
    ("incluye scripts del mantenedor que se ejecutan como root al instalar/desinstalar: revísalos", "includes maintainer scripts that run as root on install/uninstall: review them"),
    ("el formato .jdb2 es propietario de JEB: el análisis guardado (renombrados, decompilaciones) solo se lee a través de JEB; arranca su servidor MCP y define REVA_JEB_MCP_URL", "the .jdb2 format is proprietary to JEB: saved analysis (renames, decompilations) can only be read through JEB; start its MCP server and set REVA_JEB_MCP_URL"),
    ("la pila se infiere escaneando palabras de la pila que apuntan a código mapeado: puede contener marcos falsos; simboliza con los binarios originales (reva open) o gdb", "the stack is inferred by scanning stack words that point into mapped code: it may contain false frames; symbolize with the original binaries (reva open) or gdb"),
    ("desensamblado lineal desde la entrada; para el análisis completo de 16 bits usa Ghidra (`reva external ghidra <fichero>`), que importa MZ/NE", "linear disassembly from the entry; for full 16-bit analysis use Ghidra (`reva external ghidra <file>`), which imports MZ/NE"),
    ("APK Flutter ({}): {} ABIs, snapshot {}, {} paquetes Dart", "Flutter APK ({}): {} ABIs, snapshot {}, {} Dart packages"),
    ("APK firmado con {}", "APK signed with {}"),
    ("ASAR: {} ficheros ({} unpacked, {} con integridad), {} bytes — {}", "ASAR: {} files ({} unpacked, {} with integrity), {} bytes — {}"),
    ("GGUF v{} {}: {} tensores, {} parámetros", "GGUF v{} {}: {} tensors, {} parameters"),
    ("GPU: {} fatbins CUDA [{}], {} bundles HIP [{}], {} kernels", "GPU: {} CUDA fatbins [{}], {} HIP bundles [{}], {} kernels"),
    ("Go {}: {} ({} dependencias)", "Go {}: {} ({} dependencies)"),
    ("IL2CPP metadata v{} ({}): {} ensamblados, {} tipos, {} literales", "IL2CPP metadata v{} ({}): {} assemblies, {} types, {} literals"),
    ("IL2CPP metadata v{} ({}): {} ensamblados, {} tipos", "IL2CPP metadata v{} ({}): {} assemblies, {} types"),
    ("PCK Godot {} (formato {}): {} ficheros, {} scripts", "Godot PCK {} (format {}): {} files, {} scripts"),
    ("PCK Godot {} (formato {}) embebido: {} ficheros, {} scripts", "Godot PCK {} (format {}) embedded: {} files, {} scripts"),
    ("Process Monitor: {} eventos, {} claves de registro, {} ficheros, {} de persistencia", "Process Monitor: {} events, {} registry keys, {} files, {} persistence"),
    ("PyInstaller, Python {}: {} entradas, scripts: {}", "PyInstaller, Python {}: {} entries, scripts: {}"),
    ("SQLite {}: {} tablas, {} objetos, página {} B × {}", "SQLite {}: {} tables, {} objects, page {} B × {}"),
    ("acceso directo → {}", "shortcut → {}"),
    ("binario deno compile ({}), entrada {}, {} módulos referenciados", "deno compile binary ({}), entry {}, {} referenced modules"),
    ("bundle .NET single-file v{}: {} ficheros, {}", ".NET single-file bundle v{}: {} files, {}"),
    ("bundle .NET single-file v{}: {} ficheros", ".NET single-file bundle v{}: {} files"),
    ("captura sigrok: {} canales, {} muestras a {}", "sigrok capture: {} channels, {} samples at {}"),
    ("firmware {} bytes: {} regiones ({}), {}/{} bloques de alta entropía, {} claves privadas PEM", "firmware {} bytes: {} regions ({}), {}/{} high-entropy blocks, {} PEM private keys"),
    ("firmware {} bytes: {} regiones ({}), {}/{} bloques de alta entropía", "firmware {} bytes: {} regions ({}), {}/{} high-entropy blocks"),
    ("módulo wasm {}: {} imports, {} exports, {} funciones ({} decodificadas)", "wasm module {}: {} imports, {} exports, {} functions ({} decoded)"),
    ("válido", "valid"),
    ("con errores", "with errors"),
    ("perfil {} ({}) de {} — caduca {}", "profile {} ({}) from {} — expires {}"),
    ("safetensors: {} tensores, {} parámetros, dtypes {}", "safetensors: {} tensors, {} parameters, dtypes {}"),
    ("strace: {} líneas, {} ficheros, {} endpoints de red, {} exec", "strace: {} lines, {} files, {} network endpoints, {} exec"),
    ("{}: {}/{} protecciones activas", "{}: {}/{} protections enabled"),
    ("{} {}: {} ensamblados, {} dependencias, firmado", "{} {}: {} assemblies, {} dependencies, signed"),
    ("{} {}: {} ensamblados, {} dependencias, sin firma", "{} {}: {} assemblies, {} dependencies, unsigned"),
    ("{}: {} permisos, {} componentes, {} idiomas", "{}: {} permissions, {} components, {} languages"),
    ("{}: {} DEX, {} clases ({} de la app), {} métodos, APIs sensibles: {}", "{}: {} DEX, {} classes ({} from the app), {} methods, sensitive APIs: {}"),
    ("{} DLLs, {} imports, imphash {}", "{} DLLs, {} imports, imphash {}"),
    ("{} firmas, {} certificados — firmante: {}", "{} signatures, {} certificates — signer: {}"),
    ("{} firmas, {} certificados", "{} signatures, {} certificates"),
    ("{} funciones públicas (selectores), {} bytes de código, usa DELEGATECALL", "{} public functions (selectors), {} code bytes, uses DELEGATECALL"),
    ("{} funciones públicas (selectores), {} bytes de código", "{} public functions (selectors), {} code bytes"),
    ("{} peticiones, {} hosts, {} endpoints, {} en HTTP en claro", "{} requests, {} hosts, {} endpoints, {} over cleartext HTTP"),
    ("{} unidades de compilación DWARF", "{} DWARF compilation units"),
    ("módulo Erlang {}: {} exports, {} imports, {} átomos", "Erlang module {}: {} exports, {} imports, {} atoms"),
    ("módulo Elixir {}: {} exports, {} imports, {} átomos", "Elixir module {}: {} exports, {} imports, {} atoms"),
    ("{} — {} ficheros extraídos en {}, {} hallazgos", "{} — {} files extracted to {}, {} findings"),
    ("{} — {} ficheros extraídos en {}", "{} — {} files extracted to {}"),
    ("{} ficheros JS, {} imports externos, {} rutas, {} endpoints, IPC {}↔{}, {} ajustes inseguros, {} add-ons nativos, Electron {}", "{} JS files, {} external imports, {} routes, {} endpoints, IPC {}↔{}, {} insecure settings, {} native add-ons, Electron {}"),
    ("{} ficheros JS, {} imports externos, {} rutas, {} endpoints, IPC {}↔{}, {} ajustes inseguros, {} add-ons nativos", "{} JS files, {} external imports, {} routes, {} endpoints, IPC {}↔{}, {} insecure settings, {} native add-ons"),
    ("{} {}: {} paquetes, {} conversaciones, {} consultas DNS, {} SNI, {} peticiones HTTP", "{} {}: {} packets, {} conversations, {} DNS queries, {} SNI, {} HTTP requests"),
    ("módulo {} ({}), {} CRCs, firmado", "module {} ({}), {} CRCs, signed"),
    ("módulo {} ({}), {} CRCs, sin firma", "module {} ({}), {} CRCs, unsigned"),
    ("sin firma Authenticode (directorio de seguridad vacío)", "no Authenticode signature (empty security directory)"),
    ("{} {} (sin Authenticode)", "{} {} (no Authenticode)"),
    ("Info.plist {} {} ({} permisos, {} esquemas URL)", "Info.plist {} {} ({} permissions, {} URL schemes)"),
    ("plist binario con {} claves", "binary plist with {} keys"),
    ("plist XML con {} claves", "XML plist with {} keys"),
    ("bundle {} {}", "bundle {} {}"),
    ("web: {} páginas — {}", "website: {} pages — {}"),
    ("instalación: {} ficheros, stack {}", "installation: {} files, stack {}"),
    ("ensamblado .NET {} — {}: {#} tipos, {#} métodos, {#} P/Invoke{}", ".NET assembly {} — {}: {#} types, {#} methods, {#} P/Invoke{}"),
    (", mixto", ", mixed"),
    (", {#} claves privadas PEM", ", {#} PEM private keys"),
    ("{#} bytes sin clasificar", "{#} unclassified bytes"),
    ("desconocida ({})", "unknown ({})"),
    ("completa ({})", "complete ({})"),
    ("parcial ({})", "partial ({})"),
    ("sitios directos", "direct sites"),
    (".dep-v0 presente pero no se pudo descomprimir/parsear", ".dep-v0 present but could not be decompressed/parsed"),
    ("/GS se compila en el código: sin import de __security_check_cookie no se puede confirmar ni descartar", "/GS is compiled into code: without a __security_check_cookie import it can be neither confirmed nor ruled out"),
    ("JADX no está instalado: no se genera Java descompilado (instala jadx y ponlo en el PATH o en REVA_JADX)", "JADX is not installed: no decompiled Java is produced (install jadx and put it on PATH or in REVA_JADX)"),
    ("Reva no ejecuta capturas: revisa y lanza los comandos tú", "Reva does not run captures: review and run the commands yourself"),
    ("TOC con más de 100000 entradas", "TOC with more than 100000 entries"),
    ("algunas entradas del fatbin están comprimidas: no se extraen sus kernels", "some fatbin entries are compressed: their kernels are not extracted"),
    ("algunas regiones requieren herramientas externas no instaladas (ver handoff)", "some regions need external tools that are not installed (see handoff)"),
    ("análisis léxico (expresiones regulares), no AST: código generado dinámicamente u ofuscado puede escapar", "lexical analysis (regular expressions), not an AST: dynamically generated or obfuscated code may escape"),
    ("argumentos y mutabilidad son inferidos de patrones del compilador (solc); los tipos exactos no están en el bytecode", "arguments and mutability are inferred from compiler (solc) patterns; exact types are not in the bytecode"),
    ("el APK no contiene AndroidManifest.xml", "the APK has no AndroidManifest.xml"),
    ("el APK no contiene classes*.dex (¿AAB, split APK o app solo nativa?)", "the APK has no classes*.dex (AAB, split APK or native-only app?)"),
    ("el PYZ usa cifrado (--key): los módulos no se pueden leer sin la clave", "the PYZ is encrypted (--key): modules cannot be read without the key"),
    ("el contenido de los módulos (eszip) no se extrae; se listan especificadores", "module contents (eszip) are not extracted; specifiers are listed"),
    ("el cuerpo no es JSON (formato de crash antiguo o truncado): {}", "the body is not JSON (old or truncated crash format): {}"),
    ("el directorio del PCK está cifrado (AES-256 con la clave de exportación): no se pueden listar los ficheros", "the PCK directory is encrypted (AES-256 with the export key): files cannot be listed"),
    ("el emparejado de funciones es heurístico", "function matching is heuristic"),
    ("el emparejado por firma/parecido es heurístico (ver `method` y `similarity`)", "signature/similarity matching is heuristic (see `method` and `similarity`)"),
    ("el manifiesto declara más ficheros de los que se pudieron leer", "the manifest declares more files than could be read"),
    ("el paquete no contiene .nuspec en la raíz", "the package has no .nuspec at its root"),
    ("existe un fichero -wal: se lee en modo inmutable y los cambios pendientes del WAL no se incluyen", "a -wal file exists: the database is read immutably and pending WAL changes are not included"),
    ("formatos distintos: {} vs {}", "different formats: {} vs {}"),
    ("fuse RunAsNode activo: ELECTRON_RUN_AS_NODE permite ejecutar el binario como Node", "RunAsNode fuse enabled: ELECTRON_RUN_AS_NODE lets the binary run as Node"),
    ("hay ficheros cifrados (.gde o flag de cifrado)", "there are encrypted files (.gde or encryption flag)"),
    ("hay ficheros en app.asar.unpacked: analiza el directorio de la app para incluirlos", "there are files in app.asar.unpacked: analyze the app folder to include them"),
    ("hay imports diferidos (delay-load): no se incluyen en la lista ni en el imphash (igual que pefile)", "there are delay-load imports: they are not included in the list or the imphash (like pefile)"),
    ("la emulación no terminó con normalidad", "emulation did not finish normally"),
    ("la emulación solo está disponible para ARM64", "emulation is only available for ARM64"),
    ("la firma CMS del perfil no se verifica", "the profile CMS signature is not verified"),
    ("la firma del paquete se decodifica pero no se verifica", "the package signature is decoded but not verified"),
    ("la firma se decodifica pero no se verifica criptográficamente ni contra la cadena de confianza", "the signature is decoded but not verified cryptographically nor against the trust chain"),
    ("la tabla de literales no tiene el formato {length,dataIndex} esperado", "the literal table does not have the expected {length,dataIndex} layout"),
    ("la validación es estructural (secciones, tamaños, orden, conteos); no se comprueba el tipado de la pila", "validation is structural (sections, sizes, order, counts); stack typing is not checked"),
    ("las cabeceras de credenciales se muestran truncadas", "credential headers are shown truncated"),
    ("las categorías se asignan por nombre de import/función", "categories are assigned by import/function name"),
    ("las firmas y digests se decodifican pero no se verifican criptográficamente", "signatures and digests are decoded but not cryptographically verified"),
    ("las semillas se eligen por subcadena: revisa las que no pertenezcan a la feature", "seeds are chosen by substring: review those not belonging to the feature"),
    ("llamadas por puntero/indirectas no se cuentan", "pointer/indirect calls are not counted"),
    ("límite de {#} funciones", "limit of {#} functions"),
    ("límite de {#} nodos alcanzado", "limit of {#} nodes reached"),
    ("más de 2.000.000 paquetes: se resumen los primeros", "more than 2,000,000 packets: the first ones are summarized"),
    ("más de 20000 unidades: se muestran las primeras", "more than 20000 units: the first ones are shown"),
    ("ninguna dimensión difiere, pero alguna no se pudo comparar: no se afirma equivalencia", "no dimension differs, but some could not be compared: equivalence is not claimed"),
    ("no es ET_REL: los .ko son objetos reubicables", "not ET_REL: .ko files are relocatable objects"),
    ("no hay .debug_info (binario sin DWARF o con debug info separada)", "no .debug_info (binary without DWARF or with split debug info)"),
    ("no hay métodos ObjC con selector {} (¿Swift puro con @objc renombrado, SwiftUI o selector dinámico?)", "no ObjC methods with selector {} (pure Swift with renamed @objc, SwiftUI or dynamic selector?)"),
    ("no se descompila el código Dart AOT (requiere blutter/reflutter con la versión exacta del SDK)", "Dart AOT code is not decompiled (requires blutter/reflutter with the exact SDK version)"),
    ("no se encontraron firmas v1/v2/v3", "no v1/v2/v3 signatures found"),
    ("no se encontró contenedor fatbin; solo cadenas", "no fatbin container found; strings only"),
    ("no se encontró el registro en código: puede venir de un storyboard/XIB (conexión de Interface Builder)", "no registration found in code: it may come from a storyboard/XIB (Interface Builder connection)"),
    ("no se encontró el snapshot Dart en libapp.so (¿JIT/debug, ofuscado o lib separada?)", "no Dart snapshot found in libapp.so (JIT/debug, obfuscated or separate lib?)"),
    ("no se encontró ruta, pero la búsqueda no fue exhaustiva: no prueba que no exista", "no path found, but the search was not exhaustive: this does not prove none exists"),
    ("no se encontró un dispatcher de selectores (proxy, Vyper con otra forma, o código ofuscado)", "no selector dispatcher found (proxy, Vyper layout or obfuscated code)"),
    ("no se localizaron las definiciones de imágenes", "image definitions could not be located"),
    ("no se localizó el JSON de metadatos (formato eszip binario nuevo); se listan especificadores de módulo encontrados como cadenas", "metadata JSON not found (new binary eszip format); module specifiers found as strings are listed"),
    ("no se pudo abrir con SQLite: {}; solo se muestra la cabecera", "could not open with SQLite: {}; only the header is shown"),
    ("parece bytecode de creación (constructor + runtime); los selectores se buscan en todo el código", "looks like creation bytecode (constructor + runtime); selectors are searched in all code"),
    ("resources.arsc no reconocido", "resources.arsc not recognized"),
    ("resultado de {}: no verificado por Reva", "result from {}: not verified by Reva"),
    ("se analizan {#} de {#} sitios", "{#} of {#} sites analyzed"),
    ("se enumeran desconocidos del análisis estático y de la sesión; lo dinámico requiere captura", "unknowns from static analysis and the session are listed; dynamic behavior requires a capture"),
    ("se leyeron {#} de {#} tensores (lista recortada o truncada)", "{#} of {#} tensors read (list trimmed or truncated)"),
    ("se muestran {#} diferencias", "{#} differences shown"),
    ("sigrok-cli no está instalado: se resume la captura pero no se decodifican protocolos", "sigrok-cli is not installed: the capture is summarized but protocols are not decoded"),
    ("sin .dep-v0: no se compiló con cargo-auditable; las dependencias se infieren de rutas de cadenas", "no .dep-v0: not built with cargo-auditable; dependencies are inferred from string paths"),
    ("sin Dbgi/Abst: no se puede reconstruir el código fuente; solo hay bytecode BEAM", "no Dbgi/Abst: source cannot be reconstructed; only BEAM bytecode"),
    ("sin información de módulos (compilado fuera de un módulo o con -buildvcs=false y GOPATH)", "no module information (built outside a module or with -buildvcs=false and GOPATH)"),
    ("sin libil2cpp.so/GameAssembly.dll no se pueden asociar métodos a direcciones", "without libil2cpp.so/GameAssembly.dll methods cannot be mapped to addresses"),
    ("sin nota .note.gnu.property: IBT/SHSTK no declarados (no se puede afirmar que estén desactivados)", "no .note.gnu.property: IBT/SHSTK not declared (cannot claim they are disabled)"),
    ("sin reensamblado TCP: HTTP/SNI se leen del primer segmento; para disección completa usa TShark", "no TCP reassembly: HTTP/SNI are read from the first segment; use TShark for full dissection"),
    ("sin rutas package: — probablemente compilado con --obfuscate / --split-debug-info", "no package: paths — probably built with --obfuscate / --split-debug-info"),
    ("sin sección .dynamic: binario estático (no hay dependencias dinámicas que listar)", "no .dynamic section: static binary (no dynamic dependencies to list)"),
    ("sin validación de integridad del ASAR: app.asar se puede modificar", "no ASAR integrity validation: app.asar can be modified"),
    ("solo llamadas estáticas: punteros a función, callbacks y mensajes dinámicos pueden añadir rutas", "static calls only: function pointers, callbacks and dynamic messages may add paths"),
    ("solo sitios de llamada directos: llamadas indirectas o por puntero no se incluyen", "direct call sites only: indirect or pointer calls are not included"),
    ("valor ilegible en la clave {}", "unreadable value for key {}"),
    ("versión {} fuera del rango conocido", "version {} outside the known range"),
    ("x86 de 32 bits pasa argumentos por pila: no se reconstruyen", "32-bit x86 passes arguments on the stack: they are not reconstructed"),
    ("{#} tensores con offsets fuera del bloque de datos (fichero truncado o fragmento)", "{#} tensors with offsets outside the data block (truncated file or fragment)"),
    ("{#} unidades no se pudieron leer", "{#} units could not be read"),
    ("{#} métodos con bytecode no recorrido por completo", "{#} methods whose bytecode was not fully walked"),
    ("{#} llamadas/saltos indirectos sin resolver: pueden faltar aristas", "{#} unresolved indirect calls/jumps: edges may be missing"),
    ("{#} llamadas indirectas sin resolver en las funciones exploradas: puede haber rutas no vistas", "{#} unresolved indirect calls in the explored functions: there may be unseen paths"),
    ("{}: tabla virtual (módulo puede no estar disponible)", "{}: virtual table (module may be unavailable)"),
    ("{#} rutas terminan en funciones sin llamantes conocidos (posibles callbacks o código muerto)", "{#} paths end in functions with no known callers (possible callbacks or dead code)"),
    ("{#} ficheros JS de más de 16 MiB no se analizaron", "{#} JS files over 16 MiB were not analyzed"),
    ("{#} bytes sin firma reconocida (posible cifrado, compresión propietaria o código)", "{#} bytes without a recognized signature (possible encryption, proprietary compression or code)"),
    ("{#} de {#} funciones no se decodificaron por completo (SIMD/atómicos/GC o límite de tamaño)", "{#} of {#} functions were not fully decoded (SIMD/atomics/GC or size limit)"),
    ("{#} llamadas indirectas sin resolver", "{#} unresolved indirect calls"),
    ("{#} llamadas indirectas sin resolver: la lista de llamadas puede estar incompleta", "{#} unresolved indirect calls: the callee list may be incomplete"),
    ("{} no se leyó (tamaño)", "{} was not read (size)"),
    ("ensamblado mixto (C++/CLI): el código nativo no se analiza aquí", "mixed-mode assembly (C++/CLI): native code is not analyzed here"),
    ("no es IL-only: exporta funciones nativas vía VTableFixups (DllExport/C++/CLI); los stubs nativos no se analizan aquí", "not IL-only: exports native functions via VTableFixups (DllExport/C++/CLI); native stubs are not analyzed here"),
    ("ReadyToRun: además de IL contiene código nativo precompilado (no se desensambla aquí)", "ReadyToRun: besides IL it contains precompiled native code (not disassembled here)"),
    ("se listan {#} de {#} métodos", "{#} of {#} methods listed"),
    ("{#} sesiones abiertas", "{#} open sessions"),
    ("sesión {} abierta: {} ({})", "session {} opened: {} ({})"),
    ("sesión {} cerrada", "session {} closed"),
    ("{#} de {#} funciones", "{#} of {#} functions"),
    ("{#} de {#} strings", "{#} of {#} strings"),
    ("{#} de {#} nombres", "{#} of {#} names"),
    ("{#} imports, {#} exports", "{#} imports, {#} exports"),
    ("{}: {#} instrucciones, {#} bloques, {#} llamantes, {#} llamadas", "{}: {#} instructions, {#} blocks, {#} callers, {#} callees"),
    ("{}: {#} de {#} instrucciones", "{}: {#} of {#} instructions"),
    ("{#} llamadas a {}", "{#} calls to {}"),
    ("{} llama a {#} destinos", "{} calls {#} targets"),
    ("{#} rutas desde puntos de entrada", "{#} paths from entry points"),
    ("{#} handlers, {#} registros", "{#} handlers, {#} registrations"),
    ("{#} pares emparejados", "{#} matched pairs"),
    ("{#} herramientas, {#} formatos de fichero", "{#} tools, {#} file formats"),
    ("{#}/{#} proveedores disponibles", "{#}/{#} providers available"),
    ("{#} flujos guiados", "{#} guided workflows"),
    ("plan de captura (no se ha ejecutado nada)", "capture plan (nothing was executed)"),
    ("paquete verificado: {#} evidencias íntegras", "bundle verified: {#} intact evidence items"),
    ("{#} evidencias exportadas a {}", "{#} evidence items exported to {}"),
    ("{#} evidencias (integridad {})", "{#} evidence items (integrity {})"),
    ("CIL de {} ({#} coincidencias)", "CIL of {} ({#} matches)"),
    ("{#} métodos coinciden con {}", "{#} methods match {}"),
    ("desensamblado con {}", "disassembled with {}"),
    ("emulación de {}: {}", "emulation of {}: {}"),
    ("cobertura de código", "code coverage"),
    ("{#} tipos de desconocido", "{#} kinds of unknowns"),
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
        assert_eq!(
            with_lang(Lang::Es, || t!("{} funciones", "{} functions", 3)),
            "3 funciones"
        );
        assert_eq!(
            with_lang(Lang::En, || t!("{} funciones", "{} functions", 3)),
            "3 functions"
        );
    }

    #[test]
    fn catalog_templates() {
        let c = Catalog::new(&[
            ("{} rutinas de descifrado XOR", "{} XOR decryption routines"),
            (
                "emulado desde {caller} → \"{}\"",
                "emulated from {} → \"{}\"",
            ),
            ("Tipo", "Type"),
            ("{n} de {total} ({:.1}%)", "{} of {} ({}%)"),
            ("{#} de {#}", "{} of {}"),
        ]);
        assert_eq!(
            c.to_en("3 rutinas de descifrado XOR"),
            "3 XOR decryption routines"
        );
        assert_eq!(
            c.to_en("emulado desde _main+0x40 → \"https://x\""),
            "emulated from _main+0x40 → \"https://x\""
        );
        assert_eq!(c.to_en("Tipo"), "Type");
        assert_eq!(c.to_en("5 de 9 (55.6%)"), "5 of 9 (55.6%)");
        assert_eq!(c.to_en("Tipo · Tipo"), "Type · Type");
        assert_eq!(c.to_en("__text"), "__text");
        assert_eq!(c.to_en("0 de 22"), "0 of 22");
        assert_eq!(c.to_en("Ruta de acceso"), "Ruta de acceso");
    }
}
#[cfg(test)]
mod nested_tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    #[test]
    fn nested() {
        let c = Catalog::new(&[
            ("reva: {}", "reva: {}"),
            (
                "no encuentro '{}' (usa 0x…, un nombre o -[Clase sel])",
                "cannot find '{}' (use 0x…, a name or -[Class sel])",
            ),
        ]);
        assert_eq!(
            c.to_en("reva: no encuentro 'nope' (usa 0x…, un nombre o -[Clase sel])"),
            "reva: cannot find 'nope' (use 0x…, a name or -[Class sel])"
        );
    }
}

#[cfg(test)]
mod long_templates {
    #[test]
    fn summaries() {
        let c = super::messages();
        let s = "5 ficheros JS, 2 imports externos, 3 rutas, 3 endpoints, IPC 3↔4, 3 ajustes inseguros, 1 add-ons nativos, Electron 31.2.0";
        println!("{}", c.to_en(s));
        let d = "ensamblado .NET ClrLoader 1.0.0.0 — .NETFramework,Version=v4.6.1: 6 tipos, 23 métodos, 0 P/Invoke, mixto";
        println!("{}", c.to_en(d));
        assert!(c.to_en(s).starts_with("5 JS files"));
        assert!(c.to_en(d).starts_with(".NET assembly ClrLoader"));
    }
}
