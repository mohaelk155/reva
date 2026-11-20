//! Textos del CLI en inglés: salida (`outln!`) y ayuda (`--help`).
//!
//! La salida se escribe en español y, con `--lang en` / `REVA_LANG=en`, cada
//! línea pasa por este catálogo de plantillas (`{}` = dato que se copia tal cual).

use reva_core::i18n::Catalog;
use std::sync::OnceLock;

const OUT: &[(&str, &str)] = &[
    ("reva: {}", "reva: {}"),
    ("arquitectura desconocida: {}", "unknown architecture: {}"),
    ("Sin metadatos Swift (__swift5_types vacío o ausente).", "No Swift metadata (__swift5_types empty or missing)."),
    ("Tipos Swift: {}   Protocolos: {}   Conformidades: {}", "Swift types: {}   Protocols: {}   Conformances: {}"),
    ("no encuentro la función {}", "function not found: {}"),
    ("indica una dirección/nombre o --all", "give an address/name or --all"),
    ("formato desconocido: {} (md, txt, json, html)", "unknown format: {} (md, txt, json, html)"),
    ("Encryption:   CIFRADO (cryptid={}, off {}, size {})", "Encryption:   ENCRYPTED (cryptid={}, off {}, size {})"),
    ("Sections:     {}  (en {} segmentos)", "Sections:     {}  (in {} segments)"),
    ("relocaciones: {} imports, {} punteros internos", "relocations: {} imports, {} internal pointers"),
    ("    ⚠ sobrescribe métodos de la clase: {}", "    ⚠ overrides class methods: {}"),
    ("@ <sin IMP>", "@ <no IMP>"),
    ("Diagnósticos ({}):", "Diagnostics ({}):"),
    ("  … {} más (usa --json)", "  … {} more (use --json)"),
    ("  (externa)", "  (external)"),
    ("{}  — {} entradas", "{}  — {} entries"),
    ("… {} más (--limit N)", "… {} more (--limit N)"),
    ("fallo al abrir A", "failed to open A"),
    ("no existe: {}", "not found: {}"),
    ("alguna de las direcciones no es una función", "one of the addresses is not a function"),
    ("{} ↔ {} · {}% igual", "{} ↔ {} · {}% identical"),
    ("{} · {} instrucciones · {} ms", "{} · {} instructions · {} ms"),
    ("fin: {}", "end: {}"),
    ("Strings en memoria escrita:", "Strings in written memory:"),
    ("Memoria escrita:", "Written memory:"),
    ("Llamadas a imports:", "Calls to imports:"),
    ("  (no emulada)", "  (not emulated)"),
    ("Últimas instrucciones:", "Last instructions:"),
    ("no encuentro '{}' (usa 0x…, un nombre o -[Clase sel])", "cannot find '{}' (use 0x…, a name or -[Class sel])"),
    ("{} funciones · {} stubs · {} msgSend ({} resueltos a IMP) · cobertura {}% de {} bytes de código ({} huecos)", "{} functions · {} stubs · {} msgSend ({} resolved to IMP) · coverage {}% of {} code bytes ({} gaps)"),
    ("tiempos: {}", "timings: {}"),
    ("semillas+punteros {}", "seeds+pointers {}"),
    ("funciones+CFG {}", "functions+CFG {}"),
    ("cobertura {}", "coverage {}"),
    ("xrefs+nombres {}", "xrefs+names {}"),
    ("  hueco {} (+{})", "  gap {} (+{})"),
    ("{} no pertenece a ninguna función (usa --count N)", "{} does not belong to any function (use --count N)"),
    ("; {}-{}  {} bytes · {} instrucciones · {} bloques · origen: {}", "; {}-{}  {} bytes · {} instructions · {} blocks · source: {}"),
    ("; referencias ({}):", "; references ({}):"),
    ("; llama a: {}", "; calls: {}"),
    ("categoría desconocida: {}", "unknown category: {}"),
    ("  (sin xrefs)", "  (no xrefs)"),
    ("{} strings", "{} strings"),
    ("Referencias HACIA aquí ({}):", "References TO here ({}):"),
    ("Referencias DESDE aquí ({}):", "References FROM here ({}):"),
    ("rango: usa 0xINICIO-0xFIN", "range: use 0xSTART-0xEND"),
    ("dirección inválida: {}", "invalid address: {}"),
    ("indica qué exportar: --prefix, --class, --contains, --range, --function o --all", "choose what to export: --prefix, --class, --contains, --range, --function or --all"),
    ("usa solo un criterio de selección", "use only one selection criterion"),
    ("ninguna función coincide con {}", "no function matches {}"),
    ("exportado {} → {}  ({} raíz + {} dependencias, {} strings, {} imports, {} KB)", "exported {} → {}  ({} root + {} dependencies, {} strings, {} imports, {} KB)"),
    ("  [{}/14] {} hallazgos  {} ms", "  [{}/14] {} findings  {} ms"),
    ("ANALIZANDO: {}", "ANALYZING: {}"),
    ("Dificultad de análisis: {}/10", "Analysis difficulty: {}/10"),
    ("Hallazgos ({}):", "Findings ({}):"),
    ("  (+{} informativos · informe completo con --format html|md|json)", "  (+{} informational · full report with --format html|md|json)"),
    ("formato desconocido: {}", "unknown format: {}"),
    ("informe → {} ({} hallazgos, dificultad {}/10)", "report → {} ({} findings, difficulty {}/10)"),
    ("el script falló:", "the script failed:"),
    ("Módulos cargados: reva, idc, idautils, idaapi. Bloques: línea vacía para terminar. Ctrl+D para salir.", "Loaded modules: reva, idc, idautils, idaapi. Blocks: empty line to finish. Ctrl+D to quit."),
    ("// aviso: {}", "// warning: {}"),
    ("nombre", "name"),
    ("tamaño", "size"),
];

const HELP: &[(&str, &str)] = &[
    ("Reva — análisis estático de binarios (Mach-O)", "Reva — static binary analysis (Mach-O, ELF, PE)"),
    ("Reva — análisis estático de binarios (Mach-O, ELF, PE)", "Reva — static binary analysis (Mach-O, ELF, PE)"),
    ("Idioma de la salida: es (por defecto) o en. También REVA_LANG", "Output language: es (default) or en. Also REVA_LANG"),
    ("Resumen: formato, secciones, dylibs y clases con métodos e IMP", "Summary: format, sections, dylibs and classes with methods and IMPs"),
    ("Segmentos y secciones con permisos, offsets y tamaños", "Segments and sections with protections, offsets and sizes"),
    ("Clases ObjC, categorías y protocolos", "ObjC classes, categories and protocols"),
    ("Tipos Swift (clases, structs, enums con sus campos), protocolos y conformidades", "Swift types (classes, structs, enums with their fields), protocols and conformances"),
    ("Decompila una función a pseudo-C (ARM64). Sin función: todas", "Decompile a function to pseudo-C (ARM64). Without a function: all of them"),
    ("Desenmaraña un símbolo (Swift, C++, MSVC, Rust)", "Demangle a symbol (Swift, C++, MSVC, Rust)"),
    ("Chained fixups / binds resueltos", "Resolved chained fixups / binds"),
    ("Tabla de símbolos", "Symbol table"),
    ("Librerías enlazadas", "Linked libraries"),
    ("Funciones detectadas (con origen, tamaño, llamantes y cobertura)", "Detected functions (source, size, callers and coverage)"),
    ("Desensamblado anotado de una función (o N instrucciones con --count)", "Annotated disassembly of a function (or N instructions with --count)"),
    ("Strings clasificadas con sus referencias", "Classified strings with their references"),
    ("Referencias cruzadas hacia y desde una dirección o nombre", "Cross references to and from an address or name"),
    ("Ejecuta un script Python (API reva + idc/idautils/idaapi compatibles con IDAPython)", "Run a Python script (reva API + IDAPython-compatible idc/idautils/idaapi)"),
    ("Servidor MCP por stdio: Claude (u otro asistente) consulta el binario directamente", "MCP server (stdio or HTTP): Claude or another assistant queries the binary directly"),
    ("Servidor MCP (stdio o HTTP): Claude u otro asistente consulta Reva directamente", "MCP server (stdio or HTTP): Claude or another assistant queries Reva directly"),
    ("Emula una función ARM64 (o, con --call, la llamada de un sitio con sus argumentos reales)", "Emulate an ARM64 function (or, with --call, the call at a site with its real arguments)"),
    ("Compara dos versiones: funciones, strings, clases, claves y constantes", "Compare two versions: functions, strings, classes, keys and constants"),
    ("Consola Python interactiva sobre el binario (o ejecuta `-c código`)", "Interactive Python console on the binary (or run `-c code`)"),
    ("ANALIZAR TODO: las 14 etapas de auditoría y el informe consolidado", "ANALYZE ALL: the 14 audit stages and the consolidated report"),
    ("Stubs de importación y selector stubs", "Import stubs and selector stubs"),
    ("Exporta funciones (+ dependencias) con desensamblado, strings y referencias", "Export functions (+ dependencies) with disassembly, strings and references"),
    ("Fichero Mach-O / fat / dylib", "Mach-O / fat / dylib / ELF / PE file"),
    ("Arquitectura del fat binary (arm64, arm64e, x86_64...)", "Fat binary architecture (arm64, arm64e, x86_64...)"),
    ("Salida JSON", "JSON output"),
    ("Muestra también los type encodings de cada método", "Also show each method's type encodings"),
    ("Solo clases cuyo nombre contenga este texto", "Only classes whose name contains this text"),
    ("Árbol de herencia", "Inheritance tree"),
    ("Solo tipos cuyo nombre contenga este texto", "Only types whose name contains this text"),
    ("Nombre o dirección de la función", "Function name or address"),
    ("Muestra la dirección de origen de cada línea", "Show the source address of each line"),
    ("Símbolos mangled", "Mangled symbols"),
    ("Dirección (0x…) o nombre (`_main`, `-[Clase sel]`, `sub_…`)", "Address (0x…) or name (`_main`, `-[Class sel]`, `sub_…`)"),
    ("Instrucciones lineales en vez de la función entera", "Linear instructions instead of the whole function"),
    ("Todas las funciones del binario", "All functions in the binary"),
    ("Incluye selectores, nombres de clase y type encodings ObjC", "Include ObjC selectors, class names and type encodings"),
    ("Binario a analizar", "Binary to analyze"),
    ("Script .py", ".py script"),
    ("Argumentos para el script (sys.argv[1:])", "Script arguments (sys.argv[1:])"),
    ("Función (nombre o dirección) o, con --call, la dirección de la instrucción BL", "Function (name or address) or, with --call, the address of the BL instruction"),
    ("Argumentos x0..x7: 123, 0x10, \"texto\", hex:de ad, buf:256", "Arguments x0..x7: 123, 0x10, \"text\", hex:de ad, buf:256"),
    ("Versión antigua", "Old version"),
    ("Versión nueva", "New version"),
    ("txt (por defecto, en pantalla), md, html o json", "txt (default, on screen), md, html or json"),
    ("Muestra una función lado a lado (nombre o dirección en A; opcional `:` B)", "Show a function side by side (name or address in A; optional `:` B)"),
    ("md, html, json o txt (por defecto: resumen en pantalla)", "md, html, json or txt (default: summary on screen)"),
    ("Fichero del informe (\"-\" = stdout)", "Report file (\"-\" = stdout)"),
    ("Funciones cuyo nombre empieza por esto (p. ej. \"-[AuthGateViewController\")", "Functions whose name starts with this (e.g. \"-[AuthGateViewController\")"),
    ("Todos los métodos de una clase ObjC (incluye categorías)", "All methods of an ObjC class (categories included)"),
    ("Funciones cuyo nombre contiene el texto", "Functions whose name contains the text"),
    ("Rango de direcciones: 0xINICIO-0xFIN", "Address range: 0xSTART-0xEND"),
    ("Funciones concretas (nombre o dirección); repetible", "Specific functions (name or address); repeatable"),
    ("Todo el binario", "The whole binary"),
    ("Niveles de dependencias a incluir", "Dependency levels to include"),
    ("md, txt, json o html", "md, txt, json or html"),
    ("Fichero de salida (por defecto: <binario>_<selección>.<ext>; \"-\" = stdout)", "Output file (default: <binary>_<selection>.<ext>; \"-\" = stdout)"),
    ("Sin desensamblado (solo índice y referencias)", "No disassembly (index and references only)"),
];

pub fn out() -> &'static Catalog {
    static C: OnceLock<Catalog> = OnceLock::new();
    C.get_or_init(|| {
        let mut c = Catalog::new(OUT);
        c.extend(reva_audit::i18n_en::PAIRS);
        c.extend(reva_core::i18n::MESSAGES_EN);
        c
    })
}

pub fn help() -> &'static Catalog {
    static C: OnceLock<Catalog> = OnceLock::new();
    C.get_or_init(|| Catalog::new(HELP))
}

/// Traduce la ayuda de clap (about de cada subcomando y help de cada argumento).
pub fn localize_help(cmd: clap::Command, extra: &'static [(&'static str, &'static str)]) -> clap::Command {
    let cat = help();
    let tr = |s: &str| -> String {
        let t = cat.to_en(s);
        if t != s {
            return t;
        }
        extra.iter().find(|(es, _)| *es == s).map_or_else(|| s.to_string(), |(_, en)| (*en).to_string())
    };
    fn walk(mut c: clap::Command, tr: &dyn Fn(&str) -> String) -> clap::Command {
        if let Some(a) = c.get_about().map(|a| a.to_string()) {
            c = c.about(tr(&a));
        }
        let ids: Vec<(String, Option<String>)> = c.get_arguments().map(|a| (a.get_id().to_string(), a.get_help().map(|h| h.to_string()))).collect();
        for (id, h) in ids {
            if let Some(h) = h {
                let en = tr(&h);
                c = c.mut_arg(id, move |a| a.help(en));
            }
        }
        let subs: Vec<String> = c.get_subcommands().map(|s| s.get_name().to_string()).collect();
        for s in subs {
            c = c.mut_subcommand(s, |sc| walk(sc, tr));
        }
        c
    }
    walk(cmd, &tr)
}
