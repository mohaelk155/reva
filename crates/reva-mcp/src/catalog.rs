//! Definición de las herramientas nuevas (nombre, descripción es/en, esquema).

use serde_json::{json, Map, Value};

pub struct ToolDef {
    pub name: &'static str,
    pub es: &'static str,
    pub en: &'static str,
    pub props: Value,
    pub required: &'static [&'static str],
}

fn common(mut props: Value, session: bool, paged: bool) -> Value {
    if let Some(o) = props.as_object_mut() {
        if session {
            o.insert("session_id".into(), json!({ "type": "string", "description": "Sesión de reva_open_binary (por defecto, la última abierta)" }));
        }
        o.insert("detail".into(), json!({ "type": "string", "enum": ["summary", "complete"], "default": "summary", "description": "summary: resultado recortado con parent_evidence_id hacia el completo; complete: todo" }));
        if paged {
            o.insert(
                "offset".into(),
                json!({ "type": "integer", "minimum": 0, "default": 0 }),
            );
            o.insert(
                "limit".into(),
                json!({ "type": "integer", "minimum": 1, "maximum": 5000, "default": 100 }),
            );
        }
    }
    props
}

fn t() -> Value {
    json!({ "type": "string", "description": "Función/dirección: nombre (_main, -[Clase sel], sub_…) o 0x…" })
}
fn path() -> Value {
    json!({ "type": "string", "description": "Ruta absoluta del fichero o carpeta" })
}

macro_rules! tool {
    ($name:expr, $es:expr, $en:expr, $props:expr, [$($req:expr),*]) => {
        ToolDef { name: $name, es: $es, en: $en, props: $props, required: &[$($req),*] }
    };
}

/// (nombre de tool, formato de reva-inspect) para los inspectores de artefactos.
pub const ARTIFACT_TOOLS: &[(&str, &str, &str, &str)] = &[
    ("reva_inspect_plist", "plist", "Plist de Apple (binario/XML), perfil .mobileprovision o bundle .app: identificador, versión, esquemas URL, permisos, excepciones ATS, entitlements, tipo de perfil.", "Apple property list (binary/XML), .mobileprovision profile or .app bundle: id, version, URL schemes, permissions, ATS exceptions, entitlements, profile type."),
    ("reva_inspect_apk_signature", "apk_signature", "Firmas de un APK: esquemas v1 (JAR), v2, v3 y v3.1 del APK Signing Block, certificados del firmante, rotación de clave y source stamp. No verifica criptográficamente.", "APK signatures: v1 (JAR), v2, v3 and v3.1 signing-block schemes, signer certificates, key rotation and source stamp. Not cryptographically verified."),
    ("reva_inspect_wasm_artifact", "wasm", "Módulo WebAssembly: validación estructural, imports/exports en WAT exacto, tipos, memoria, globals y funciones decodificadas a WAT (con nombres de la sección name).", "WebAssembly module: structural validation, exact WAT imports/exports, types, memory, globals and functions decoded to WAT (names from the name section)."),
    ("reva_inspect_model_artifact", "model", "Modelo de IA GGUF o safetensors: arquitectura, metadatos clave-valor, tensores, tipos de cuantización, parámetros y plantilla de chat.", "GGUF or safetensors AI model: architecture, key-value metadata, tensors, quantization types, parameter count and chat template."),
    ("reva_inspect_il2cpp_metadata", "il2cpp_metadata", "global-metadata.dat de Unity IL2CPP (v24–v39): versión, ensamblados, nº de tipos y literales de cadena. Detecta metadatos cifrados (magic ausente).", "Unity IL2CPP global-metadata.dat (v24–v39): version, assemblies, type counts and string literals. Flags encrypted metadata (missing magic)."),
    ("reva_inspect_godot_pck", "godot_pck", "Paquete Godot .pck (suelto o embebido en el ejecutable): versión del motor, cifrado del directorio y lista de ficheros con offsets y MD5.", "Godot .pck (standalone or embedded in the executable): engine version, directory encryption and file list with offsets and MD5."),
    ("reva_inspect_go_binary", "go_binary", "Binario Go: versión del compilador, módulo principal, dependencias con versión y hash, ajustes de compilación (CGO, GOOS, -trimpath…) y pclntab.", "Go binary: compiler version, main module, dependencies with version and hash, build settings (CGO, GOOS, -trimpath…) and pclntab."),
    ("reva_inspect_rust_binary", "rust_binary", "Binario Rust: árbol de dependencias de cargo-auditable (.dep-v0), commit de rustc y crates inferidos por rutas del registro.", "Rust binary: cargo-auditable dependency tree (.dep-v0), rustc commit and crates inferred from registry paths."),
    ("reva_inspect_pe_imports", "pe_imports", "Imports de un PE: DLLs, funciones por nombre u ordinal, direcciones de la IAT e imphash compatible con pefile.", "PE imports: DLLs, functions by name or ordinal, IAT addresses and pefile-compatible imphash."),
    ("reva_inspect_pe_certificates", "pe_certificates", "Firma Authenticode de un PE: WIN_CERTIFICATE, PKCS#7, certificados (sujeto, emisor, validez, huellas) y sello de tiempo. No verifica la cadena.", "PE Authenticode signature: WIN_CERTIFICATE, PKCS#7, certificates (subject, issuer, validity, fingerprints) and timestamp. Chain not verified."),
    ("reva_inspect_lnk", "lnk", "Acceso directo de Windows (.lnk): destino, argumentos, directorio de trabajo, icono, volumen, fechas y TrackerDataBlock (máquina y MAC).", "Windows shortcut (.lnk): target, arguments, working dir, icon, volume, timestamps and TrackerDataBlock (machine and MAC)."),
    ("reva_inspect_dwarf_units", "dwarf_units", "Unidades de compilación DWARF: fichero fuente, directorio, productor (compilador y flags), lenguaje y dwo_name.", "DWARF compilation units: source file, directory, producer (compiler and flags), language and dwo_name."),
    ("reva_inspect_elf_dependencies", "elf_dependencies", "Dependencias ELF: DT_NEEDED, SONAME, intérprete, RPATH/RUNPATH, versiones de símbolos requeridas y definidas e imports con versión.", "ELF dependencies: DT_NEEDED, SONAME, interpreter, RPATH/RUNPATH, required/defined symbol versions and versioned imports."),
    ("reva_inspect_binary_hardening", "binary_hardening", "Endurecimiento del binario (ELF/PE/Mach-O): PIE/ASLR, NX/DEP, RELRO, canarios, FORTIFY, CFG, CET, PAC, firma… cada uno enabled/disabled/unknown con su evidencia.", "Binary hardening (ELF/PE/Mach-O): PIE/ASLR, NX/DEP, RELRO, canaries, FORTIFY, CFG, CET, PAC, signing… each enabled/disabled/unknown with evidence."),
    ("reva_inspect_ips_crash", "ips_crash", "Informe de crash de Apple (.ips): excepción, señal, clase del crash, hilo que falla con frames simbolizados, registros e imágenes cargadas.", "Apple crash report (.ips): exception, signal, crash class, faulting thread with symbolicated frames, registers and loaded images."),
    ("reva_inspect_kernel_module", "kernel_module", "Módulo del kernel Linux (.ko): modinfo (licencia, autor, vermagic, dependencias, alias, parámetros), CRCs de __versions y firma anexada.", "Linux kernel module (.ko): modinfo (license, author, vermagic, depends, aliases, parameters), __versions CRCs and appended signature."),
    ("reva_inspect_beam", "beam", "Módulo BEAM (Erlang/Elixir): chunks, átomos, exports, imports, literales, atributos e información de compilación.", "BEAM module (Erlang/Elixir): chunks, atoms, exports, imports, literals, attributes and compile info."),
    ("reva_inspect_nuget_package", "nuget", "Paquete NuGet (.nupkg): nuspec, dependencias por framework, ensamblados, scripts de instalación PowerShell, ficheros MSBuild y firma.", "NuGet package (.nupkg): nuspec, per-framework dependencies, assemblies, PowerShell install scripts, MSBuild files and signature."),
    ("reva_inspect_evm_bytecode", "evm", "Bytecode EVM: selectores del dispatcher, offset de entrada, nº mínimo de argumentos, mutabilidad inferida (payable/nonpayable/view), firmas conocidas y metadatos de solc.", "EVM bytecode: dispatcher selectors, entry offsets, minimum argument count, inferred mutability (payable/nonpayable/view), known signatures and solc metadata."),
    ("reva_inspect_sqlite", "sqlite", "Base de datos SQLite (solo lectura, inmutable): cabecera, esquema, tablas con columnas y número de filas, índices, vistas y triggers.", "SQLite database (read-only, immutable): header, schema, tables with columns and row counts, indexes, views and triggers."),
    ("reva_inspect_pyinstaller", "pyinstaller", "Ejecutable PyInstaller: versión de Python, tabla de contenidos del CArchive, scripts de entrada, PYZ y si está cifrado.", "PyInstaller executable: Python version, CArchive table of contents, entry scripts, PYZ archives and encryption."),
    ("reva_inspect_deno_binary", "deno", "Binario `deno compile`: formato, metadatos (entrypoint, permisos, argv), versión de Deno y módulos referenciados.", "`deno compile` binary: layout, metadata (entrypoint, permissions, argv), Deno version and referenced modules."),
    ("reva_inspect_flutter_apk", "flutter_apk", "APK Flutter: ABIs, hash y features del snapshot Dart AOT, modo (release/debug), coincidencia con el motor, versión de Dart y paquetes Dart.", "Flutter APK: ABIs, Dart AOT snapshot hash and features, build mode, engine match, Dart version and Dart packages."),
    ("reva_inspect_dotnet_assembly", "dotnet", "Ensamblado .NET: versión, framework objetivo, referencias, tipos, métodos, P/Invoke y dependencias nativas, recursos, atributos y ofuscadores. Con `method`, devuelve el CIL desensamblado con tokens resueltos.", ".NET assembly: version, target framework, references, types, methods, P/Invoke and native dependencies, resources, attributes and obfuscators. With `method`, returns disassembled CIL with resolved tokens."),
    ("reva_inspect_firmware", "firmware", "Imagen de firmware: regiones (uImage, FDT, SquashFS, gzip/xz/lzma, cpio, ext, UBI, PEM…), huecos, entropía y handoff a herramientas externas. Con `extract_to`, extrae recursivamente y hace triage (/etc/shadow, claves, servicios).", "Firmware image: regions (uImage, FDT, SquashFS, gzip/xz/lzma, cpio, ext, UBI, PEM…), gaps, entropy and external-tool handoff. With `extract_to`, extracts recursively and triages (/etc/shadow, keys, services)."),
];

pub fn defs() -> Vec<ToolDef> {
    let mut v = vec![
        tool!("reva_open_binary", "Abre un objetivo y crea una sesión explícita. Binarios nativos (Mach-O, ELF, PE) se analizan con el motor estático; cualquier otro fichero o carpeta (APK, .NET, WASM, firmware, capturas, apps Electron, bundles .app…) se abre como artefacto. Devuelve session_id para el resto de herramientas.", "Opens a target and creates an explicit session. Native binaries (Mach-O, ELF, PE) are analyzed by the static engine; any other file or folder (APK, .NET, WASM, firmware, captures, Electron apps, .app bundles…) is opened as an artifact. Returns the session_id used by other tools.", json!({ "path": path(), "arch": { "type": "string", "description": "arm64, x86_64… para binarios fat" }, "kind": { "type": "string", "description": "Fuerza el formato (ver reva_capabilities)" } }), ["path"]),
        tool!("reva_close_binary", "Cierra una sesión y libera memoria. Las evidencias quedan en el ledger.", "Closes a session and frees memory. Evidence stays in the ledger.", json!({}), ["session_id"]),
        tool!("reva_binary_session", "Estado de las sesiones abiertas (o de una): tipo, ruta, SHA-256, arquitectura, nº de evidencias.", "State of open sessions (or one): kind, path, SHA-256, architecture, evidence count.", json!({}), []),
        tool!("reva_inspect_binary_layout", "Disposición del binario nativo: formato, arquitectura, entry, rango de direcciones, segmentos y secciones con permisos, nº de funciones, imports y exports.", "Native binary layout: format, architecture, entry, address range, segments and sections with permissions, function/import/export counts.", json!({}), []),
        tool!("reva_list_procedures", "Lista paginada de funciones (dirección, tamaño, nombre, método ObjC). `filter` por subcadena del nombre. La cobertura indica next_offset/exhausted.", "Paginated function list (address, size, name, ObjC method). `filter` by name substring. Coverage reports next_offset/exhausted.", json!({ "filter": { "type": "string" } }), []),
        tool!("reva_search_procedures", "Busca funciones por subcadena en nombre, método ObjC o nombre demanglado (sin distinguir mayúsculas).", "Searches functions by substring in name, ObjC method or demangled name (case-insensitive).", json!({ "query": { "type": "string" } }), ["query"]),
        tool!("reva_list_strings", "Lista paginada de strings con categoría (url, path, base64, key…) y dirección. Excluye nombres de métodos/clases ObjC.", "Paginated string list with category (url, path, base64, key…) and address. Excludes ObjC method/class names.", json!({ "filter": { "type": "string" }, "category": { "type": "string" } }), []),
        tool!("reva_search_strings", "Busca strings por subcadena y devuelve también las funciones que las referencian.", "Searches strings by substring and returns the functions that reference them.", json!({ "query": { "type": "string" } }), ["query"]),
        tool!("reva_list_names", "Lista paginada de nombres (funciones, símbolos y renombrados del usuario) con dirección.", "Paginated name list (functions, symbols and user renames) with address.", json!({ "filter": { "type": "string" } }), []),
        tool!("reva_inspect_sections", "Secciones con segmento, rango, permisos, si contienen código y si son zerofill.", "Sections with segment, range, permissions, code and zerofill flags.", json!({}), []),
        tool!("reva_inspect_imports", "Imports (stubs): nombre, dirección del stub, GOT y selector; exports y puntos de entrada.", "Imports (stubs): name, stub address, GOT and selector; exports and entry points.", json!({}), []),
        tool!("reva_analyze_function", "Análisis de una función: bloques, complejidad, llamantes, llamadas (con sitios), strings referenciadas, llamadas indirectas sin resolver y cobertura de relaciones.", "Function analysis: blocks, complexity, callers, callees (with sites), referenced strings, unresolved indirect calls and relationship coverage.", json!({ "target": t() }), ["target"]),
        tool!("reva_disassemble", "Desensamblado paginado de una función como texto (dirección, instrucción y comentarios resueltos).", "Paginated function disassembly as text (address, instruction and resolved comments).", json!({ "target": t() }), ["target"]),
        tool!("reva_read_function_instructions", "Instrucciones de una función en forma estructurada (dirección, bytes/palabra, mnemónico, operandos, destino, comentario), paginadas.", "Structured function instructions (address, bytes/word, mnemonic, operands, target, comment), paginated.", json!({ "target": t() }), ["target"]),
        tool!("reva_procedure_callers", "Quién llama a una función o import (función llamante y sitio de llamada).", "Who calls a function or import (calling function and call site).", json!({ "target": t() }), ["target"]),
        tool!("reva_procedure_callees", "A qué llama una función (destino, sitio, tipo) y cuántas llamadas indirectas quedan sin resolver.", "What a function calls (target, site, kind) and how many indirect calls remain unresolved.", json!({ "target": t() }), ["target"]),
        tool!("reva_inspect_native_instruction", "Una instrucción: texto, bytes, destino, qué hay en esa dirección, función y referencias desde/hacia ella.", "One instruction: text, bytes, target, what is at that address, function and references to/from it.", json!({ "address": { "type": "string" } }), ["address"]),
        tool!("reva_get_call_graph", "Grafo de llamadas completo o alrededor de `root` (direction callees/callers/both, depth). Marca llamadas indirectas no resueltas en relationship_coverage.", "Whole call graph or around `root` (direction callees/callers/both, depth). Unresolved indirect calls are reflected in relationship_coverage.", json!({ "root": t(), "depth": { "type": "integer", "default": 3 }, "direction": { "type": "string", "enum": ["callees", "callers", "both"], "default": "callees" }, "max_nodes": { "type": "integer", "default": 1000 } }), []),
        tool!("reva_trace_call_path", "Rutas de llamada de `from` a `to` con el sitio de cada llamada. Si no hay ruta y la búsqueda no fue exhaustiva, lo dice (no prueba ausencia).", "Call paths from `from` to `to` with each call site. If none is found and the search was not exhaustive, it says so (not proof of absence).", json!({ "from": t(), "to": t(), "max_depth": { "type": "integer", "default": 10 }, "max_paths": { "type": "integer", "default": 10 } }), ["from", "to"]),
        tool!("reva_build_call_path", "Construye rutas desde puntos de entrada (entry, exports, métodos ObjC o funciones sin llamantes) hasta `target`.", "Builds paths from entry points (entry, exports, ObjC methods or callerless functions) to `target`.", json!({ "target": t(), "max_depth": { "type": "integer", "default": 12 }, "max_paths": { "type": "integer", "default": 10 } }), ["target"]),
        tool!("reva_trace_feature", "Traza una funcionalidad a partir de una palabra (p. ej. 'login', 'jailbreak'): semillas en strings/imports/funciones/clases, funciones que las usan, sus llamantes y llamadas.", "Traces a feature from a keyword (e.g. 'login', 'jailbreak'): seeds in strings/imports/functions/classes, functions using them, their callers and callees.", json!({ "query": { "type": "string" }, "depth": { "type": "integer", "default": 2 }, "max_functions": { "type": "integer", "default": 300 } }), ["query"]),
        tool!("reva_trace_native_values", "Valores que llegan a una función en cada sitio de llamada: registros de argumento reconstruidos estáticamente (observados) y, en ARM64, emulación del sitio (inferidos).", "Values reaching a function at each call site: argument registers rebuilt statically (observed) and, on ARM64, call-site emulation (inferred).", json!({ "target": t(), "max_sites": { "type": "integer", "default": 20 }, "emulate": { "type": "boolean", "default": true } }), ["target"]),
        tool!("reva_trace_native_ui_action", "Acción de UI nativa (selector ObjC, p. ej. 'loginTapped:'): IMP, dónde se registra (addTarget:action:) y qué hace (llamadas y strings). Avisa si viene de un storyboard.", "Native UI action (ObjC selector, e.g. 'loginTapped:'): IMP, where it is registered (addTarget:action:) and what it does (calls and strings). Warns when wired in a storyboard.", json!({ "action": { "type": "string" }, "depth": { "type": "integer", "default": 2 } }), ["action"]),
        tool!("reva_compare_functions", "Compara dos funciones (mismo o distinto binario) por dimensiones: instrucciones, bloques, complejidad, llamadas, imports, strings, mezcla de instrucciones y código normalizado. Cada dimensión equal/different/unknown; el veredicto nunca afirma equivalencia con dimensiones desconocidas.", "Compares two functions (same or different binary) across dimensions: instructions, blocks, complexity, callees, imports, strings, instruction mix and normalized code. Each dimension is equal/different/unknown; the verdict never claims equivalence with unknown dimensions.", json!({ "session_a": { "type": "string" }, "function_a": t(), "session_b": { "type": "string" }, "function_b": t() }), ["function_a", "function_b"]),
        tool!("reva_match_native_functions", "Empareja funciones entre dos binarios (nombre, firma, parecido) con método y similitud, paginado.", "Matches functions between two binaries (name, signature, similarity) with method and score, paginated.", json!({ "session_a": { "type": "string" }, "session_b": { "type": "string" } }), ["session_a", "session_b"]),
        tool!("reva_compare_artifacts", "Compara dos ficheros/carpetas con su inspector (APK, .NET, plist, WASM, capturas…): hashes y diferencias estructurales por clave.", "Compares two files/folders with their inspector (APK, .NET, plist, WASM, captures…): hashes and structural key-wise differences.", json!({ "path_a": path(), "path_b": path(), "kind": { "type": "string" }, "max": { "type": "integer", "default": 500 } }), ["path_a", "path_b"]),
        tool!("reva_find_changed_behavior", "Cambios de comportamiento entre dos versiones: imports nuevos/eliminados, funciones cambiadas o nuevas que tocan red, cripto, ficheros, procesos o anti-análisis, y strings nuevas (URLs, rutas). Ordenado por relevancia.", "Behavior changes between two versions: added/removed imports, changed or new functions touching network, crypto, files, processes or anti-analysis, and new strings (URLs, paths). Ranked by relevance.", json!({ "session_a": { "type": "string" }, "session_b": { "type": "string" }, "max": { "type": "integer", "default": 200 } }), ["session_a", "session_b"]),
        tool!("reva_inspect_analysis_view", "Vista del análisis por nombre: overview, functions, strings, imports, exports, entries, classes, swift, segments, coverage. Paginada.", "Named analysis view: overview, functions, strings, imports, exports, entries, classes, swift, segments, coverage. Paginated.", json!({ "view": { "type": "string", "enum": ["overview", "functions", "strings", "imports", "exports", "entries", "classes", "swift", "segments", "coverage"] } }), ["view"]),
        tool!("reva_get_evidence_bundle", "Paquete de evidencias del ledger (de una sesión, por ids o por operación), con verificación de integridad de cada evidence_id.", "Evidence bundle from the ledger (by session, ids or operation), with integrity check of every evidence_id.", json!({ "evidence_ids": { "type": "array", "items": { "type": "string" } }, "operation": { "type": "string" } }), []),
        tool!("reva_export_evidence_bundle", "Exporta el paquete de evidencias a un fichero JSON (`path`). Con `verify_path`, carga un paquete y comprueba sus ids (error evidence_integrity_mismatch si no cuadran).", "Exports the evidence bundle to a JSON file (`path`). With `verify_path`, loads a bundle and checks its ids (evidence_integrity_mismatch error on mismatch).", json!({ "path": path(), "verify_path": path() }), []),
        tool!("reva_audit_residual_unknowns", "Lo que sigue sin saberse: funciones sin nombre, llamadas indirectas sin resolver, tablas de salto heurísticas, mensajes ObjC sin receptor, cobertura de código y evidencias con huecos.", "What remains unknown: unnamed functions, unresolved indirect calls, heuristic jump tables, unresolved ObjC messages, code coverage and evidence with gaps.", json!({}), []),
        tool!("reva_inspect_artifact", "Inspecciona cualquier fichero o carpeta detectando el formato (o con `kind`). Formatos: ver reva_capabilities.", "Inspects any file or folder, detecting the format (or with `kind`). Formats: see reva_capabilities.", json!({ "path": path(), "kind": { "type": "string" } }), []),
        tool!("reva_analyze_javascript_application", "App JavaScript/Electron (carpeta, app.asar o .js): paquetes, imports, rutas de servidor, endpoints, URLs, canales IPC main↔renderer, contextBridge, webPreferences inseguros, llamadas de riesgo, source maps, add-ons nativos y fuses.", "JavaScript/Electron app (folder, app.asar or .js): packages, imports, server routes, endpoints, URLs, main↔renderer IPC channels, contextBridge, insecure webPreferences, risky calls, source maps, native add-ons and fuses.", json!({ "path": path() }), ["path"]),
        tool!("reva_analyze_android_apk", "APK o DEX: manifiesto, firma, DEX, clases, APIs sensibles por categoría con el llamante, JNI (métodos native y loadLibrary), URLs, secretos, frameworks. Con `method`, desensamblado Dalvik, llamadas y strings del método. JADX opcional (`jadx_out`).", "APK or DEX: manifest, signature, DEX, classes, sensitive APIs by category with caller, JNI (native methods and loadLibrary), URLs, secrets, frameworks. With `method`, Dalvik disassembly, calls and strings. Optional JADX (`jadx_out`).", json!({ "path": path(), "method": { "type": "string", "description": "Lpkg/Clase;->metodo o pkg.Clase.metodo" }, "jadx_out": { "type": "string", "description": "Carpeta de salida para JADX (si está instalado)" } }), ["path"]),
        tool!("reva_inspect_network_capture", "Captura de red o de proceso (pcap/pcapng, HAR, SAZ, sigrok, strace, Procmon CSV): hosts, endpoints, DNS, SNI, credenciales (redactadas), HTTP en claro, ficheros y conexiones.", "Network or process capture (pcap/pcapng, HAR, SAZ, sigrok, strace, Procmon CSV): hosts, endpoints, DNS, SNI, credentials (redacted), cleartext HTTP, files and connections.", json!({ "path": path() }), ["path"]),
        tool!("reva_inspect_pcap", "pcap/pcapng nativo: conversaciones, protocolos, DNS, SNI/ALPN de TLS, peticiones HTTP, top hosts. Con `tshark: true` añade estadísticas de TShark si está instalado.", "Native pcap/pcapng: conversations, protocols, DNS, TLS SNI/ALPN, HTTP requests, top hosts. With `tshark: true` adds TShark statistics when installed.", json!({ "path": path(), "tshark": { "type": "boolean", "default": false } }), ["path"]),
        tool!("reva_emulate_call", "Emula la llamada de un sitio concreto (instrucción BL, ARM64) con los argumentos reales que tendría: ejecuta la función llamante hasta el sitio y luego la llamada.", "Emulates the call at a specific site (BL instruction, ARM64) with its real arguments: runs the caller up to the site, then the call.", json!({ "address": { "type": "string" }, "max_steps": { "type": "integer", "default": 2000000 } }), ["address"]),
        tool!("reva_plan_process_capture", "Plan de captura de proceso acotada (no ejecuta nada): comandos strace/Procmon/fs_usage/frida/tcpdump con límites de duración y alcance, y cómo ingerir el resultado.", "Bounded process-capture plan (executes nothing): strace/Procmon/fs_usage/frida/tcpdump commands with duration and scope limits, and how to ingest the output.", json!({ "target": { "type": "string" }, "platform": { "type": "string", "enum": ["linux", "windows", "macos", "android"] }, "seconds": { "type": "integer", "default": 60 }, "focus": { "type": "array", "items": { "type": "string", "enum": ["files", "network", "process"] } } }), ["target", "platform"]),
        tool!("reva_capabilities", "Qué sabe hacer Reva: formatos de fichero y carpeta, herramientas, idioma, y estado de las herramientas externas opcionales (JADX, TShark, sigrok-cli, unsquashfs…).", "What Reva can do: file and folder formats, tools, language, and status of optional external tools (JADX, TShark, sigrok-cli, unsquashfs…).", json!({}), []),
        tool!("reva_providers", "Proveedores externos (IDA, Ghidra, Hopper, Rizin, objdump): disponibilidad, capacidades y comando headless. Con `provider` + `path`, desensambla con él (objdump/rizin).", "External providers (IDA, Ghidra, Hopper, Rizin, objdump): availability, capabilities and headless command. With `provider` + `path`, disassembles with it (objdump/rizin).", json!({ "provider": { "type": "string" }, "path": path(), "symbol": { "type": "string" } }), []),
        tool!("reva_guided_workflows", "Flujos guiados (secuencias de herramientas) para objetivos típicos: investigar una función, comparar versiones, auditar una app, triage de firmware, analizar capturas…", "Guided workflows (tool sequences) for typical goals: investigate a feature, compare versions, audit an app, firmware triage, analyze captures…", json!({ "goal": { "type": "string" } }), []),
    ];
    for (name, _, es, en) in ARTIFACT_TOOLS {
        let mut props = json!({ "path": path() });
        if *name == "reva_inspect_dotnet_assembly" {
            props["method"] =
                json!({ "type": "string", "description": "Token 0x06… o Tipo::Metodo" });
        }
        if *name == "reva_inspect_firmware" {
            props["extract_to"] =
                json!({ "type": "string", "description": "Carpeta de extracción (se crea)" });
        }
        v.push(ToolDef {
            name,
            es,
            en,
            props,
            required: &["path"],
        });
    }
    v.extend(crate::extra::defs());
    v
}

/// Herramientas con sesión nativa.
pub fn uses_session(name: &str) -> bool {
    !matches!(
        name,
        "reva_open_binary"
            | "reva_compare_artifacts"
            | "reva_capabilities"
            | "reva_providers"
            | "reva_guided_workflows"
            | "reva_plan_process_capture"
            | "reva_analyze_javascript_application"
            | "reva_inspect_network_capture"
            | "reva_inspect_pcap"
    ) && !ARTIFACT_TOOLS.iter().any(|t| t.0 == name)
        && !crate::extra::NAMES.contains(&name)
}

pub fn paged(name: &str) -> bool {
    matches!(
        name,
        "reva_list_procedures"
            | "reva_list_strings"
            | "reva_list_names"
            | "reva_disassemble"
            | "reva_read_function_instructions"
            | "reva_match_native_functions"
            | "reva_inspect_analysis_view"
            | "reva_search_procedures"
            | "reva_search_strings"
    )
}

pub fn listing(en: bool) -> Vec<Value> {
    defs()
        .into_iter()
        .map(|d| {
            let session = uses_session(d.name) || d.name == "reva_inspect_artifact" || ARTIFACT_TOOLS.iter().any(|t| t.0 == d.name);
            let props = common(d.props, session, paged(d.name));
            let mut schema = Map::new();
            schema.insert("type".into(), json!("object"));
            schema.insert("properties".into(), props);
            schema.insert("required".into(), json!(d.required));
            json!({ "name": d.name, "description": if en { d.en } else { d.es }, "inputSchema": Value::Object(schema) })
        })
        .collect()
}
