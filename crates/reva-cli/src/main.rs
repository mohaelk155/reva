//! `reva`: CLI headless de Reva.
//!
//! ```text
//! reva info     <fichero> [--arch arm64] [--json] [--types]
//! reva sections <fichero>
//! reva classes  <fichero> [--filter Auth] [--tree] [--json]
//! reva fixups   <fichero> [--limit 50] [--json]
//! reva symbols  <fichero> [--filter x] [--imports|--exports]
//! reva dylibs   <fichero>
//! reva functions <fichero> [--filter x] [--json]
//! reva disasm   <fichero> <dirección|nombre> [--count N]
//! reva strings  <fichero> [--filter x] [--category url] [--json]
//! reva xrefs    <fichero> <dirección|nombre>
//! reva stubs    <fichero>
//! reva export   <fichero> [--prefix P | --class C | --contains T | --range A-B | --function N… | --all]
//!               [--depth N] [--format md|txt|json|html] [-o salida]
//! reva audit    <fichero> [--format md|html|json|txt] [-o informe]   (ANALIZAR TODO)
//! reva script   <fichero> <script.py> [args…]     (Python compatible con IDAPython)
//! reva python   <fichero> [-c código]             (consola Python interactiva)
//! reva mcp      [fichero]                          (servidor MCP para Claude)
//! reva emu      <fichero> <función|0xsitio> [args…] [--call] [--steps N]
//! reva diff     <antiguo> <nuevo> [--format txt|md|html|json] [-o informe] [--func A[:B]]
//! reva inspect  <fichero|carpeta> [--kind K] [--json]   (APK, .NET, WASM, firmware, capturas…)
//! reva android | dotnet | web | firmware | capture <ruta> [--json]
//! reva compare  <a> <b> [--behavior] [--func A[:B]]
//! reva trace    <binario> path|build-path|feature|values|ui|graph|unknowns <arg> [--to B]
//! reva evidence <binario> [--export bundle.json]
//! reva mcp      [fichero] [--http --host 127.0.0.1 --port 8765 --allowed-hosts h1,h2]
//! reva setup    [--agent claude-code|…|grok] [--dry-run] [-y] [--plugin carpeta]
//! reva doctor   [--deep]                           (proveedores, herramientas, agentes)
//! reva tools    list|plan|install|uninstall [herramienta] [--approve]
//! reva update   [--apply] [--no-tools]
//! reva run      <programa> [args…] [--steps JSON|@f] [--strace] [--save c.json]
//! reva compare-runs <a.json> <b.json> [--ignore regex]
//! reva browse   <url> [--steps JSON|@f] [--screenshot p.png] [--save-scripts dir]
//! reva adb      devices|info|packages|package|processes|connections|logcat [--package p] [--pull dir]
//! reva frida    [--spawn prog…|--pid N|--name n] [--usb] --objc/--java/--native/--addr …
//! reva external ghidra|ida|hopper <fichero> [--function f] [--decompile-all N]
//! reva bridge   <ida|jeb|nombre|URL> [herramienta] [--args JSON]
//! reva toolbox  wasm2wat|checksec|capinfos|extract_firmware <fichero> [--out dir]
//! reva godot-extract <pck> <carpeta>
//! reva patch    <fichero> --at 0x… --asm ret|return:0|nop… | --bytes HEX [--expect HEX] [-o salida]
//! reva verify   differential|oracle|byte_compare --spec spec.json
//! reva tweak    <binario> --class Clase [--method sel…] [--force sel=YES] [--out dir]
//! reva audit-release-exposure <ruta>
//! reva environment-build web|desktop <captura|app> --out dir [--arch arm64]
//! ```

use clap::{Parser, Subcommand};
use reva_core::Arch;
use reva_macho::commands::Segment;
use reva_macho::fixups::FixupKind;
use reva_macho::image::{Container, MachFile, MachO, Ptr};
use reva_macho::objc::{parse_objc, ObjcMetadata};
use reva_macho::symbols::SymbolKind;
use serde::Serialize;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

/// `println!` que termina en silencio si la salida se cierra (`reva … | head`).
macro_rules! outln {
    () => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stdout().lock());
    }};
    ($($t:tt)*) => {{
        use std::io::Write as _;
        let line = format!($($t)*);
        let line = $crate::i18n_en::out().localize(&line);
        if let Err(e) = writeln!(std::io::stdout().lock(), "{line}") {
            if e.kind() == std::io::ErrorKind::BrokenPipe {
                std::process::exit(0);
            }
        }
    }};
}

/// `eprintln!` con la traducción de la salida (`--lang en`).
macro_rules! errln {
    () => {{
        eprintln!();
    }};
    ($($t:tt)*) => {{
        let line = format!($($t)*);
        eprintln!("{}", $crate::i18n_en::out().localize(&line));
    }};
}

// Después de la macro para que el módulo pueda usar `outln!`.
mod analysis;
mod cmds;
mod i18n_en;
mod lab;
mod python;
mod setup;

#[derive(Parser)]
#[command(
    name = "reva",
    version,
    about = "Reva — análisis estático de binarios (Mach-O, ELF, PE)"
)]
struct Cli {
    /// Idioma de la salida: es (por defecto) o en. También REVA_LANG.
    #[arg(long, global = true, value_name = "es|en")]
    lang: Option<String>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(clap::Args)]
struct Target {
    /// Fichero Mach-O / fat / dylib.
    file: PathBuf,
    /// Arquitectura del fat binary (arm64, arm64e, x86_64...).
    #[arg(long)]
    arch: Option<String>,
    /// Salida JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Subcommand)]
enum Cmd {
    /// Resumen: formato, secciones, dylibs y clases con métodos e IMP.
    Info {
        #[command(flatten)]
        t: Target,
        /// Muestra también los type encodings de cada método.
        #[arg(long)]
        types: bool,
    },
    /// Segmentos y secciones con permisos, offsets y tamaños.
    Sections {
        #[command(flatten)]
        t: Target,
    },
    /// Clases ObjC, categorías y protocolos.
    Classes {
        #[command(flatten)]
        t: Target,
        /// Solo clases cuyo nombre contenga este texto.
        #[arg(long)]
        filter: Option<String>,
        /// Árbol de herencia.
        #[arg(long)]
        tree: bool,
    },
    /// Tipos Swift (clases, structs, enums con sus campos), protocolos y conformidades.
    Swift {
        #[command(flatten)]
        t: Target,
        /// Solo tipos cuyo nombre contenga este texto.
        #[arg(long)]
        filter: Option<String>,
    },
    /// Decompila una función a pseudo-C (ARM64). Sin función: todas.
    Decompile {
        #[command(flatten)]
        t: Target,
        /// Nombre o dirección de la función.
        func: Option<String>,
        /// Muestra la dirección de origen de cada línea.
        #[arg(long)]
        addrs: bool,
    },
    /// Desenmaraña un símbolo (Swift, C++, MSVC, Rust).
    Demangle {
        /// Símbolos mangled.
        #[arg(required = true)]
        names: Vec<String>,
    },
    /// Chained fixups / binds resueltos.
    Fixups {
        #[command(flatten)]
        t: Target,
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
    /// Tabla de símbolos.
    Symbols {
        #[command(flatten)]
        t: Target,
        #[arg(long)]
        filter: Option<String>,
        #[arg(long)]
        imports: bool,
        #[arg(long)]
        exports: bool,
    },
    /// Librerías enlazadas.
    Dylibs {
        #[command(flatten)]
        t: Target,
    },
    /// Funciones detectadas (con origen, tamaño, llamantes y cobertura).
    Functions {
        #[command(flatten)]
        t: Target,
        #[arg(long)]
        filter: Option<String>,
    },
    /// Desensamblado anotado de una función (o N instrucciones con --count).
    Disasm {
        #[command(flatten)]
        t: Target,
        /// Dirección (0x…) o nombre (`_main`, `-[Clase sel]`, `sub_…`).
        #[arg(allow_hyphen_values = true, required_unless_present = "all")]
        what: Option<String>,
        /// Instrucciones lineales en vez de la función entera.
        #[arg(long)]
        count: Option<usize>,
        /// Todas las funciones del binario.
        #[arg(long)]
        all: bool,
    },
    /// Strings clasificadas con sus referencias.
    Strings {
        #[command(flatten)]
        t: Target,
        #[arg(long)]
        filter: Option<String>,
        /// url, domain, path, format, base64, entropy, selector, class, type, error, text
        #[arg(long)]
        category: Option<String>,
        /// Incluye selectores, nombres de clase y type encodings ObjC.
        #[arg(long)]
        all: bool,
    },
    /// Referencias cruzadas hacia y desde una dirección o nombre.
    Xrefs {
        #[command(flatten)]
        t: Target,
        #[arg(allow_hyphen_values = true)]
        what: String,
    },
    /// Ejecuta un script Python (API reva + idc/idautils/idaapi compatibles con IDAPython).
    Script {
        /// Binario a analizar.
        file: PathBuf,
        /// Script .py.
        script: PathBuf,
        /// Argumentos para el script (sys.argv[1:]).
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
        #[arg(long)]
        arch: Option<String>,
    },
    /// Servidor MCP por stdio: Claude (u otro asistente) consulta el binario directamente.
    Mcp {
        file: Option<PathBuf>,
        #[arg(long)]
        arch: Option<String>,
        /// Transporte HTTP (streamable HTTP en /mcp) en vez de stdio.
        #[arg(long)]
        http: bool,
        /// Interfaz de escucha (por defecto solo loopback).
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value_t = 8765)]
        port: u16,
        /// Hosts permitidos (obligatorio fuera de loopback), separados por comas.
        #[arg(long, value_delimiter = ',')]
        allowed_hosts: Vec<String>,
        /// Token obligatorio (Authorization: Bearer); también REVA_MCP_TOKEN.
        #[arg(long)]
        token: Option<String>,
        /// Permite (en HTTP) las herramientas que ejecutan programas o instalan software.
        #[arg(long)]
        allow_exec: bool,
    },
    /// Inspecciona cualquier fichero o carpeta (APK, .NET, WASM, firmware, capturas, Electron…).
    Inspect {
        path: PathBuf,
        /// Fuerza el formato (ver `reva inspect --list x`).
        #[arg(long)]
        kind: Option<String>,
        /// Lista los formatos disponibles.
        #[arg(long)]
        list: bool,
        #[arg(long)]
        json: bool,
        /// Sin recortar listas largas.
        #[arg(long)]
        full: bool,
    },
    /// Análisis Android (APK/DEX): manifiesto, DEX, APIs sensibles, JNI; --method para un método.
    Android {
        path: PathBuf,
        #[arg(long, allow_hyphen_values = true)]
        method: Option<String>,
        /// Descompila con JADX (si está instalado) a esta carpeta.
        #[arg(long)]
        jadx: Option<PathBuf>,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        full: bool,
    },
    /// Ensamblado .NET: metadatos, P/Invoke, deps nativas; --method para el CIL.
    Dotnet {
        path: PathBuf,
        #[arg(long)]
        method: Option<String>,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        full: bool,
    },
    /// App JavaScript/Electron (carpeta, app.asar o .js).
    Web {
        path: PathBuf,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        full: bool,
    },
    /// Firmware: regiones, entropía, handoff; --extract para extraer.
    Firmware {
        path: PathBuf,
        #[arg(long)]
        extract: Option<PathBuf>,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        full: bool,
    },
    /// Capturas: pcap/pcapng, HAR, SAZ, sigrok, strace, Procmon CSV (--tshark para estadísticas extra).
    Capture {
        path: PathBuf,
        #[arg(long)]
        tshark: bool,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        full: bool,
    },
    /// Plan de captura de proceso acotada (no ejecuta nada).
    CapturePlan {
        target: String,
        #[arg(long, default_value = "linux")]
        platform: String,
        #[arg(long, default_value_t = 60)]
        seconds: u32,
        #[arg(long, value_delimiter = ',')]
        focus: Vec<String>,
        #[arg(long)]
        json: bool,
    },
    /// Compara dos artefactos (o, con --behavior, dos binarios nativos por comportamiento).
    Compare {
        a: PathBuf,
        b: PathBuf,
        #[arg(long)]
        kind: Option<String>,
        /// Cambios de comportamiento entre dos binarios nativos.
        #[arg(long)]
        behavior: bool,
        /// Compara dos funciones: A[:B].
        #[arg(long)]
        func: Option<String>,
        #[arg(long)]
        arch: Option<String>,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        full: bool,
    },
    /// Trazas sobre un binario nativo: path, build-path, feature, values, ui, graph, unknowns.
    Trace {
        file: PathBuf,
        /// path | build-path | feature | values | ui | graph | unknowns
        mode: String,
        /// Origen/objetivo/consulta según el modo.
        #[arg(allow_hyphen_values = true)]
        what: Option<String>,
        /// Destino (modo path).
        #[arg(long, allow_hyphen_values = true)]
        to: Option<String>,
        #[arg(long, default_value_t = 3)]
        depth: usize,
        /// Sin emulación (modo values).
        #[arg(long)]
        no_emu: bool,
        #[arg(long)]
        arch: Option<String>,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        full: bool,
    },
    /// Evidencias guardadas de un fichero (y exportación a JSON).
    Evidence {
        file: PathBuf,
        #[arg(long)]
        arch: Option<String>,
        #[arg(long)]
        export: Option<PathBuf>,
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// Proveedores externos (IDA, Ghidra, Hopper, Rizin, objdump) y herramientas opcionales.
    Providers {
        #[arg(long)]
        json: bool,
    },
    /// Configura Reva como servidor MCP en tus agentes (Claude Code, Claude Desktop, Cursor, Codex, Gemini CLI, Grok Build).
    Setup {
        /// Solo este agente (claude-code, claude-desktop, cursor, codex, gemini, grok).
        #[arg(long)]
        agent: Vec<String>,
        /// Genera el plugin de Claude Code (marketplace + plugin con MCP y skill) en esta carpeta.
        #[arg(long)]
        plugin: Option<PathBuf>,
        /// Muestra los cambios sin escribir nada.
        #[arg(long)]
        dry_run: bool,
        /// No pide confirmación.
        #[arg(long, short = 'y')]
        yes: bool,
    },
    /// Diagnóstico: proveedores (Ghidra, IDA, Hopper, JEB…), herramientas, capacidades en vivo y agentes.
    Doctor {
        /// Pruebas reales (Ghidra headless).
        #[arg(long)]
        deep: bool,
        #[arg(long)]
        json: bool,
    },
    /// Herramientas gestionadas en ~/.reva/tools: list | plan | install | uninstall.
    Tools {
        /// list | plan | install | uninstall
        #[arg(default_value = "list")]
        action: String,
        tool: Option<String>,
        /// Aprobación explícita (herramientas comerciales como Hopper).
        #[arg(long)]
        approve: bool,
        #[arg(long)]
        json: bool,
    },
    /// Actualiza Reva y las herramientas gestionadas (por defecto solo comprueba).
    Update {
        /// Aplica las actualizaciones.
        #[arg(long)]
        apply: bool,
        /// No mira las herramientas.
        #[arg(long)]
        no_tools: bool,
        #[arg(long)]
        json: bool,
    },
    /// Ejecuta un programa acotado (PTY) y observa salida, interacciones, ficheros y syscalls.
    Run {
        program: String,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
        /// Pasos de interacción en JSON (o @fichero): [{"expect":"Nombre:","send_line":"kabra"}]
        #[arg(long)]
        steps: Option<String>,
        /// Sin PTY (tuberías).
        #[arg(long)]
        no_pty: bool,
        #[arg(long, default_value_t = 30)]
        timeout: u64,
        /// Carpetas a vigilar (por defecto, el directorio de trabajo).
        #[arg(long)]
        watch: Vec<PathBuf>,
        /// Directorio de trabajo.
        #[arg(long)]
        cwd: Option<PathBuf>,
        /// Observa syscalls con strace (Linux).
        #[arg(long)]
        strace: bool,
        /// Guarda la captura (JSON) para compare-runs.
        #[arg(long)]
        save: Option<PathBuf>,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        full: bool,
    },
    /// Compara dos capturas de `reva run --save`.
    CompareRuns {
        a: PathBuf,
        b: PathBuf,
        /// Regex de líneas a ignorar.
        #[arg(long)]
        ignore: Vec<String>,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        full: bool,
    },
    /// Analiza una web en vivo con Chrome/Edge headless (estructura, red, cookies, consola, hallazgos).
    Browse {
        url: String,
        /// Interacciones en JSON (o @fichero): [{"fill":"#user","text":"x"},{"click":"#login"}]
        #[arg(long)]
        steps: Option<String>,
        #[arg(long)]
        screenshot: Option<PathBuf>,
        #[arg(long)]
        save_scripts: Option<PathBuf>,
        #[arg(long, default_value_t = 45)]
        timeout: u64,
        #[arg(long)]
        proxy: Option<String>,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        full: bool,
    },
    /// Dispositivos Android por adb: devices | info | packages | package | processes | connections | logcat.
    Adb {
        #[arg(default_value = "devices")]
        action: String,
        #[arg(long)]
        package: Option<String>,
        #[arg(long)]
        serial: Option<String>,
        /// Copia los APK del paquete a esta carpeta.
        #[arg(long)]
        pull: Option<PathBuf>,
        /// Incluye apps del sistema.
        #[arg(long)]
        all: bool,
        #[arg(long, default_value_t = 500)]
        lines: usize,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        full: bool,
    },
    /// Traza con Frida: hooks ObjC/Java/nativos/direcciones con argumentos y retorno.
    Frida {
        /// Programa (y argumentos) a lanzar, o identificador de app con --usb.
        #[arg(long, num_args = 1.., allow_hyphen_values = true)]
        spawn: Vec<String>,
        #[arg(long)]
        pid: Option<u64>,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        usb: bool,
        #[arg(long)]
        remote: Option<String>,
        #[arg(long, allow_hyphen_values = true)]
        objc: Vec<String>,
        #[arg(long)]
        java: Vec<String>,
        #[arg(long)]
        native: Vec<String>,
        #[arg(long)]
        addr: Vec<String>,
        #[arg(long)]
        backtrace: bool,
        #[arg(long, default_value_t = 10)]
        seconds: u64,
        #[arg(long)]
        stdin: Option<String>,
        /// JavaScript adicional.
        #[arg(long)]
        script: Option<PathBuf>,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        full: bool,
    },
    /// Analiza con Ghidra, IDA o Hopper headless (funciones, imports, strings y descompilación).
    External {
        /// ghidra | ida | hopper
        provider: String,
        file: PathBuf,
        #[arg(long, allow_hyphen_values = true)]
        function: Option<String>,
        #[arg(long, default_value_t = 0)]
        decompile_all: usize,
        /// Procesador de Ghidra (p. ej. "x86:LE:16:Real Mode").
        #[arg(long)]
        processor: Option<String>,
        #[arg(long)]
        no_cache: bool,
        #[arg(long, default_value_t = 1800)]
        timeout: u64,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        full: bool,
    },
    /// Puente a otro servidor MCP de RE (IDA, JEB, Ghidra MCP…): lista o ejecuta sus herramientas.
    Bridge {
        bridge: String,
        tool: Option<String>,
        /// Argumentos JSON (o @fichero).
        #[arg(long)]
        args: Option<String>,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        full: bool,
    },
    /// Herramientas opcionales: wasm2wat | checksec | capinfos | extract_firmware | apktool_decode.
    Toolbox {
        tool: String,
        path: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long, default_value = "auto")]
        engine: String,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        full: bool,
    },
    /// Extrae los ficheros de un PCK de Godot.
    GodotExtract {
        path: PathBuf,
        out: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Parchea un binario en un fichero nuevo (nop, ret, return:V, jmp/call, bytes).
    Patch {
        file: PathBuf,
        /// Dirección virtual.
        #[arg(long)]
        at: Option<String>,
        /// Offset en el fichero.
        #[arg(long)]
        offset: Option<u64>,
        /// nop | nops:N | ret | return:V | jmp:0x… | call:0x…
        #[arg(long)]
        asm: Option<String>,
        #[arg(long)]
        bytes: Option<String>,
        #[arg(long)]
        expect: Option<String>,
        /// Varios parches en JSON (o @fichero).
        #[arg(long)]
        patches: Option<String>,
        #[arg(long, short = 'o')]
        output: Option<PathBuf>,
        #[arg(long)]
        arch: Option<String>,
        #[arg(long)]
        in_place: bool,
        #[arg(long)]
        json: bool,
    },
    /// Verifica una reconstrucción: differential | oracle | byte_compare (parámetros en --spec).
    Verify {
        mode: String,
        /// JSON (o @fichero) con los parámetros de reva_verify_reconstruction.
        #[arg(long)]
        spec: String,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        full: bool,
    },
    /// Genera un proyecto Theos/Logos con %hook tipados para una clase ObjC del binario.
    Tweak {
        file: PathBuf,
        #[arg(long)]
        class: String,
        #[arg(long = "method", allow_hyphen_values = true)]
        methods: Vec<String>,
        /// selector=VALOR (fuerza el retorno).
        #[arg(long)]
        force: Vec<String>,
        #[arg(long)]
        bundle: Vec<String>,
        #[arg(long, default_value = "rootless")]
        scheme: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        arch: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Qué expone una release: source maps, símbolos, secretos, .git/.env, rutas y hosts internos.
    #[command(name = "audit-release-exposure")]
    AuditReleaseExposure {
        path: PathBuf,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        full: bool,
    },
    /// Entorno reproducible para agentes: web (HAR/mitmproxy) o desktop (app Linux con noVNC).
    #[command(name = "environment-build")]
    EnvironmentBuild {
        /// web | desktop
        kind: String,
        path: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        arch: Option<String>,
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Emula una función ARM64 (o, con --call, la llamada de un sitio con sus argumentos reales).
    Emu {
        file: PathBuf,
        /// Función (nombre o dirección) o, con --call, la dirección de la instrucción BL.
        target: String,
        /// Argumentos x0..x7: 123, 0x10, "texto", hex:de ad, buf:256
        #[arg(allow_hyphen_values = true)]
        args: Vec<String>,
        #[arg(long)]
        call: bool,
        #[arg(long, default_value_t = 2_000_000)]
        steps: u64,
        #[arg(long)]
        arch: Option<String>,
    },
    /// Compara dos versiones: funciones, strings, clases, claves y constantes.
    Diff {
        /// Versión antigua.
        a: PathBuf,
        /// Versión nueva.
        b: PathBuf,
        /// txt (por defecto, en pantalla), md, html o json.
        #[arg(long)]
        format: Option<String>,
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Muestra una función lado a lado (nombre o dirección en A; opcional `:` B).
        #[arg(long)]
        func: Option<String>,
        #[arg(long)]
        arch: Option<String>,
    },
    /// Consola Python interactiva sobre el binario (o ejecuta `-c código`).
    Python {
        file: PathBuf,
        #[arg(short = 'c')]
        code: Option<String>,
        #[arg(long)]
        arch: Option<String>,
    },
    /// ANALIZAR TODO: las 14 etapas de auditoría y el informe consolidado.
    Audit {
        #[command(flatten)]
        t: Target,
        /// md, html, json o txt (por defecto: resumen en pantalla).
        #[arg(long)]
        format: Option<String>,
        /// Fichero del informe ("-" = stdout).
        #[arg(short, long)]
        output: Option<std::path::PathBuf>,
    },
    /// Stubs de importación y selector stubs.
    Stubs {
        #[command(flatten)]
        t: Target,
    },
    /// Exporta funciones (+ dependencias) con desensamblado, strings y referencias.
    Export {
        #[command(flatten)]
        t: Target,
        /// Funciones cuyo nombre empieza por esto (p. ej. "-[AuthGateViewController").
        #[arg(long, allow_hyphen_values = true)]
        prefix: Option<String>,
        /// Todos los métodos de una clase ObjC (incluye categorías).
        #[arg(long)]
        class: Option<String>,
        /// Funciones cuyo nombre contiene el texto.
        #[arg(long, allow_hyphen_values = true)]
        contains: Option<String>,
        /// Rango de direcciones: 0xINICIO-0xFIN.
        #[arg(long)]
        range: Option<String>,
        /// Funciones concretas (nombre o dirección); repetible.
        #[arg(long = "function", allow_hyphen_values = true)]
        functions: Vec<String>,
        /// Todo el binario.
        #[arg(long)]
        all: bool,
        /// Niveles de dependencias a incluir.
        #[arg(long, default_value_t = 1)]
        depth: u32,
        /// md, txt, json o html.
        #[arg(long, default_value = "md")]
        format: String,
        /// Fichero de salida (por defecto: <binario>_<selección>.<ext>; "-" = stdout).
        #[arg(short, long)]
        output: Option<std::path::PathBuf>,
        /// Sin desensamblado (solo índice y referencias).
        #[arg(long)]
        no_disasm: bool,
    },
}

/// Idioma pedido en la línea de órdenes (`--lang en`, `--lang=en`) o `REVA_LANG`.
fn lang_from_args() -> reva_core::i18n::Lang {
    let args: Vec<String> = std::env::args().collect();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--lang" {
            if let Some(l) = it.next().and_then(|v| reva_core::i18n::Lang::parse(v)) {
                return l;
            }
        } else if let Some(v) = a.strip_prefix("--lang=") {
            if let Some(l) = reva_core::i18n::Lang::parse(v) {
                return l;
            }
        }
    }
    reva_core::i18n::Lang::from_env()
}

fn main() -> ExitCode {
    use clap::{CommandFactory, FromArgMatches};
    let lang = lang_from_args();
    reva_core::i18n::set_global(lang);
    let mut cmd = Cli::command();
    if lang == reva_core::i18n::Lang::En {
        cmd = i18n_en::localize_help(cmd, &[]);
    }
    let cli = match Cli::from_arg_matches(&cmd.get_matches()) {
        Ok(c) => c,
        Err(e) => e.exit(),
    };
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            errln!("reva: {e}");
            ExitCode::FAILURE
        }
    }
}

pub(crate) type R<T> = Result<T, String>;

fn load(t: &Target) -> R<Vec<u8>> {
    std::fs::read(&t.file).map_err(|e| format!("{}: {e}", t.file.display()))
}

fn with_image<F: FnOnce(&MachFile, &MachO) -> R<()>>(t: &Target, f: F) -> R<()> {
    let data = load(t)?;
    let file = MachFile::open(&data).map_err(|e| e.to_string())?;
    let arch = match &t.arch {
        Some(a) => Some(Arch::parse(a).ok_or_else(|| format!("arquitectura desconocida: {a}"))?),
        None => None,
    };
    let img = file.image(arch).map_err(|e| e.to_string())?;
    f(&file, &img)
}

fn with_analysis<F: FnOnce(&MachO, &reva_analysis::Analysis) -> R<()>>(t: &Target, f: F) -> R<()> {
    with_image(t, |_, img| {
        let objc = parse_objc(img);
        let a = reva_analysis::analyze(img, &objc);
        f(img, &a)
    })
}

pub(crate) fn print_json<T: Serialize>(v: &T) -> R<()> {
    let s = serde_json::to_string_pretty(v).map_err(|e| e.to_string())?;
    let mut out = std::io::stdout().lock();
    match writeln!(out, "{s}") {
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => std::process::exit(0),
        r => r.map_err(|e| e.to_string()),
    }
}

fn run(cli: Cli) -> R<()> {
    match cli.cmd {
        Cmd::Info { t, types } => with_image(&t, |file, img| {
            let objc = parse_objc(img);
            if t.json {
                print_json(&InfoJson::build(file, img, &objc))
            } else {
                print_info(file, img, &objc, types);
                Ok(())
            }
        }),
        Cmd::Sections { t } => with_image(&t, |_, img| {
            if t.json {
                return print_json(&img.segments);
            }
            print_sections(img);
            Ok(())
        }),
        Cmd::Classes { t, filter, tree } => with_image(&t, |_, img| {
            let mut objc = parse_objc(img);
            if let Some(f) = &filter {
                objc.classes.retain(|c| c.name.contains(f.as_str()));
                objc.categories
                    .retain(|c| c.class_name.contains(f.as_str()) || c.name.contains(f.as_str()));
            }
            if t.json {
                return print_json(&objc);
            }
            if tree {
                print_tree(&objc);
            } else {
                print_classes(&objc, true);
            }
            Ok(())
        }),
        Cmd::Swift { t, filter } => with_analysis(&t, |_, a| {
            let mut md = a.swift.clone();
            if let Some(f) = &filter {
                md.types.retain(|x| x.full_name.contains(f.as_str()));
            }
            if t.json {
                return print_json(&md);
            }
            if md.is_empty() {
                outln!("Sin metadatos Swift (__swift5_types vacío o ausente).");
                return Ok(());
            }
            outln!(
                "Tipos Swift: {}   Protocolos: {}   Conformidades: {}\n",
                md.types.len(),
                md.protocols.len(),
                md.conformances.len()
            );
            for ty in &md.types {
                outln!(
                    "// {:#x}{}",
                    ty.address,
                    ty.access_function
                        .map(|f| format!("  accessor {f:#x}"))
                        .unwrap_or_default()
                );
                outln!(
                    "{}\n",
                    ty.declaration_with(|va| a
                        .demangled
                        .get(&va)
                        .or_else(|| a.names.get(&va))
                        .cloned())
                );
            }
            for p in &md.protocols {
                outln!("protocol {}  // {:#x}", p.full_name, p.address);
            }
            for (ty, p, wt) in &md.conformances {
                outln!(
                    "extension {ty}: {p}  // witness table {}",
                    wt.map(|w| format!("{w:#x}")).unwrap_or_else(|| "-".into())
                );
            }
            Ok(())
        }),
        Cmd::Decompile { t, func, addrs } => with_analysis(&t, |img, a| {
            let targets: Vec<u64> = match &func {
                Some(q) => {
                    let va = a
                        .resolve(q)
                        .or_else(|| u64::from_str_radix(q.trim_start_matches("0x"), 16).ok())
                        .ok_or_else(|| format!("no encuentro la función {q}"))?;
                    vec![va]
                }
                None => a
                    .functions
                    .iter()
                    .filter(|f| f.thunk_to.is_none())
                    .map(|f| f.start)
                    .collect(),
            };
            let mut all = Vec::new();
            for va in targets {
                match reva_decomp::decompile(img, a, va) {
                    Ok(d) => {
                        if t.json {
                            all.push(d);
                            continue;
                        }
                        for l in &d.lines {
                            if addrs {
                                match l.addr {
                                    Some(x) => outln!("{x:>12x}  {}", l.text),
                                    None => outln!("{:>12}  {}", "", l.text),
                                }
                            } else {
                                outln!("{}", l.text);
                            }
                        }
                        for w in &d.warnings {
                            outln!("// aviso: {w}");
                        }
                        outln!();
                    }
                    Err(e) => outln!("// {va:#x}: {e}\n"),
                }
            }
            if t.json {
                return print_json(&all);
            }
            Ok(())
        }),
        Cmd::Demangle { names } => {
            for n in &names {
                outln!(
                    "{}",
                    reva_analysis::demangle::demangle(n).unwrap_or_else(|| n.clone())
                );
            }
            Ok(())
        }
        Cmd::Fixups { t, limit } => with_image(&t, |_, img| print_fixups(img, limit, t.json)),
        Cmd::Symbols {
            t,
            filter,
            imports,
            exports,
        } => with_image(&t, |_, img| {
            if exports {
                let e: Vec<_> = img
                    .exports
                    .iter()
                    .filter(|e| filter.as_ref().is_none_or(|f| e.name.contains(f.as_str())))
                    .collect();
                if t.json {
                    return print_json(&e);
                }
                for x in e {
                    outln!(
                        "{:>18}  {}",
                        x.address
                            .map(|a| format!("{a:#x}"))
                            .unwrap_or_else(|| "re-export".into()),
                        x.name
                    );
                }
                return Ok(());
            }
            let syms: Vec<_> = img
                .symbols
                .iter()
                .filter(|s| !imports || s.kind == SymbolKind::Undefined)
                .filter(|s| filter.as_ref().is_none_or(|f| s.name.contains(f.as_str())))
                .collect();
            if t.json {
                return print_json(&syms);
            }
            for s in syms {
                let lib = s
                    .lib_ordinal
                    .and_then(|o| img.library_name(o))
                    .map(|l| format!("  ({l})"))
                    .unwrap_or_default();
                outln!(
                    "{:#018x}  {:<9}  {}{lib}",
                    s.address,
                    format!("{:?}", s.kind).to_lowercase(),
                    s.name
                );
            }
            Ok(())
        }),
        Cmd::Functions { t, filter } => with_analysis(&t, |img, a| {
            analysis::functions(img, a, filter.as_deref(), t.json)
        }),
        Cmd::Disasm {
            t,
            what,
            count,
            all,
        } => with_analysis(&t, |img, a| match (all, what) {
            (true, _) => analysis::disasm_all(img, a, t.json),
            (false, Some(w)) => analysis::disasm(img, a, &w, count, t.json),
            (false, None) => Err("indica una dirección/nombre o --all".into()),
        }),
        Cmd::Strings {
            t,
            filter,
            category,
            all,
        } => with_analysis(&t, |img, a| {
            analysis::strings(img, a, filter.as_deref(), category.as_deref(), all, t.json)
        }),
        Cmd::Xrefs { t, what } => {
            with_analysis(&t, |img, a| analysis::xrefs(img, a, &what, t.json))
        }
        Cmd::Export {
            t,
            prefix,
            class,
            contains,
            range,
            functions,
            all,
            depth,
            format,
            output,
            no_disasm,
        } => {
            let selection = analysis::selection(prefix, class, contains, range, functions, all)?;
            let fmt = reva_export::Format::parse(&format)
                .ok_or_else(|| format!("formato desconocido: {format} (md, txt, json, html)"))?;
            let file_name = t
                .file
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            with_image(&t, |_, img| {
                let objc = parse_objc(img);
                let a = reva_analysis::analyze(img, &objc);
                analysis::export(
                    img, &objc, &a, &file_name, selection, depth, fmt, output, !no_disasm,
                )
            })
        }
        Cmd::Script {
            file,
            script,
            args,
            arch,
        } => python::script(&file, arch.as_deref(), &script, &args),
        Cmd::Mcp {
            file,
            arch,
            http,
            host,
            port,
            allowed_hosts,
            token,
            allow_exec,
        } => {
            let lang = reva_core::i18n::current();
            if http {
                reva_mcp::http::serve(reva_mcp::http::Config {
                    host,
                    port,
                    allowed_hosts,
                    lang,
                    file,
                    arch,
                    token,
                    allow_exec,
                })
            } else {
                reva_mcp::serve_stdio(file.as_deref(), arch.as_deref(), lang)
            }
        }
        Cmd::Inspect {
            path,
            kind,
            list,
            json,
            full,
        } => cmds::inspect(&path, kind.as_deref(), list, json, full),
        Cmd::Android {
            path,
            method,
            jadx,
            json,
            full,
        } => cmds::android(&path, method.as_deref(), jadx.as_deref(), json, full),
        Cmd::Dotnet {
            path,
            method,
            json,
            full,
        } => cmds::dotnet(&path, method.as_deref(), json, full),
        Cmd::Web { path, json, full } => cmds::show(&reva_web::analyze_path(&path)?, json, full),
        Cmd::Firmware {
            path,
            extract,
            json,
            full,
        } => cmds::firmware(&path, extract.as_deref(), json, full),
        Cmd::Capture {
            path,
            tshark,
            json,
            full,
        } => cmds::capture(&path, tshark, json, full),
        Cmd::CapturePlan {
            target,
            platform,
            seconds,
            focus,
            json,
        } => cmds::capture_plan(&target, &platform, seconds, &focus, json),
        Cmd::Compare {
            a,
            b,
            kind,
            behavior,
            func,
            arch,
            json,
            full,
        } => cmds::compare(
            &a,
            &b,
            kind.as_deref(),
            behavior,
            func.as_deref(),
            arch.as_deref(),
            json,
            full,
        ),
        Cmd::Trace {
            file,
            mode,
            what,
            to,
            depth,
            no_emu,
            arch,
            json,
            full,
        } => cmds::trace(
            &file,
            arch.as_deref(),
            &mode,
            what.as_deref(),
            to.as_deref(),
            depth,
            !no_emu,
            json,
            full,
        ),
        Cmd::Evidence {
            file,
            arch,
            export,
            limit,
        } => cmds::evidence(&file, arch.as_deref(), export.as_deref(), limit),
        Cmd::Providers { json } => cmds::providers(json),
        Cmd::Setup {
            agent,
            plugin,
            dry_run,
            yes,
        } => match plugin {
            Some(dir) => setup::plugin(&dir),
            None => setup::run(&agent, dry_run, yes),
        },
        Cmd::Doctor { deep, json } => lab::doctor(deep, json),
        Cmd::Tools { action, tool, approve, json } => lab::tool("reva_manage_tools", serde_json::json!({ "action": action, "tool": tool, "approve": approve }), json, true),
        Cmd::Update { apply, no_tools, json } => lab::tool("reva_update", serde_json::json!({ "check_only": !apply, "tools": !no_tools }), json, true),
        Cmd::Run { program, args, steps, no_pty, timeout, watch, cwd, strace, save, json, full } => {
            let steps = lab::json_arg(steps.as_deref())?;
            let mut a = serde_json::json!({ "program": program, "args": args, "pty": !no_pty, "timeout_s": timeout, "trace_syscalls": strace,
                "watch": watch.iter().map(|w| lab::abs(w)).collect::<Vec<_>>(), "cwd": cwd.map(|c| lab::abs(&c)).unwrap_or_else(|| std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default()) });
            if let (false, Some(o)) = (steps.is_null(), a.as_object_mut()) {
                o.insert("steps".into(), steps);
            }
            lab::run(a, save.as_deref(), json, full)
        }
        Cmd::CompareRuns { a, b, ignore, json, full } => lab::compare_runs(&a, &b, &ignore, json, full),
        Cmd::Browse { url, steps, screenshot, save_scripts, timeout, proxy, json, full } => {
            let steps = lab::json_arg(steps.as_deref())?;
            let mut a = serde_json::json!({ "url": url, "timeout_s": timeout, "proxy": proxy, "screenshot": screenshot.map(|p| lab::abs(&p)), "save_scripts": save_scripts.map(|p| lab::abs(&p)) });
            if let (false, Some(o)) = (steps.is_null(), a.as_object_mut()) {
                o.insert("steps".into(), steps);
            }
            lab::tool("reva_analyze_website_live", a, json, full)
        }
        Cmd::Adb { action, package, serial, pull, all, lines, json, full } => lab::tool("reva_android_device", serde_json::json!({ "action": action, "package": package, "serial": serial, "pull_to": pull.map(|p| lab::abs(&p)), "third_party": !all, "lines": lines }), json, full),
        Cmd::Frida { spawn, pid, name, usb, remote, objc, java, native, addr, backtrace, seconds, stdin, script, json, full } => {
            let script = match script {
                Some(p) => Some(std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?),
                None => None,
            };
            lab::tool("reva_frida_trace", serde_json::json!({ "spawn": spawn, "pid": pid, "name": name, "usb": usb, "remote": remote, "objc": objc, "java": java, "native": native, "addresses": addr, "backtrace": backtrace, "seconds": seconds, "stdin": stdin.map(|s| s.replace("\\n", "\n")), "script": script }), json, full)
        }
        Cmd::External { provider, file, function, decompile_all, processor, no_cache, timeout, json, full } => lab::tool("reva_external_analyze", serde_json::json!({ "provider": provider, "path": lab::abs(&file), "function": function, "decompile_all": decompile_all, "processor": processor, "use_cache": !no_cache, "timeout_s": timeout }), json, full),
        Cmd::Bridge { bridge, tool, args, json, full } => {
            let a = lab::json_arg(args.as_deref())?;
            lab::tool("reva_external_bridge", serde_json::json!({ "bridge": bridge, "tool": tool, "arguments": if a.is_null() { serde_json::json!({}) } else { a } }), json, full)
        }
        Cmd::Toolbox { tool, path, out, engine, json, full } => lab::tool("reva_toolbox", serde_json::json!({ "tool": tool, "path": lab::abs(&path), "out": out.map(|p| lab::abs(&p)), "engine": engine }), json, full),
        Cmd::GodotExtract { path, out, json } => lab::tool("reva_extract_godot_pck", serde_json::json!({ "path": lab::abs(&path), "out": lab::abs(&out) }), json, false),
        Cmd::Patch { file, at, offset, asm, bytes, expect, patches, output, arch, in_place, json } => {
            let mut list = lab::json_arg(patches.as_deref())?;
            if list.is_null() {
                list = serde_json::json!([{ "address": at, "offset": offset, "asm": asm, "bytes": bytes, "expect": expect }]);
            }
            lab::tool("reva_patch_binary", serde_json::json!({ "path": lab::abs(&file), "patches": list, "output": output.map(|p| p.to_string_lossy().into_owned()), "arch": arch, "in_place": in_place }), json, true)
        }
        Cmd::Verify { mode, spec, json, full } => {
            let mut a = lab::json_arg(Some(&spec))?;
            if !a.is_object() {
                return Err("--spec debe ser un objeto JSON".into());
            }
            if let Some(o) = a.as_object_mut() {
                o.insert("mode".into(), serde_json::json!(mode));
            }
            lab::tool("reva_verify_reconstruction", a, json, full)
        }
        Cmd::Tweak { file, class, methods, force, bundle, scheme, name, out, arch, json } => {
            let force: serde_json::Map<String, serde_json::Value> = force.iter().filter_map(|f| f.split_once('=').map(|(k, v)| (k.to_string(), serde_json::json!(v)))).collect();
            lab::tweak(&file, arch.as_deref(), serde_json::json!({ "class": class, "methods": methods, "force_return": force, "filter_bundles": bundle, "scheme": scheme, "name": name, "out_dir": lab::abs(&out) }), json, true)
        }
        Cmd::AuditReleaseExposure { path, json, full } => lab::tool("reva_audit_release_exposure", serde_json::json!({ "path": lab::abs(&path) }), json, full),
        Cmd::EnvironmentBuild { kind, path, out, arch, host, json } => lab::tool("reva_build_environment", serde_json::json!({ "kind": kind, "path": lab::abs(&path), "out_dir": lab::abs(&out), "arch": arch, "host": host }), json, true),
        Cmd::Emu {
            file,
            target,
            args,
            call,
            steps,
            arch,
        } => emu_cmd(&file, arch.as_deref(), &target, &args, call, steps),
        Cmd::Diff {
            a,
            b,
            format,
            output,
            func,
            arch,
        } => diff_cmd(
            &a,
            &b,
            arch.as_deref(),
            format.as_deref(),
            output,
            func.as_deref(),
        ),
        Cmd::Python { file, code, arch } => python::repl(&file, arch.as_deref(), code.as_deref()),
        Cmd::Audit { t, format, output } => {
            let file_name = t
                .file
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            with_image(&t, |_, img| {
                let objc = parse_objc(img);
                let a = reva_analysis::analyze(img, &objc);
                analysis::audit(img, &objc, &a, &file_name, format.as_deref(), output)
            })
        }
        Cmd::Stubs { t } => with_analysis(&t, |_, a| {
            if t.json {
                return print_json(&a.stubs);
            }
            for s in &a.stubs {
                outln!(
                    "{:#x}  {:<14} {}",
                    s.address,
                    format!("{:?}", s.kind).to_lowercase(),
                    s.name
                );
            }
            Ok(())
        }),
        Cmd::Dylibs { t } => with_image(&t, |_, img| {
            if t.json {
                return print_json(&img.dylibs);
            }
            for (i, d) in img.dylibs.iter().enumerate() {
                outln!(
                    "{:>3}  {:<8} {}  (current {}, compat {})",
                    i + 1,
                    format!("{:?}", d.kind).to_lowercase(),
                    d.name,
                    d.current_version,
                    d.compatibility_version
                );
            }
            Ok(())
        }),
    }
}

// ----------------------------------------------------------------------
// info
// ----------------------------------------------------------------------

fn container_line(file: &MachFile, img: &MachO) -> String {
    match &file.container {
        Container::Thin => format!("{}  (thin)", img.arch()),
        Container::Fat { slices } => {
            let all: Vec<String> = slices.iter().map(|s| s.arch.to_string()).collect();
            format!(
                "{}  (fat, {} slices: {})",
                img.arch(),
                slices.len(),
                all.join(", ")
            )
        }
    }
}

fn print_info(file: &MachFile, img: &MachO, objc: &ObjcMetadata, types: bool) {
    let h = &img.header;
    outln!("Architecture: {}", container_line(file, img));
    if img.format == reva_macho::Format::MachO {
        outln!(
            "File type:    {}   flags: {}",
            h.filetype.name(),
            h.flag_names().join(" ")
        );
    } else {
        outln!("File type:    {}", img.kind_label);
    }
    if let Some(id) = &img.id_dylib {
        outln!("Install name: {}  ({})", id.name, id.current_version);
    }
    if let Some(u) = &img.uuid {
        outln!("UUID:         {u}");
    }
    if let Some(b) = &img.build {
        let tools: Vec<String> = b.tools.iter().map(|(n, v)| format!("{n} {v}")).collect();
        outln!(
            "Platform:     {} {} (SDK {}){}",
            b.platform,
            b.minos,
            b.sdk,
            if tools.is_empty() {
                String::new()
            } else {
                format!("  [{}]", tools.join(", "))
            }
        );
    } else if let Some((p, v)) = &img.min_version {
        outln!("Platform:     {p} {v}");
    }
    if let Some(e) = img.entry {
        outln!("Entry point:  {e:#x}");
    }
    match img.encryption {
        Some(e) if e.cryptid != 0 => outln!(
            "Encryption:   CIFRADO (cryptid={}, off {:#x}, size {:#x})",
            e.cryptid,
            e.cryptoff,
            e.cryptsize
        ),
        Some(_) => outln!("Encryption:   no (cryptid=0)"),
        None => {}
    }
    outln!("Fixups:       {}", fixup_summary(img));
    outln!(
        "Sections:     {}  (en {} segmentos)",
        img.section_count(),
        img.segments.len()
    );
    outln!(
        "Symbols:      {}  ({} exports, {} imports, {} function starts)",
        img.symbols.len(),
        img.exports.len(),
        img.symbols
            .iter()
            .filter(|s| s.kind == SymbolKind::Undefined)
            .count(),
        img.function_starts.len()
    );
    if !img.dylibs.is_empty() {
        outln!("Dylibs:       {}", img.dylibs.len());
        for d in &img.dylibs {
            outln!("    {}", d.name);
        }
    }
    if let Some(ii) = &objc.image_info {
        if ii.swift_version != 0 {
            outln!("Swift:        ABI version {}", ii.swift_version);
        }
    }
    outln!();
    print_classes(objc, types);
    print_diagnostics(img, objc);
}

fn fixup_summary(img: &MachO) -> String {
    match &img.chained {
        Some(ch) => {
            let mut fmts: Vec<&str> = ch.segments.iter().map(|s| s.pointer_format_name).collect();
            fmts.dedup();
            format!(
                "chained ({}): {} rebases, {} binds, {} imports",
                fmts.join(", "),
                ch.rebase_count(),
                ch.bind_count(),
                ch.imports.len()
            )
        }
        None if img.format != reva_macho::Format::MachO => format!(
            "relocaciones: {} imports, {} punteros internos",
            img.binds.len(),
            img.relocs.len()
        ),
        None if !img.binds.is_empty() => format!("dyld_info opcodes: {} binds", img.binds.len()),
        None => "ninguno".into(),
    }
}

fn print_classes(objc: &ObjcMetadata, types: bool) {
    outln!(
        "Classes: {}   Categories: {}   Protocols: {}   Methods: {}",
        objc.classes.len(),
        objc.categories.len(),
        objc.protocols.len(),
        objc.total_methods()
    );
    for c in &objc.classes {
        let sup = c
            .superclass
            .as_deref()
            .map(|s| {
                format!(
                    " : {s}{}",
                    if c.superclass_external { " (ext)" } else { "" }
                )
            })
            .unwrap_or_default();
        let mut tags = Vec::new();
        if c.is_swift {
            tags.push("swift");
        }
        if c.non_lazy {
            tags.push("+load");
        }
        if c.uses_relative_methods {
            tags.push("relative-methods");
        }
        if c.has_cxx_structors {
            tags.push("c++");
        }
        let tags = if tags.is_empty() {
            String::new()
        } else {
            format!("  [{}]", tags.join(", "))
        };
        outln!("  {}{sup} ({} methods){tags}", c.name, c.method_count());
        if !c.protocols.is_empty() {
            outln!("    <{}>", c.protocols.join(", "));
        }
        let width = c
            .all_methods()
            .map(|(_, m)| m.name.len())
            .max()
            .unwrap_or(0)
            .max(20);
        for (k, m) in c.all_methods() {
            print_method(k, m, width, types);
        }
        for iv in &c.ivars {
            outln!(
                "    ivar {:<width$} {:<14} off={}",
                iv.name,
                iv.type_encoding,
                iv.offset
                    .map(|o| format!("{o:#x}"))
                    .unwrap_or_else(|| "?".into())
            );
        }
        for p in &c.properties {
            outln!("    @property {:<width$} {}", p.name, p.attributes);
        }
    }
    for cat in &objc.categories {
        let ext = if cat.class_external { " (ext)" } else { "" };
        outln!(
            "  {}({}){ext}  [category, {} methods]",
            cat.class_name,
            cat.name,
            cat.instance_methods.len() + cat.class_methods.len()
        );
        let width = cat
            .all_methods()
            .map(|(_, m)| m.name.len())
            .max()
            .unwrap_or(0)
            .max(20);
        for (k, m) in cat.all_methods() {
            print_method(k, m, width, types);
        }
        if !cat.overrides.is_empty() {
            outln!(
                "    ⚠ sobrescribe métodos de la clase: {}",
                cat.overrides.join(", ")
            );
        }
    }
    for p in &objc.protocols {
        let req = p.methods.iter().filter(|m| m.required).count();
        outln!(
            "  @protocol {} ({} required, {} optional)",
            p.name,
            req,
            p.methods.len() - req
        );
    }
}

fn print_method(kind: char, m: &reva_macho::objc::ObjcMethod, width: usize, types: bool) {
    let imp = match (m.imp, &m.imp_import) {
        (Some(a), _) => format!("@ {a:#X}"),
        (None, Some(i)) => format!("@ {i}"),
        _ => "@ <sin IMP>".into(),
    };
    if types {
        outln!("    {kind} {:<width$} {imp:<14} {}", m.name, m.types);
    } else {
        outln!("    {kind} {:<width$} {imp}", m.name);
    }
}

fn print_diagnostics(img: &MachO, objc: &ObjcMetadata) {
    let all: Vec<_> = img
        .diag
        .items
        .iter()
        .chain(objc.diag.items.iter())
        .collect();
    if all.is_empty() {
        return;
    }
    outln!("\nDiagnósticos ({}):", all.len());
    for d in all.iter().take(40) {
        outln!("  {d}");
    }
    if all.len() > 40 {
        outln!("  … {} más (usa --json)", all.len() - 40);
    }
}

// ----------------------------------------------------------------------
// sections / tree / fixups
// ----------------------------------------------------------------------

fn print_sections(img: &MachO) {
    for s in &img.segments {
        outln!(
            "{:<16} vm {:#012x}-{:#012x}  file {:#010x}+{:#x}  {}/{}",
            s.segname,
            s.vmaddr,
            s.vmaddr.saturating_add(s.vmsize),
            s.fileoff,
            s.filesize,
            Segment::prot_string(s.initprot),
            Segment::prot_string(s.maxprot)
        );
        for x in &s.sections {
            outln!(
                "    {:<18} {:#012x}  size {:#8x}  off {:#8x}  align 2^{:<2} {}",
                x.sectname,
                x.addr,
                x.size,
                x.offset,
                x.align,
                x.kind_name()
            );
        }
    }
}

fn print_tree(objc: &ObjcMetadata) {
    let mut children: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut roots = Vec::new();
    let local: std::collections::HashSet<&str> =
        objc.classes.iter().map(|c| c.name.as_str()).collect();
    for c in &objc.classes {
        match &c.superclass {
            Some(s) => {
                children.entry(s.clone()).or_default().push(c.name.clone());
                if !local.contains(s.as_str()) && !roots.contains(s) {
                    roots.push(s.clone());
                }
            }
            None => roots.push(c.name.clone()),
        }
    }
    fn rec(
        n: &str,
        depth: usize,
        ch: &BTreeMap<String, Vec<String>>,
        local: &std::collections::HashSet<&str>,
        guard: &mut Vec<String>,
    ) {
        if guard.iter().any(|g| g == n) || depth > 64 {
            return;
        }
        let ext = if local.contains(n) { "" } else { "  (externa)" };
        outln!("{}{n}{ext}", "  ".repeat(depth));
        guard.push(n.to_string());
        if let Some(k) = ch.get(n) {
            for c in k {
                rec(c, depth + 1, ch, local, guard);
            }
        }
        guard.pop();
    }
    for r in roots {
        rec(&r, 0, &children, &local, &mut Vec::new());
    }
}

#[derive(Serialize)]
struct FixupRow {
    location: String,
    section: String,
    raw: String,
    kind: &'static str,
    target: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pac: Option<String>,
}

fn print_fixups(img: &MachO, limit: usize, json: bool) -> R<()> {
    let mut rows = Vec::new();
    if let Some(ch) = &img.chained {
        for f in &ch.fixups {
            let section = img
                .section_containing(f.location)
                .map(|s| s.full_name())
                .unwrap_or_default();
            let (kind, target, pac) = match f.kind {
                FixupKind::Rebase { target, pac } => {
                    let name = img
                        .symbol_name_at(target & 0x00ff_ffff_ffff_ffff)
                        .map(|n| format!("  {n}"))
                        .unwrap_or_default();
                    ("rebase", format!("{target:#x}{name}"), pac)
                }
                FixupKind::Bind { pac, .. } => {
                    let t = match img.ptr(f.location) {
                        Ptr::Import {
                            name,
                            library,
                            addend,
                        } => {
                            let a = if addend != 0 {
                                format!(" + {addend:#x}")
                            } else {
                                String::new()
                            };
                            format!("{name}{a}  ({})", library.unwrap_or_default())
                        }
                        other => format!("{other:?}"),
                    };
                    ("bind", t, pac)
                }
            };
            rows.push(FixupRow {
                location: format!("{:#x}", f.location),
                section,
                raw: format!("{:#018x}", f.raw),
                kind,
                target,
                pac: pac.map(|p| {
                    format!(
                        "{:?} div={:#06x}{}",
                        p.key,
                        p.diversity,
                        if p.addr_div { " addr" } else { "" }
                    )
                }),
            });
        }
    } else {
        for b in &img.binds {
            rows.push(FixupRow {
                location: format!("{:#x}", b.location),
                section: img
                    .section_containing(b.location)
                    .map(|s| s.full_name())
                    .unwrap_or_default(),
                raw: String::new(),
                kind: "bind",
                target: format!(
                    "{}  ({})",
                    b.symbol,
                    img.library_name(b.lib_ordinal).unwrap_or_default()
                ),
                pac: None,
            });
        }
    }
    if json {
        return print_json(&rows);
    }
    outln!("{}  — {} entradas", fixup_summary(img), rows.len());
    if let Some(ch) = &img.chained {
        for s in &ch.segments {
            outln!(
                "  {:<14} {}  page_size={:#x} pages={}",
                s.segment,
                s.pointer_format_name,
                s.page_size,
                s.page_count
            );
        }
    }
    for r in rows.iter().take(limit) {
        let pac = r
            .pac
            .as_ref()
            .map(|p| format!("  [PAC {p}]"))
            .unwrap_or_default();
        outln!(
            "{:>12}  {:<34} {:<7} {}{pac}",
            r.location,
            r.section,
            r.kind,
            r.target
        );
    }
    if rows.len() > limit {
        outln!("… {} más (--limit N)", rows.len() - limit);
    }
    Ok(())
}

// ----------------------------------------------------------------------
// JSON de `info`
// ----------------------------------------------------------------------

#[derive(Serialize)]
struct InfoJson<'a> {
    container: &'a Container,
    arch: String,
    header: &'a reva_macho::header::MachHeader,
    uuid: &'a Option<String>,
    id_dylib: &'a Option<reva_macho::commands::DylibRef>,
    build: &'a Option<reva_macho::commands::BuildVersion>,
    encryption: &'a Option<reva_macho::commands::EncryptionInfo>,
    entry: Option<u64>,
    fixup_style: reva_macho::FixupStyle,
    segments: &'a [Segment],
    dylibs: &'a [reva_macho::commands::DylibRef],
    objc: &'a ObjcMetadata,
    diagnostics: Vec<&'a reva_core::Diagnostic>,
}

impl<'a> InfoJson<'a> {
    fn build(file: &'a MachFile, img: &'a MachO, objc: &'a ObjcMetadata) -> Self {
        InfoJson {
            container: &file.container,
            arch: img.arch().to_string(),
            header: &img.header,
            uuid: &img.uuid,
            id_dylib: &img.id_dylib,
            build: &img.build,
            encryption: &img.encryption,
            entry: img.entry,
            fixup_style: img.fixup_style,
            segments: &img.segments,
            dylibs: &img.dylibs,
            objc,
            diagnostics: img
                .diag
                .items
                .iter()
                .chain(objc.diag.items.iter())
                .collect(),
        }
    }
}

fn diff_cmd(
    a: &std::path::Path,
    b: &std::path::Path,
    arch: Option<&str>,
    format: Option<&str>,
    output: Option<PathBuf>,
    func: Option<&str>,
) -> R<()> {
    let t0 = std::time::Instant::now();
    let (sa, sb) = std::thread::scope(|sc| {
        let h = sc.spawn(|| reva_engine::Session::open(a, arch));
        let sb = reva_engine::Session::open(b, arch);
        (
            h.join().unwrap_or_else(|_| Err("fallo al abrir A".into())),
            sb,
        )
    });
    let (sa, sb) = (sa?, sb?);
    let (pa, pb) = (sa.p(), sb.p());
    let side_a = reva_diff::Side {
        img: &pa.img,
        objc: &pa.objc,
        an: &pa.an,
        file: sa.file_name.clone(),
    };
    let side_b = reva_diff::Side {
        img: &pb.img,
        objc: &pb.objc,
        an: &pb.an,
        file: sb.file_name.clone(),
    };
    if let Some(q) = func {
        let (qa, qb) = q.split_once(':').unwrap_or((q, q));
        let find = |s: &reva_engine::Session, q: &str| -> R<u64> {
            let an = &s.p().an;
            let v = q
                .strip_prefix("0x")
                .and_then(|h| u64::from_str_radix(h, 16).ok())
                .or_else(|| an.resolve(q));
            v.ok_or_else(|| format!("no existe: {q}"))
        };
        let (va, vb) = (find(&sa, qa)?, find(&sb, qb)?);
        let sbs = reva_diff::side_by_side(&side_a, va, &side_b, vb)
            .ok_or("alguna de las direcciones no es una función")?;
        outln!(
            "{} ↔ {} · {:.1}% igual",
            sbs.name_a,
            sbs.name_b,
            sbs.similarity * 100.0
        );
        for r in &sbs.rows {
            let mark = match r.status {
                "same" => ' ',
                "changed" => '~',
                "added" => '+',
                _ => '-',
            };
            let l =
                r.a.as_ref()
                    .map(|x| format!("{} {}", &x.addr[2..], x.text))
                    .unwrap_or_default();
            let rr =
                r.b.as_ref()
                    .map(|x| format!("{} {}", &x.addr[2..], x.text))
                    .unwrap_or_default();
            outln!("{mark} {:<60.60} │ {}", l, rr);
        }
        return Ok(());
    }
    let r = reva_diff::diff(&side_a, &side_b);
    let fmt = format.unwrap_or("txt");
    let text = reva_diff::render(&r, fmt)?;
    match output {
        Some(p) if p.as_os_str() != "-" => {
            std::fs::write(&p, text).map_err(|e| format!("{}: {e}", p.display()))?;
            errln!(
                "diff → {} ({:.0} ms)",
                p.display(),
                t0.elapsed().as_secs_f64() * 1000.0
            );
        }
        _ => outln!("{text}"),
    }
    Ok(())
}

fn emu_cmd(
    file: &std::path::Path,
    arch: Option<&str>,
    target: &str,
    args: &[String],
    call: bool,
    steps: u64,
) -> R<()> {
    let s = reva_engine::Session::open(file, arch)?;
    let p = if call {
        serde_json::json!({ "ea": target, "max_steps": steps })
    } else {
        let an = &s.p().an;
        let ea = target
            .strip_prefix("0x")
            .and_then(|h| u64::from_str_radix(h, 16).ok())
            .or_else(|| an.resolve(target))
            .ok_or_else(|| format!("no existe: {target}"))?;
        serde_json::json!({ "ea": ea, "args": args, "max_steps": steps })
    };
    let v = reva_engine::rpc::call(&s, if call { "emulate_call" } else { "emulate" }, &p)?;
    let g = |k: &str| v.get(k).cloned().unwrap_or_default();
    outln!(
        "{} · {} instrucciones · {:.1} ms",
        if g("ok").as_bool() == Some(true) {
            "OK"
        } else {
            reva_core::i18n::tr("PARADA", "STOPPED")
        },
        g("steps"),
        g("ms").as_f64().unwrap_or(0.0)
    );
    outln!("fin: {}", g("stop").as_str().unwrap_or(""));
    outln!(
        "x0 = {} ({}){}",
        g("x0").as_str().unwrap_or(""),
        g("x0_dec"),
        g("x0_string")
            .as_str()
            .map(|s| format!("  → \"{s}\""))
            .unwrap_or_default()
    );
    for a in g("args").as_array().into_iter().flatten() {
        outln!("  {}", a.as_str().unwrap_or(""));
    }
    let strings = g("strings");
    if let Some(ss) = strings.as_array().filter(|a| !a.is_empty()) {
        outln!("\nStrings en memoria escrita:");
        for x in ss {
            outln!(
                "  {}  \"{}\"",
                x.get(0).and_then(|v| v.as_str()).unwrap_or(""),
                x.get(1).and_then(|v| v.as_str()).unwrap_or("")
            );
        }
    }
    if let Some(ws) = g("writes").as_array().filter(|a| !a.is_empty()) {
        outln!("\nMemoria escrita:");
        for w in ws.iter().take(20) {
            outln!(
                "  {} [{}] {} bytes: {}",
                w["addr"].as_str().unwrap_or(""),
                w["region"].as_str().unwrap_or(""),
                w["len"],
                w["hex"].as_str().unwrap_or("")
            );
        }
    }
    if let Some(cs) = g("calls").as_array().filter(|a| !a.is_empty()) {
        outln!("\nLlamadas a imports:");
        for c in cs.iter().take(30) {
            outln!(
                "  {} {}(x0={}, x1={}) → {}{}",
                c["at"].as_str().unwrap_or(""),
                c["name"].as_str().unwrap_or(""),
                c["x0"].as_str().unwrap_or(""),
                c["x1"].as_str().unwrap_or(""),
                c["ret"].as_str().unwrap_or(""),
                if c["emulated"].as_bool() == Some(true) {
                    ""
                } else {
                    "  (no emulada)"
                }
            );
        }
    }
    if let Some(t) = g("trace").as_array().filter(|a| !a.is_empty()) {
        outln!("\nÚltimas instrucciones:");
        for x in t
            .iter()
            .rev()
            .take(12)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            outln!("  {}", x.as_str().unwrap_or(""));
        }
    }
    Ok(())
}
