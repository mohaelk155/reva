//! Textos del CLI en inglés: salida (`outln!`) y ayuda (`--help`).
//!
//! La salida se escribe en español y, con `--lang en` / `REVA_LANG=en`, cada
//! línea pasa por este catálogo de plantillas (`{}` = dato que se copia tal cual).

use reva_core::i18n::Catalog;
use std::sync::OnceLock;

const OUT: &[(&str, &str)] = &[
    // --- iteración 11
    ("No se detectó ningún agente (Claude Code, Claude Desktop, Cursor, Codex, Gemini CLI, Grok Build). Usa --agent para forzarlo.", "No agent detected (Claude Code, Claude Desktop, Cursor, Codex, Gemini CLI, Grok Build). Use --agent to force one."),
    ("Reva {} — {} ({}/{})", "Reva {} — {} ({}/{})"),
    ("motor nativo: ok · carpeta: {} (¡sin permiso de escritura!)", "native engine: ok · folder: {} (not writable!)"),
    ("motor nativo: ok · carpeta: {}", "native engine: ok · folder: {}"),
    ("no instalado — {}", "not installed — {}"),
    ("en vivo: PTY ✓ · syscalls {} · navegador {} · adb {} · Frida {}", "live: PTY ✓ · syscalls {} · browser {} · adb {} · Frida {}"),
    ("puente MCP {}: {} ({})", "MCP bridge {}: {} ({})"),
    ("agentes con Reva: ninguno (ejecuta `reva setup`)", "agents with Reva: none (run `reva setup`)"),
    ("agentes con Reva: {}", "agents with Reva: {}"),
    ("evidencia: {}", "evidence: {}"),
    ("cobertura: {} ({})", "coverage: {} ({})"),
    ("captura guardada en {}", "capture saved to {}"),
    ("── salida ({#} líneas, últimas 40) ──", "── output ({#} lines, last 40) ──"),
    ("── salida ({#} líneas) ──", "── output ({#} lines) ──"),
    ("── ficheros ──", "── files ──"),
    ("  red   {}", "  net   {}"),
    ("  ! paso {}: {} ({})", "  ! step {}: {} ({})"),
    ("escrito {}", "written {}"),
    ("Plugin listo. En Claude Code: /plugin marketplace add {} y después /plugin install reva@reva", "Plugin ready. In Claude Code: /plugin marketplace add {} then /plugin install reva@reva"),
    ("cobertura: {}", "coverage: {}"),
    ("completa", "complete"),
    ("parcial", "partial"),
    ("desconocida", "unknown"),
    ("ubicaciones con evidencia: {#}", "locations with evidence: {#}"),
    ("  límite [{}]: {}", "  limit [{}]: {}"),
    ("{#} evidencias exportadas a {}", "{#} evidence items exported to {}"),
    ("sin evidencias guardadas (usa reva trace o el servidor MCP)", "no stored evidence (use reva trace or the MCP server)"),
    ("veredicto: {}", "verdict: {}"),
    ("{#} cambios de comportamiento", "{#} behavior changes"),
    ("{#} diferencias", "{#} differences"),
    ("{#} rutas", "{#} paths"),
    ("{#} semillas, {#} funciones", "{#} seeds, {#} functions"),
    ("{#} sitios de llamada", "{#} call sites"),
    ("{#} handlers", "{#} handlers"),
    ("{#} nodos, {#} aristas", "{#} nodes, {#} edges"),
    ("{#} tipos de desconocido", "{#} kinds of unknowns"),
    ("Plan de captura de {} ({}, {#} s) — no se ejecuta nada", "Capture plan for {} ({}, {#} s) — nothing is executed"),
    ("Después: reva capture <fichero>", "Afterwards: reva capture <file>"),
    ("No se detectó ningún agente (Claude Code, Claude Desktop, Cursor, Codex, Gemini CLI). Usa --agent para forzarlo.", "No agent detected (Claude Code, Claude Desktop, Cursor, Codex, Gemini CLI). Use --agent to force one."),
    ("✓ {}: ya configurado ({})", "✓ {}: already configured ({})"),
    ("✓ {}: skill al día ({})", "✓ {}: skill up to date ({})"),
    ("● {}: skill → {}", "● {}: skill → {}"),
    ("Nada que cambiar.", "Nothing to change."),
    ("--dry-run: no se ha escrito nada.", "--dry-run: nothing was written."),
    ("Cancelado.", "Cancelled."),
    ("escrito {} (copia: {})", "written {} (backup: {})"),
    ("creado {}", "created {}"),
    ("Listo. Reinicia el agente para que cargue el servidor MCP «reva».", "Done. Restart the agent so it loads the «reva» MCP server."),
    ("¿Aplicar estos cambios? [s/N]", "Apply these changes? [y/N]"),
    ("{} ({}) — {#} ficheros extraídos en {}", "{} ({}) — {#} files extracted to {}"),
    ("{}: {#} DEX, {#} clases ({#} de la app), {#} métodos, APIs sensibles: {}", "{}: {#} DEX, {#} classes ({#} from the app), {#} methods, sensitive APIs: {}"),
    ("firmware {#} bytes: {#} regiones ({}), {#}/{#} bloques de alta entropía{}", "firmware {#} bytes: {#} regions ({}), {#}/{#} high-entropy blocks{}"),
    ("{#} ficheros JS, {#} imports externos, {#} rutas, {#} endpoints, IPC {#}↔{#}, {#} ajustes inseguros, {#} add-ons nativos{}", "{#} JS files, {#} external imports, {#} routes, {#} endpoints, IPC {#}↔{#}, {#} insecure settings, {#} native add-ons{}"),
    ("{#} peticiones, {#} hosts, {#} endpoints, {#} en HTTP en claro", "{#} requests, {#} hosts, {#} endpoints, {#} over cleartext HTTP"),
    ("módulo wasm válido: {#} imports, {#} exports, {#} funciones ({#} decodificadas)", "valid wasm module: {#} imports, {#} exports, {#} functions ({#} decoded)"),
    ("módulo wasm con errores: {#} imports, {#} exports, {#} funciones ({#} decodificadas)", "wasm module with errors: {#} imports, {#} exports, {#} functions ({#} decoded)"),
    ("método no encontrado: {}", "method not found: {}"),
    ("el modo {} necesita un argumento", "mode {} needs an argument"),
    ("falta --to", "missing --to"),
    ("no es una captura reconocida (pcap/pcapng, HAR, SAZ, sigrok, strace, Procmon CSV)", "not a recognized capture (pcap/pcapng, HAR, SAZ, sigrok, strace, Procmon CSV)"),
    ("formato no reconocido: usa --kind o el análisis nativo (reva info/audit)", "unrecognized format: use --kind or native analysis (reva info/audit)"),
    ("Reva MCP (HTTP) en http://{}:{#}/mcp", "Reva MCP (HTTP) at http://{}:{#}/mcp"),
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
    // --- iteración 11
    ("Configura Reva como servidor MCP en tus agentes (Claude Code, Claude Desktop, Cursor, Codex, Gemini CLI, Grok Build)", "Configure Reva as an MCP server in your agents (Claude Code, Claude Desktop, Cursor, Codex, Gemini CLI, Grok Build)"),
    ("Solo este agente (claude-code, claude-desktop, cursor, codex, gemini, grok)", "Only this agent (claude-code, claude-desktop, cursor, codex, gemini, grok)"),
    ("Genera el plugin de Claude Code (marketplace + plugin con MCP y skill) en esta carpeta", "Write the Claude Code plugin (marketplace + plugin with MCP and skill) into this folder"),
    ("Token obligatorio (Authorization: Bearer); también REVA_MCP_TOKEN", "Required token (Authorization: Bearer); also REVA_MCP_TOKEN"),
    ("Permite (en HTTP) las herramientas que ejecutan programas o instalan software", "Allow (over HTTP) the tools that run programs or install software"),
    ("Diagnóstico: proveedores (Ghidra, IDA, Hopper, JEB…), herramientas, capacidades en vivo y agentes", "Diagnostics: providers (Ghidra, IDA, Hopper, JEB…), tools, live capabilities and agents"),
    ("Pruebas reales (Ghidra headless)", "Real tests (Ghidra headless)"),
    ("Herramientas gestionadas en ~/.reva/tools: list | plan | install | uninstall", "Managed tools in ~/.reva/tools: list | plan | install | uninstall"),
    ("list | plan | install | uninstall", "list | plan | install | uninstall"),
    ("Aprobación explícita (herramientas comerciales como Hopper)", "Explicit approval (commercial tools such as Hopper)"),
    ("Actualiza Reva y las herramientas gestionadas (por defecto solo comprueba)", "Update Reva and managed tools (checks only by default)"),
    ("Aplica las actualizaciones", "Apply the updates"),
    ("No mira las herramientas", "Skip tools"),
    ("Ejecuta un programa acotado (PTY) y observa salida, interacciones, ficheros y syscalls", "Run a bounded program (PTY) and observe output, interactions, files and syscalls"),
    ("Pasos de interacción en JSON (o @fichero): [{\"expect\":\"Nombre:\",\"send_line\":\"kabra\"}]", "Interaction steps as JSON (or @file): [{\"expect\":\"Name:\",\"send_line\":\"kabra\"}]"),
    ("Sin PTY (tuberías)", "No PTY (pipes)"),
    ("Carpetas a vigilar (por defecto, el directorio de trabajo)", "Folders to watch (default: working directory)"),
    ("Directorio de trabajo", "Working directory"),
    ("Observa syscalls con strace (Linux)", "Observe syscalls with strace (Linux)"),
    ("Guarda la captura (JSON) para compare-runs", "Save the capture (JSON) for compare-runs"),
    ("Compara dos capturas de `reva run --save`", "Compare two captures from `reva run --save`"),
    ("Regex de líneas a ignorar", "Regexes of lines to ignore"),
    ("Analiza una web en vivo con Chrome/Edge headless (estructura, red, cookies, consola, hallazgos)", "Analyze a live website with headless Chrome/Edge (structure, network, cookies, console, findings)"),
    ("Interacciones en JSON (o @fichero): [{\"fill\":\"#user\",\"text\":\"x\"},{\"click\":\"#login\"}]", "Interactions as JSON (or @file): [{\"fill\":\"#user\",\"text\":\"x\"},{\"click\":\"#login\"}]"),
    ("Dispositivos Android por adb: devices | info | packages | package | processes | connections | logcat", "Android devices over adb: devices | info | packages | package | processes | connections | logcat"),
    ("Copia los APK del paquete a esta carpeta", "Copy the package APKs into this folder"),
    ("Incluye apps del sistema", "Include system apps"),
    ("Traza con Frida: hooks ObjC/Java/nativos/direcciones con argumentos y retorno", "Trace with Frida: ObjC/Java/native/address hooks with arguments and return values"),
    ("Programa (y argumentos) a lanzar, o identificador de app con --usb", "Program (and arguments) to spawn, or app identifier with --usb"),
    ("JavaScript adicional", "Additional JavaScript"),
    ("Analiza con Ghidra, IDA o Hopper headless (funciones, imports, strings y descompilación)", "Analyze with headless Ghidra, IDA or Hopper (functions, imports, strings and decompilation)"),
    ("ghidra | ida | hopper", "ghidra | ida | hopper"),
    ("Procesador de Ghidra (p. ej. \"x86:LE:16:Real Mode\")", "Ghidra processor (e.g. \"x86:LE:16:Real Mode\")"),
    ("Puente a otro servidor MCP de RE (IDA, JEB, Ghidra MCP…): lista o ejecuta sus herramientas", "Bridge to another RE MCP server (IDA, JEB, Ghidra MCP…): list or run its tools"),
    ("Argumentos JSON (o @fichero)", "JSON arguments (or @file)"),
    ("Herramientas opcionales: wasm2wat | checksec | capinfos | extract_firmware | apktool_decode", "Optional tools: wasm2wat | checksec | capinfos | extract_firmware | apktool_decode"),
    ("Extrae los ficheros de un PCK de Godot", "Extract the files of a Godot PCK"),
    ("Parchea un binario en un fichero nuevo (nop, ret, return:V, jmp/call, bytes)", "Patch a binary into a new file (nop, ret, return:V, jmp/call, bytes)"),
    ("Dirección virtual", "Virtual address"),
    ("Offset en el fichero", "File offset"),
    ("nop | nops:N | ret | return:V | jmp:0x… | call:0x…", "nop | nops:N | ret | return:V | jmp:0x… | call:0x…"),
    ("Varios parches en JSON (o @fichero)", "Several patches as JSON (or @file)"),
    ("Verifica una reconstrucción: differential | oracle | byte_compare (parámetros en --spec)", "Verify a reconstruction: differential | oracle | byte_compare (parameters in --spec)"),
    ("JSON (o @fichero) con los parámetros de reva_verify_reconstruction", "JSON (or @file) with the reva_verify_reconstruction parameters"),
    ("Genera un proyecto Theos/Logos con %hook tipados para una clase ObjC del binario", "Generate a Theos/Logos project with typed %hook for an ObjC class of the binary"),
    ("selector=VALOR (fuerza el retorno)", "selector=VALUE (forces the return value)"),
    ("Qué expone una release: source maps, símbolos, secretos, .git/.env, rutas y hosts internos", "What a release exposes: source maps, symbols, secrets, .git/.env, paths and internal hosts"),
    ("Entorno reproducible para agentes: web (HAR/mitmproxy) o desktop (app Linux con noVNC)", "Reproducible agent environment: web (HAR/mitmproxy) or desktop (Linux app with noVNC)"),
    ("web | desktop", "web | desktop"),
    ("Transporte HTTP (streamable HTTP en /mcp) en vez de stdio", "HTTP transport (streamable HTTP on /mcp) instead of stdio"),
    ("Interfaz de escucha (por defecto solo loopback)", "Listen interface (loopback only by default)"),
    ("Hosts permitidos (obligatorio fuera de loopback), separados por comas", "Allowed hosts (required outside loopback), comma-separated"),
    ("Inspecciona cualquier fichero o carpeta (APK, .NET, WASM, firmware, capturas, Electron…)", "Inspect any file or folder (APK, .NET, WASM, firmware, captures, Electron…)"),
    ("Fuerza el formato (ver `reva inspect --list x`)", "Force the format (see `reva inspect --list x`)"),
    ("Lista los formatos disponibles", "List the available formats"),
    ("Sin recortar listas largas", "Do not truncate long lists"),
    ("Análisis Android (APK/DEX): manifiesto, DEX, APIs sensibles, JNI; --method para un método", "Android analysis (APK/DEX): manifest, DEX, sensitive APIs, JNI; --method for one method"),
    ("Descompila con JADX (si está instalado) a esta carpeta", "Decompile with JADX (if installed) into this folder"),
    ("Ensamblado .NET: metadatos, P/Invoke, deps nativas; --method para el CIL", ".NET assembly: metadata, P/Invoke, native deps; --method for the CIL"),
    ("App JavaScript/Electron (carpeta, app.asar o .js)", "JavaScript/Electron app (folder, app.asar or .js)"),
    ("Firmware: regiones, entropía, handoff; --extract para extraer", "Firmware: regions, entropy, handoff; --extract to extract"),
    ("Capturas: pcap/pcapng, HAR, SAZ, sigrok, strace, Procmon CSV (--tshark para estadísticas extra)", "Captures: pcap/pcapng, HAR, SAZ, sigrok, strace, Procmon CSV (--tshark for extra statistics)"),
    ("Plan de captura de proceso acotada (no ejecuta nada)", "Bounded process-capture plan (executes nothing)"),
    ("Compara dos artefactos (o, con --behavior, dos binarios nativos por comportamiento)", "Compare two artifacts (or, with --behavior, two native binaries by behavior)"),
    ("Cambios de comportamiento entre dos binarios nativos", "Behavior changes between two native binaries"),
    ("Compara dos funciones: A[:B]", "Compare two functions: A[:B]"),
    ("Trazas sobre un binario nativo: path, build-path, feature, values, ui, graph, unknowns", "Traces on a native binary: path, build-path, feature, values, ui, graph, unknowns"),
    ("Origen/objetivo/consulta según el modo", "Source/target/query depending on the mode"),
    ("Destino (modo path)", "Destination (path mode)"),
    ("Sin emulación (modo values)", "No emulation (values mode)"),
    ("Evidencias guardadas de un fichero (y exportación a JSON)", "Stored evidence for a file (and JSON export)"),
    ("Proveedores externos (IDA, Ghidra, Hopper, Rizin, objdump) y herramientas opcionales", "External providers (IDA, Ghidra, Hopper, Rizin, objdump) and optional tools"),
    ("Configura Reva como servidor MCP en tus agentes (Claude Code, Claude Desktop, Cursor, Codex, Gemini CLI)", "Set Reva up as an MCP server in your agents (Claude Code, Claude Desktop, Cursor, Codex, Gemini CLI)"),
    ("Solo este agente (claude-code, claude-desktop, cursor, codex, gemini)", "Only this agent (claude-code, claude-desktop, cursor, codex, gemini)"),
    ("Muestra los cambios sin escribir nada", "Show the changes without writing anything"),
    ("No pide confirmación", "Do not ask for confirmation"),
    ("Servidor MCP por stdio: Claude (u otro asistente) consulta el binario directamente", "MCP server (stdio or HTTP): Claude or another assistant queries the binary directly"),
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
pub fn localize_help(
    cmd: clap::Command,
    extra: &'static [(&'static str, &'static str)],
) -> clap::Command {
    let cat = help();
    let tr = |s: &str| -> String {
        let t = cat.to_en(s);
        if t != s {
            return t;
        }
        extra
            .iter()
            .find(|(es, _)| *es == s)
            .map_or_else(|| s.to_string(), |(_, en)| (*en).to_string())
    };
    fn walk(mut c: clap::Command, tr: &dyn Fn(&str) -> String) -> clap::Command {
        if let Some(a) = c.get_about().map(|a| a.to_string()) {
            c = c.about(tr(&a));
        }
        let ids: Vec<(String, Option<String>)> = c
            .get_arguments()
            .map(|a| (a.get_id().to_string(), a.get_help().map(|h| h.to_string())))
            .collect();
        for (id, h) in ids {
            if let Some(h) = h {
                let en = tr(&h);
                c = c.mut_arg(id, move |a| a.help(en));
            }
        }
        let subs: Vec<String> = c
            .get_subcommands()
            .map(|s| s.get_name().to_string())
            .collect();
        for s in subs {
            c = c.mut_subcommand(s, |sc| walk(sc, tr));
        }
        c
    }
    walk(cmd, &tr)
}
