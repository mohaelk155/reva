//! Herramientas en vivo, backends externos y laboratorio: captura de
//! procesos, navegador, Android por adb, Frida, doctor, gestión de
//! herramientas, Ghidra/IDA/Hopper headless, puentes MCP, parches,
//! verificación de reconstrucciones, tweaks Theos, exposición de releases y
//! entornos para agentes.

use crate::catalog::ToolDef;
use crate::server::{arg_b, arg_str, arg_u, outcome, Reply, Server, TargetKind};
use reva_core::evidence::{Coverage, Limitation, Location, RelationshipCoverage};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn s(d: &str) -> Value {
    json!({ "type": "string", "description": d })
}
fn arr(d: &str) -> Value {
    json!({ "type": "array", "items": { "type": "string" }, "description": d })
}
fn objs(d: &str) -> Value {
    json!({ "type": "array", "items": { "type": "object" }, "description": d })
}
fn int(d: &str, def: u64) -> Value {
    json!({ "type": "integer", "default": def, "description": d })
}
fn boolean(d: &str, def: bool) -> Value {
    json!({ "type": "boolean", "default": def, "description": d })
}

macro_rules! tool {
    ($name:expr, $es:expr, $en:expr, $props:expr, [$($req:expr),*]) => {
        ToolDef { name: $name, es: $es, en: $en, props: $props, required: &[$($req),*] }
    };
}

/// Herramientas que ejecutan programas o instalan software.
pub const EXEC_TOOLS: &[&str] = &[
    "reva_capture_process",
    "reva_analyze_website_live",
    "reva_android_device",
    "reva_frida_trace",
    "reva_manage_tools",
    "reva_update",
    "reva_external_analyze",
    "reva_toolbox",
    "reva_verify_reconstruction",
];

/// Todas las herramientas de este módulo.
pub const NAMES: &[&str] = &[
    "reva_capture_process", "reva_compare_process_runs", "reva_analyze_website_live", "reva_android_device", "reva_frida_trace", "reva_doctor",
    "reva_manage_tools", "reva_update", "reva_external_analyze", "reva_external_bridge", "reva_toolbox", "reva_extract_godot_pck", "reva_patch_binary",
    "reva_verify_reconstruction", "reva_generate_theos_tweak", "reva_audit_release_exposure", "reva_build_environment",
    "reva_inspect_linux_crash", "reva_inspect_dos_executable", "reva_inspect_ipa", "reva_inspect_deb_package", "reva_inspect_mitmproxy_flows", "reva_inspect_jeb_project",
];

/// Inspectores de formatos nuevos: (tool, kind, es, en).
pub const NEW_ARTIFACT_TOOLS: &[(&str, &str, &str, &str)] = &[
    ("reva_inspect_linux_crash", "linux_crash", "Crash de Linux grabado: volcado ELF (core de systemd-coredump, ulimit o gcore) o informe de apport (.crash). Señal, dirección del fallo, hilos con registros, ficheros mapeados, módulo que falla y pila inferida.", "Recorded Linux crash: ELF core dump (systemd-coredump, ulimit or gcore) or apport report (.crash). Signal, fault address, threads with registers, mapped files, faulting module and inferred stack."),
    ("reva_inspect_dos_executable", "dos_mz", "Ejecutable DOS de 16 bits (MZ, NE de Windows 3.x o .COM): cabecera, relocaciones, overlay, empaquetadores y desensamblado 8086 de la entrada con las llamadas INT 21h resueltas.", "16-bit DOS executable (MZ, Windows 3.x NE or .COM): header, relocations, overlay, packers and 8086 entry disassembly with INT 21h calls resolved."),
    ("reva_inspect_ipa", "ipa", "App iOS (.ipa): Info.plist, perfil, ejecutable por arquitectura (cifrado FairPlay, dylibs, versión mínima, entitlements), frameworks, extensiones, motor (Flutter, React Native, Unity…), marcadores de detección de jailbreak y dylibs inyectadas.", "iOS app (.ipa): Info.plist, profile, executable per architecture (FairPlay encryption, dylibs, min OS, entitlements), frameworks, extensions, engine (Flutter, React Native, Unity…), jailbreak-detection markers and injected dylibs."),
    ("reva_inspect_deb_package", "deb_package", "Paquete .deb (tweaks de jailbreak hechos con Theos): control, scripts del mantenedor, rootful/rootless/roothide, filtro de MobileSubstrate, librería de hooking y clases/métodos hookeados (desde los símbolos de Logos).", ".deb package (Theos jailbreak tweaks): control, maintainer scripts, rootful/rootless/roothide, MobileSubstrate filter, hooking library and hooked classes/methods (from Logos symbols)."),
    ("reva_inspect_mitmproxy_flows", "mitmproxy", "Flujos de mitmproxy (`mitmdump -w`): hosts, endpoints, credenciales redactadas, cuerpos de petición redactados y flujos no HTTP.", "mitmproxy flows (`mitmdump -w`): hosts, endpoints, redacted credentials and request bodies, non-HTTP flows."),
    ("reva_inspect_jeb_project", "jeb_project", "Proyecto de JEB (.jdb2): identificación y artefactos referenciados; el contenido se consulta a través del puente MCP de JEB.", "JEB project (.jdb2): identification and referenced artifacts; content is read through the JEB MCP bridge."),
];

pub fn defs() -> Vec<ToolDef> {
    let cmd = |d: &str| json!({ "type": "array", "items": { "type": "string" }, "description": d });
    let mut v = vec![
        tool!("reva_capture_process", "Ejecuta un programa de forma acotada (tiempo y salida) con PTY nativo o tuberías y lo observa: salida, interacciones guionizadas (`steps`: expect/send/send_line/wait_ms/close_stdin), código de salida, ficheros creados/modificados/borrados en las carpetas vigiladas y, en Linux con `trace_syscalls`, syscalls (ficheros, red, procesos). Con `save_as`, se guarda para reva_compare_process_runs. Ejecútalo solo con programas de confianza o en una VM.", "Runs a program bounded in time and output, with a native PTY or pipes, and observes it: output, scripted interactions (`steps`: expect/send/send_line/wait_ms/close_stdin), exit status, files created/modified/deleted in watched folders and, on Linux with `trace_syscalls`, syscalls (files, network, processes). With `save_as` it is kept for reva_compare_process_runs. Only run trusted programs or use a VM.",
            json!({ "program": s("Ejecutable"), "args": arr("Argumentos"), "cwd": s("Directorio de trabajo (por defecto, uno temporal nuevo)"), "steps": objs("Pasos: {expect, send, send_line, wait_ms, timeout_ms, close_stdin}"), "timeout_s": int("Límite de tiempo", 30), "pty": boolean("Usar un PTY nativo", true), "watch": arr("Carpetas a vigilar (por defecto cwd)"), "trace_syscalls": boolean("strace en Linux", false), "save_as": s("Nombre para guardar la captura"), "env": json!({ "type": "object", "description": "Variables de entorno" }) }), ["program"]),
        tool!("reva_compare_process_runs", "Compara dos ejecuciones (nombres de `save_as` o ficheros JSON de captura): salida normalizada, código de salida, ficheros y syscalls. `ignore` son regex de líneas a ignorar (fechas, PIDs…).", "Compares two runs (`save_as` names or capture JSON files): normalized output, exit status, files and syscalls. `ignore` holds regexes of lines to ignore (dates, PIDs…).",
            json!({ "a": s("Captura A"), "b": s("Captura B"), "ignore": arr("Regex de líneas a ignorar") }), ["a", "b"]),
        tool!("reva_analyze_website_live", "Abre una web en un navegador de la familia Chrome (headless, perfil temporal) por DevTools: estructura (formularios, scripts, enlaces, iframes, frameworks, globals propias, storage), red (peticiones, hosts de terceros, websockets, contenido mixto), cookies (sin valores), consola, excepciones, cabeceras de seguridad y hallazgos. `steps` permite interactuar: {click, fill+text(+submit), navigate, wait_for, wait_ms, eval, screenshot}.", "Opens a website in a Chrome-family browser (headless, temporary profile) over DevTools: structure (forms, scripts, links, iframes, frameworks, custom globals, storage), network (requests, third-party hosts, websockets, mixed content), cookies (no values), console, exceptions, security headers and findings. `steps` interact: {click, fill+text(+submit), navigate, wait_for, wait_ms, eval, screenshot}.",
            json!({ "url": s("URL (http, https o file)"), "steps": objs("Interacciones"), "timeout_s": int("Límite", 45), "screenshot": s("Ruta PNG para la captura de pantalla final"), "save_scripts": s("Carpeta donde guardar el código de los scripts"), "user_agent": s("User-Agent"), "proxy": s("Proxy (p. ej. http://127.0.0.1:8080 para mitmproxy)") }), ["url"]),
        tool!("reva_android_device", "Dispositivos Android por adb (solo lectura salvo `pull_to`): action=devices | info (versión, parche, root, SELinux, arranque verificado) | packages | package (versión, SDKs, permisos concedidos, debuggable, APKs; `pull_to` los descarga para analizarlos) | processes | connections | logcat.", "Android devices over adb (read-only except `pull_to`): action=devices | info (version, patch, root, SELinux, verified boot) | packages | package (version, SDKs, granted permissions, debuggable, APKs; `pull_to` downloads them for analysis) | processes | connections | logcat.",
            json!({ "action": json!({ "type": "string", "enum": ["devices", "info", "packages", "package", "processes", "connections", "logcat"] }), "serial": s("Dispositivo (adb -s)"), "package": s("Paquete"), "pull_to": s("Carpeta donde copiar los APK"), "third_party": boolean("Solo apps instaladas por el usuario", true), "filter": s("Filtro de nombre"), "lines": int("Líneas de logcat", 500) }), ["action"]),
        tool!("reva_frida_trace", "Traza en tiempo de ejecución con Frida (local, USB `usb` o remoto): hooks de métodos ObjC ('-[Clase sel:]'), Java ('pkg.Clase.metodo'), exports nativos ('libc.so!open' o 'open') y direcciones ('modulo+0x1234'), con argumentos, retorno y (opcional) pila. Lanza (`spawn`) o se adjunta (`pid`/`name`) durante `seconds`.", "Runtime tracing with Frida (local, USB `usb` or remote): hooks on ObjC methods ('-[Class sel:]'), Java ('pkg.Class.method'), native exports ('libc.so!open' or 'open') and addresses ('module+0x1234'), with arguments, return values and optional backtrace. Spawns (`spawn`) or attaches (`pid`/`name`) for `seconds`.",
            json!({ "spawn": arr("Programa y argumentos (o identificador de app en -U)"), "pid": int("PID", 0), "name": s("Nombre del proceso"), "usb": boolean("Dispositivo USB", false), "remote": s("host:puerto de frida-server"), "objc": arr("Métodos ObjC"), "java": arr("Métodos Java"), "native": arr("Exports nativos"), "addresses": arr("Direcciones"), "backtrace": boolean("Incluir la pila", false), "seconds": int("Duración", 10), "stdin": s("Entrada estándar (spawn)"), "script": s("JavaScript adicional") }), []),
        tool!("reva_doctor", "Diagnóstico: motor nativo, proveedores (Ghidra con su Java, IDA, Hopper, JEB, Rizin, objdump), herramientas (JADX, Apktool, adb, WABT, Frida, pwntools, unblob, Binwalk, TShark, sigrok), puentes MCP, capacidades en vivo (PTY, navegador, adb, Frida) y agentes configurados, con la acción de remedio de cada fallo. `deep` ejecuta una prueba real de Ghidra headless.", "Diagnostics: native engine, providers (Ghidra with its Java, IDA, Hopper, JEB, Rizin, objdump), tools (JADX, Apktool, adb, WABT, Frida, pwntools, unblob, Binwalk, TShark, sigrok), MCP bridges, live capabilities (PTY, browser, adb, Frida) and configured agents, with a remediation action per failure. `deep` runs a real Ghidra headless test.",
            json!({ "deep": boolean("Pruebas reales", false) }), []),
        tool!("reva_manage_tools", "Gestiona las herramientas externas en ~/.reva/tools: list | plan | install | uninstall. Instala Ghidra, Java 21, JADX, Apktool, adb, Rizin y WABT desde sus releases oficiales (SHA-256 verificado cuando el origen lo publica), Frida/pwntools/unblob con pip; IDA, Hopper y JEB son comerciales (instrucciones; Hopper con `approve`).", "Manages external tools in ~/.reva/tools: list | plan | install | uninstall. Installs Ghidra, Java 21, JADX, Apktool, adb, Rizin and WABT from their official releases (SHA-256 verified when published), Frida/pwntools/unblob via pip; IDA, Hopper and JEB are commercial (instructions; Hopper with `approve`).",
            json!({ "action": json!({ "type": "string", "enum": ["list", "plan", "install", "uninstall"] }), "tool": s("ghidra, java, jadx, apktool, adb, rizin, wabt, frida, pwntools, unblob, ida, hopper, jeb…"), "approve": boolean("Aprobación explícita (herramientas comerciales)", false) }), ["action"]),
        tool!("reva_update", "Comprueba (o aplica) actualizaciones de Reva (git+cargo desde su repositorio o REVA_UPDATE_URL) y, con `tools`, de las herramientas gestionadas.", "Checks (or applies) updates for Reva (git+cargo from its repository or REVA_UPDATE_URL) and, with `tools`, for managed tools.",
            json!({ "check_only": boolean("Solo comprobar", true), "tools": boolean("Incluir herramientas", true) }), []),
        tool!("reva_external_analyze", "Analiza con Ghidra, IDA o Hopper en modo headless (scripts de exportación de Reva): programa, memoria, funciones con firma, imports, exports, strings y la función `function` (nombre o 0x…) descompilada con llamantes y llamadas; `decompile_all` descompila las N primeras. Cacheado por SHA-256. Ghidra importa también DOS de 16 bits y NE (usa `processor` para forzar, p. ej. 'x86:LE:16:Real Mode').", "Analyzes with Ghidra, IDA or Hopper in headless mode (Reva export scripts): program, memory, functions with signatures, imports, exports, strings and `function` (name or 0x…) decompiled with callers and callees; `decompile_all` decompiles the first N. Cached by SHA-256. Ghidra also imports 16-bit DOS and NE (use `processor` to force, e.g. 'x86:LE:16:Real Mode').",
            json!({ "provider": json!({ "type": "string", "enum": ["ghidra", "ida", "hopper"] }), "path": s("Fichero (o la sesión)"), "session_id": s("Sesión"), "function": s("Función a descompilar"), "decompile_all": int("Descompilar las N primeras", 0), "processor": s("Procesador de Ghidra"), "use_cache": boolean("Usar la caché", true), "timeout_s": int("Límite", 1800) }), ["provider"]),
        tool!("reva_external_bridge", "Puente a otro servidor MCP de RE (plugin MCP de IDA, JEB, Ghidra MCP…): sin `tool` lista sus herramientas; con `tool` + `arguments` la ejecuta. `bridge` es un nombre configurado (REVA_IDA_MCP_URL, REVA_JEB_MCP_URL, REVA_GHIDRA_MCP_URL, REVA_MCP_BRIDGES) o una URL.", "Bridge to another RE MCP server (IDA MCP plugin, JEB, Ghidra MCP…): without `tool` lists its tools; with `tool` + `arguments` runs it. `bridge` is a configured name (REVA_IDA_MCP_URL, REVA_JEB_MCP_URL, REVA_GHIDRA_MCP_URL, REVA_MCP_BRIDGES) or a URL.",
            json!({ "bridge": s("ida, jeb, ghidra, nombre o URL"), "tool": s("Herramienta remota"), "arguments": json!({ "type": "object" }) }), ["bridge"]),
        tool!("reva_toolbox", "Herramientas opcionales para contrastar a Reva: wasm2wat (WABT, con validación), checksec (pwntools), capinfos (Wireshark), extract_firmware (unblob o Binwalk, `engine`) y apktool_decode (recursos y smali de un APK en `out`).", "Optional tools to cross-check Reva: wasm2wat (WABT, with validation), checksec (pwntools), capinfos (Wireshark), extract_firmware (unblob or Binwalk, `engine`) and apktool_decode (APK resources and smali into `out`).",
            json!({ "tool": json!({ "type": "string", "enum": ["wasm2wat", "checksec", "capinfos", "extract_firmware", "apktool_decode"] }), "path": s("Fichero"), "out": s("Carpeta de salida (extract_firmware)"), "engine": json!({ "type": "string", "enum": ["auto", "unblob", "binwalk"], "default": "auto" }) }), ["tool", "path"]),
        tool!("reva_extract_godot_pck", "Extrae los ficheros no cifrados de un PCK de Godot (suelto o embebido) a `out`, con rutas saneadas y comprobación MD5.", "Extracts the unencrypted files of a Godot PCK (standalone or embedded) to `out`, with sanitized paths and MD5 check.",
            json!({ "path": s("PCK o ejecutable"), "out": s("Carpeta de salida") }), ["path", "out"]),
        tool!("reva_patch_binary", "Parchea un binario (ELF, PE, Mach-O fino o fat) en un fichero NUEVO (`output`, por defecto <fichero>.patched): cada parche con `address` (VA) u `offset`, y `bytes` (hex) o `asm` (nop, nops:N, ret, return:V, jmp:0x…, call:0x…; ARM64 y x86/x64), con `expect` opcional para comprobar los bytes originales. Devuelve el desensamblado antes/después y avisa de firmas invalidadas.", "Patches a binary (ELF, PE, thin or fat Mach-O) into a NEW file (`output`, default <file>.patched): each patch has `address` (VA) or `offset`, and `bytes` (hex) or `asm` (nop, nops:N, ret, return:V, jmp:0x…, call:0x…; ARM64 and x86/x64), with optional `expect` to verify original bytes. Returns before/after disassembly and warns about invalidated signatures.",
            json!({ "path": s("Binario"), "patches": objs("{address|offset, bytes|asm, expect, comment}"), "output": s("Fichero de salida"), "arch": s("Arquitectura en binarios fat"), "in_place": boolean("Sobrescribir (guarda .orig)", false) }), ["path", "patches"]),
        tool!("reva_verify_reconstruction", "Verifica una reconstrucción: mode=differential (original y reconstrucción con los mismos `cases` {args, stdin}; `build` compila antes), oracle (un `generator` — p. ej. un keygen — produce un valor por cada `inputs` y el original debe aceptarlo según `accept`; `stdin_template` con {input} y {generated}) o byte_compare (`compile` produce `object`; compara la función `symbol` del `binary` original con la reconstruida, instrucciones normalizadas).", "Verifies a reconstruction: mode=differential (original and rebuild with the same `cases` {args, stdin}; `build` compiles first), oracle (a `generator` — e.g. a keygen — produces a value for each of `inputs` and the original must accept it per `accept`; `stdin_template` with {input} and {generated}) or byte_compare (`compile` produces `object`; compares function `symbol` of the original `binary` with the rebuilt one, normalized instructions).",
            json!({ "mode": json!({ "type": "string", "enum": ["differential", "oracle", "byte_compare"] }), "original": cmd("Comando del original"), "candidate": cmd("Comando de la reconstrucción"), "build": cmd("Comando de compilación"), "cases": objs("Casos {args, stdin, name}"), "ignore": arr("Regex de líneas a ignorar"), "generator": cmd("Comando del generador"), "inputs": arr("Entradas para el oráculo"), "stdin_template": s("Plantilla de stdin del original"), "accept": s("Regex de aceptación (por defecto, código 0)"), "binary": s("Binario original"), "symbol": s("Función"), "compile": cmd("Comando que compila la reconstrucción"), "object": s("Objeto resultante"), "candidate_symbol": s("Función en el objeto"), "timeout_s": int("Límite por caso", 20) }), ["mode"]),
        tool!("reva_generate_theos_tweak", "Genera un proyecto Theos/Logos listo para `make package` a partir de una clase ObjC del binario abierto: Tweak.x con %hook tipados (tipos del type encoding) que registran argumentos y retorno o fuerzan el resultado (`force_return` {selector: valor}), Makefile rootless/rootful/roothide, control, plist de filtro y un script de Frida equivalente.", "Generates a Theos/Logos project ready for `make package` from an ObjC class of the open binary: Tweak.x with typed %hook (types from the type encoding) that log arguments and return values or force the result (`force_return` {selector: value}), rootless/rootful/roothide Makefile, control, filter plist and an equivalent Frida script.",
            json!({ "session_id": s("Sesión nativa"), "class": s("Clase ObjC"), "methods": arr("Selectores (vacío: todos los de instancia, máx. 40)"), "force_return": json!({ "type": "object", "description": "selector → valor devuelto (YES, NO, 0, nil…)" }), "name": s("Nombre del tweak"), "filter_bundles": arr("Bundles donde inyectar"), "scheme": json!({ "type": "string", "enum": ["rootless", "rootful", "roothide"], "default": "rootless" }), "out_dir": s("Carpeta del proyecto") }), ["class", "out_dir"]),
        tool!("reva_audit_release_exposure", "Audita qué expone una release (carpeta, APK/IPA/ZIP recorridos por dentro, web descargada o binario): source maps con código fuente, DWARF/PDB, secretos y claves (recortados), .git/.env/copias de seguridad, rutas del equipo de compilación y hosts internos o de staging. Hallazgos ordenados por gravedad con su arreglo.", "Audits what a release exposes (folder, APK/IPA/ZIP scanned inside, downloaded website or binary): source maps with source code, DWARF/PDB, secrets and keys (truncated), .git/.env/backups, build-machine paths and internal or staging hosts. Findings ranked by severity with a fix.",
            json!({ "path": s("Release") }), ["path"]),
        tool!("reva_build_environment", "Construye un entorno reproducible para agentes en `out_dir`: kind=web (sesión HAR o mitmproxy → servidor que reproduce las respuestas, tools.json con cada endpoint como herramienta, registro de peticiones para evaluar, Dockerfile) o kind=desktop (app Linux: ELF, AppImage, .deb o carpeta Electron → contenedor Xvfb+noVNC para amd64/arm64 con dependencias deducidas de DT_NEEDED).", "Builds a reproducible agent environment in `out_dir`: kind=web (HAR or mitmproxy session → server replaying responses, tools.json with each endpoint as a tool, request log for grading, Dockerfile) or kind=desktop (Linux app: ELF, AppImage, .deb or Electron folder → Xvfb+noVNC container for amd64/arm64 with dependencies from DT_NEEDED).",
            json!({ "kind": json!({ "type": "string", "enum": ["web", "desktop"] }), "path": s("Captura o app"), "out_dir": s("Carpeta de salida"), "arch": json!({ "type": "string", "enum": ["amd64", "arm64"] }), "host": s("Solo este host (web)") }), ["kind", "path", "out_dir"]),
    ];
    for (name, _, es, en) in NEW_ARTIFACT_TOOLS {
        v.push(ToolDef { name, es, en, props: json!({ "path": json!({ "type": "string", "description": "Ruta absoluta" }) }), required: &["path"] });
    }
    v
}

fn strs(a: &Value, k: &str) -> Vec<String> {
    a.get(k).and_then(Value::as_array).map(|x| x.iter().filter_map(|s| s.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

fn reply(summary: String, result: Value, cov: Coverage, lims: Vec<Limitation>) -> Reply {
    let mut out = outcome(result, cov);
    out.limitations = lims;
    Reply { summary, out, raw: None, session: None }
}

fn lims_of(v: &Value) -> Vec<Limitation> {
    v["limitations"].as_array().map(|l| l.iter().filter_map(|x| x.as_str().map(|m| Limitation::new("observation_limit", m))).collect()).unwrap_or_default()
}

fn path_of(srv: &Server, a: &Value) -> Result<PathBuf, String> {
    if let Some(p) = arg_str(a, "path") {
        return Ok(PathBuf::from(p));
    }
    let id = srv.sid(a, "session_id")?;
    srv.targets.get(&id).map(|t| t.path.clone()).ok_or_else(|| "invalid_request: falta path".to_string())
}

fn load_capture(srv: &Server, k: &str) -> Result<Value, String> {
    if let Some(v) = srv.captures.get(k) {
        return Ok(v.clone());
    }
    let t = std::fs::read_to_string(k).map_err(|_| format!("invalid_request: no hay una captura llamada '{k}' (usa save_as) ni un fichero con ese nombre"))?;
    serde_json::from_str(&t).map_err(|e| format!("invalid_request: {k}: {e}"))
}

pub(crate) fn dispatch(srv: &mut Server, name: &str, a: &Value) -> Option<Result<Reply, String>> {
    if let Some(&(_, kind, _, _)) = NEW_ARTIFACT_TOOLS.iter().find(|t| t.0 == name) {
        return Some(artifact(srv, a, kind));
    }
    if !NAMES.contains(&name) {
        return None;
    }
    if EXEC_TOOLS.contains(&name) && !srv.allow_exec {
        let mutating = match name {
            "reva_manage_tools" => matches!(arg_str(a, "action"), Some("install" | "uninstall")),
            "reva_update" => !arg_b(a, "check_only", true),
            _ => true,
        };
        if mutating {
            return Some(Err(format!("capability_unavailable: {name} ejecuta programas y está desactivada en este transporte; arranca el servidor HTTP con --allow-exec (o usa stdio)")));
        }
    }
    Some(run(srv, name, a))
}

fn artifact(srv: &mut Server, a: &Value, kind: &str) -> Result<Reply, String> {
    let p = path_of(srv, a)?;
    let k = match kind {
        "linux_crash" => {
            let b = std::fs::read(&p).map_err(|e| format!("invalid_request: {}: {e}", p.display()))?;
            let i = reva_artifacts::Input::from_bytes(&p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), b);
            if reva_artifacts::core::sniff_core(&i) { "linux_core" } else { "apport_crash" }
        }
        k => k,
    };
    let r = reva_inspect::inspect_path(&p, Some(k)).map_err(|e| format!("invalid_request: {e}"))?;
    Ok(Reply { summary: r.summary.clone(), out: crate::server::report_outcome(&r), raw: None, session: None })
}

fn run(srv: &mut Server, name: &str, a: &Value) -> Result<Reply, String> {
    let secs = |k: &str, d: u64, max: u64| Duration::from_secs(a.get(k).and_then(Value::as_u64).unwrap_or(d).clamp(1, max));
    Ok(match name {
        "reva_capture_process" => {
            let prog = arg_str(a, "program").ok_or("invalid_request: falta program")?;
            let mut spec = reva_live::process::RunSpec::new(prog);
            spec.args = strs(a, "args");
            let tmp_cwd = if let Some(c) = arg_str(a, "cwd") {
                spec.cwd = Some(PathBuf::from(c));
                None
            } else {
                let d = std::env::temp_dir().join(format!("reva-run-{}-{}", std::process::id(), srv.captures.len()));
                std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
                spec.cwd = Some(d.clone());
                Some(d)
            };
            spec.steps = a.get("steps").cloned().map(serde_json::from_value).transpose().map_err(|e| format!("invalid_request: steps: {e}"))?.unwrap_or_default();
            spec.timeout = secs("timeout_s", 30, 600);
            spec.pty = arg_b(a, "pty", true);
            spec.watch = strs(a, "watch").into_iter().map(PathBuf::from).collect();
            spec.trace_syscalls = arg_b(a, "trace_syscalls", false);
            if let Some(o) = a.get("env").and_then(Value::as_object) {
                spec.env = o.iter().filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string()))).collect();
            }
            let v = reva_live::process::capture(&spec)?;
            if let Some(d) = tmp_cwd {
                let _ = std::fs::remove_dir_all(d);
            }
            let fs = &v["filesystem"];
            let summary = format!(
                "{prog}: salida {} (código {}{}), {} bytes de salida, {} creados / {} modificados / {} borrados",
                if v["exit"]["timed_out"] == json!(true) { "por tiempo" } else { "normal" },
                v["exit"]["code"], v["exit"]["signal"].as_str().map(|s| format!(", señal {s}")).unwrap_or_default(),
                v["output_bytes"], fs["created"].as_array().map_or(0, Vec::len), fs["modified"].as_array().map_or(0, Vec::len), fs["deleted"].as_array().map_or(0, Vec::len)
            );
            if let Some(n) = arg_str(a, "save_as") {
                srv.captures.insert(n.to_string(), v.clone());
            }
            let lims = lims_of(&v);
            reply(summary, v, Coverage::unknown("observación acotada de una ejecución: otras entradas pueden comportarse distinto"), lims)
        }
        "reva_compare_process_runs" => {
            let x = load_capture(srv, arg_str(a, "a").ok_or("invalid_request: falta a")?)?;
            let y = load_capture(srv, arg_str(a, "b").ok_or("invalid_request: falta b")?)?;
            let v = reva_live::process::compare_runs(&x, &y, &strs(a, "ignore"))?;
            reply(format!("ejecuciones: {}", v["verdict"].as_str().unwrap_or("")), v, Coverage::unknown("solo lo observado en las dos ejecuciones"), vec![])
        }
        "reva_analyze_website_live" => {
            let url = arg_str(a, "url").ok_or("invalid_request: falta url")?;
            let mut spec = reva_live::browser::BrowseSpec::new(url);
            spec.steps = a.get("steps").cloned().map(serde_json::from_value).transpose().map_err(|e| format!("invalid_request: steps: {e}"))?.unwrap_or_default();
            spec.timeout = secs("timeout_s", 45, 600);
            spec.screenshot = arg_str(a, "screenshot").map(PathBuf::from);
            spec.save_scripts = arg_str(a, "save_scripts").map(PathBuf::from);
            spec.user_agent = arg_str(a, "user_agent").map(str::to_string);
            spec.proxy = arg_str(a, "proxy").map(str::to_string);
            let v = reva_live::browser::browse(&spec)?;
            let summary = format!(
                "{}: «{}», {} peticiones a {} hosts, {} scripts, {} formularios, {} hallazgos",
                v["final_url"].as_str().unwrap_or(url), v["page"]["title"].as_str().unwrap_or(""), v["network"]["requests"], v["network"]["hosts"].as_array().map_or(0, Vec::len),
                v["page"]["scripts"].as_array().map_or(0, Vec::len), v["page"]["forms"].as_array().map_or(0, Vec::len), v["findings"].as_array().map_or(0, Vec::len)
            );
            let lims = lims_of(&v);
            let mut r = reply(summary, v, Coverage::unknown("una visita: el contenido dinámico puede variar entre cargas"), lims);
            r.out.locations.push(Location::file(url.to_string()));
            r
        }
        "reva_android_device" => {
            use reva_live::adb;
            let serial = arg_str(a, "serial");
            let action = arg_str(a, "action").unwrap_or("devices");
            let v = match action {
                "devices" => adb::devices()?,
                "info" => adb::device_info(serial)?,
                "packages" => adb::packages(serial, arg_b(a, "third_party", true), arg_str(a, "filter"))?,
                "package" => adb::package(serial, arg_str(a, "package").ok_or("invalid_request: falta package")?, arg_str(a, "pull_to").map(Path::new))?,
                "processes" => adb::processes(serial)?,
                "connections" => adb::connections(serial)?,
                "logcat" => adb::logcat(serial, arg_u(a, "lines", 500), arg_str(a, "package"))?,
                x => return Err(format!("invalid_request: acción desconocida {x}")),
            };
            let n = v.as_array().map_or(1, Vec::len);
            reply(format!("adb {action}: {n} elementos"), json!({ "action": action, "result": v }), Coverage::complete(n as u64), vec![])
        }
        "reva_frida_trace" => {
            let t = reva_live::frida::Target {
                spawn: strs(a, "spawn"),
                pid: a.get("pid").and_then(Value::as_u64).filter(|p| *p > 0).map(|p| p as u32),
                name: arg_str(a, "name").map(str::to_string),
                usb: arg_b(a, "usb", false),
                remote: arg_str(a, "remote").map(str::to_string),
                stdin: arg_str(a, "stdin").map(str::to_string),
            };
            let h = reva_live::frida::Hooks { objc: strs(a, "objc"), java: strs(a, "java"), native: strs(a, "native"), addresses: strs(a, "addresses"), backtrace: arg_b(a, "backtrace", false), max_events: Some(500) };
            let v = reva_live::frida::trace(&t, &h, arg_str(a, "script"), a.get("seconds").and_then(Value::as_u64).unwrap_or(10))?;
            let summary = format!("Frida: {} eventos, {} hooks sin resolver", v["events"].as_array().map_or(0, Vec::len), v["missing_hooks"].as_array().map_or(0, Vec::len));
            reply(summary, v, Coverage::unknown("solo los caminos ejecutados durante la traza"), vec![Limitation::new("runtime_observation", "observado en tiempo de ejecución: depende de lo que hizo el proceso durante la traza")])
        }
        "reva_doctor" => {
            let v = reva_backends::doctor::doctor(arg_b(a, "deep", false), reva_live::status());
            reply(format!("doctor: {} — {} ok, {} rotas, proveedores listos: {}", v["status"].as_str().unwrap_or(""), v["summary"]["ok"], v["summary"]["broken"], v["summary"]["providers_ready"]), v, Coverage::complete(reva_backends::registry::TOOLS.len() as u64), vec![])
        }
        "reva_manage_tools" => {
            use reva_backends::{install, registry};
            let action = arg_str(a, "action").unwrap_or("list");
            let tool = arg_str(a, "tool");
            let v = match (action, tool) {
                ("list", _) => registry::list(),
                ("plan", Some(t)) => install::install(t, false, true)?,
                ("install", Some(t)) => install::install(t, arg_b(a, "approve", false), false)?,
                ("uninstall", Some(t)) => install::uninstall(t)?,
                _ => return Err("invalid_request: indica tool".into()),
            };
            reply(format!("herramientas: {action}{}", tool.map(|t| format!(" {t}")).unwrap_or_default()), v, Coverage::complete(1), vec![])
        }
        "reva_update" => {
            let v = reva_backends::update::update(arg_b(a, "check_only", true), arg_b(a, "tools", true));
            reply("actualizaciones".into(), v, Coverage::complete(1), vec![])
        }
        "reva_external_analyze" => {
            let p = path_of(srv, a)?;
            let prov = arg_str(a, "provider").ok_or("invalid_request: falta provider")?;
            let mut r = reva_backends::providers::Request::new(prov, &p);
            let all = arg_u(a, "decompile_all", 0);
            r.target = if all > 0 { Some("*".into()) } else { arg_str(a, "function").map(str::to_string) };
            r.max_decompile = all.max(1);
            r.processor = arg_str(a, "processor").map(str::to_string);
            r.use_cache = arg_b(a, "use_cache", true);
            r.timeout = secs("timeout_s", 1800, 7200);
            let v = reva_backends::providers::analyze(&r)?;
            let summary = format!(
                "{prov}: {} funciones, {} imports, {} strings, {} descompiladas{}",
                v["function_count"], v["imports"].as_array().map_or(0, Vec::len), v["strings"].as_array().map_or(0, Vec::len), v["decompiled"].as_array().map_or(0, Vec::len),
                if v["cached"] == json!(true) { " (caché)" } else { "" }
            );
            let mut lims = vec![Limitation::new("external_provider", format!("resultado de {prov}: análisis y pseudocódigo del proveedor, no verificados por Reva"))];
            if let Some(e) = v["target_error"].as_str() {
                lims.push(Limitation::new("target_not_found", e.to_string()));
            }
            let mut rep = reply(summary, v, Coverage::unknown("cobertura según el análisis del proveedor"), lims);
            rep.out.relationships = RelationshipCoverage::default();
            rep
        }
        "reva_external_bridge" => {
            let b = arg_str(a, "bridge").ok_or("invalid_request: falta bridge")?;
            let v = reva_backends::mcpclient::bridge_call(b, arg_str(a, "tool"), a.get("arguments").cloned().unwrap_or_else(|| json!({})))?;
            let summary = match arg_str(a, "tool") {
                Some(t) => format!("{b}: {t} ejecutada"),
                None => format!("{b}: {} herramientas", v["tools"].as_array().map_or(0, Vec::len)),
            };
            reply(summary, v, Coverage::unknown("resultado de otro servidor MCP"), vec![Limitation::new("external_provider", "resultado de un servidor MCP externo, no verificado por Reva")])
        }
        "reva_toolbox" => {
            use reva_backends::toolbox;
            let p = PathBuf::from(arg_str(a, "path").ok_or("invalid_request: falta path")?);
            let t = arg_str(a, "tool").unwrap_or("");
            let v = match t {
                "wasm2wat" => toolbox::wasm2wat(&p, 8 << 20)?,
                "checksec" => toolbox::checksec(&p)?,
                "capinfos" => toolbox::capinfos(&p)?,
                "extract_firmware" => toolbox::extract_firmware(&p, Path::new(arg_str(a, "out").ok_or("invalid_request: falta out")?), arg_str(a, "engine").unwrap_or("auto"))?,
                "apktool_decode" => toolbox::apktool_decode(&p, Path::new(arg_str(a, "out").ok_or("invalid_request: falta out")?))?,
                x => return Err(format!("invalid_request: herramienta desconocida {x}")),
            };
            reply(format!("{t}: {}", p.display()), v, Coverage::unknown("salida de una herramienta externa"), vec![Limitation::new("external_tool", format!("resultado de {t}"))])
        }
        "reva_extract_godot_pck" => {
            let p = path_of(srv, a)?;
            let i = reva_artifacts::Input::from_path(&p)?;
            let v = reva_artifacts::godot::extract(&i, Path::new(arg_str(a, "out").ok_or("invalid_request: falta out")?))?;
            reply(format!("{} ficheros extraídos ({} omitidos)", v["extracted"], v["skipped"].as_array().map_or(0, Vec::len)), v, Coverage::complete(1), vec![])
        }
        "reva_patch_binary" => {
            let p = path_of(srv, a)?;
            let patches: Vec<reva_lab::patch::Patch> = serde_json::from_value(a.get("patches").cloned().unwrap_or(json!([]))).map_err(|e| format!("invalid_request: patches: {e}"))?;
            if patches.is_empty() {
                return Err("invalid_request: sin parches".into());
            }
            let v = reva_lab::patch::apply(&p, &patches, arg_str(a, "output").map(Path::new), arg_str(a, "arch"), arg_b(a, "in_place", false))?;
            let lims = v["notes"].as_array().map(|n| n.iter().filter_map(|x| x.as_str().map(|m| Limitation::new("signature_invalidated", m))).collect()).unwrap_or_default();
            reply(format!("{} parches aplicados → {}", patches.len(), v["output"].as_str().unwrap_or("")), v, Coverage::complete(patches.len() as u64), lims)
        }
        "reva_verify_reconstruction" => {
            use reva_lab::reconstruct;
            let t = secs("timeout_s", 20, 600);
            let v = match arg_str(a, "mode").unwrap_or("") {
                "differential" => {
                    let cases: Vec<reconstruct::Case> = serde_json::from_value(a.get("cases").cloned().unwrap_or(json!([]))).map_err(|e| format!("invalid_request: cases: {e}"))?;
                    let b = strs(a, "build");
                    reconstruct::differential(&strs(a, "original"), &strs(a, "candidate"), (!b.is_empty()).then_some(b.as_slice()), &cases, &strs(a, "ignore"), t)?
                }
                "oracle" => reconstruct::oracle(&strs(a, "original"), &strs(a, "generator"), &strs(a, "inputs"), arg_str(a, "stdin_template").unwrap_or("{input}\n{generated}\n"), arg_str(a, "accept"), t)?,
                "byte_compare" => reconstruct::byte_compare(Path::new(arg_str(a, "binary").ok_or("invalid_request: falta binary")?), arg_str(a, "symbol").ok_or("invalid_request: falta symbol")?, &strs(a, "compile"), Path::new(arg_str(a, "object").ok_or("invalid_request: falta object")?), arg_str(a, "candidate_symbol"))?,
                x => return Err(format!("invalid_request: modo desconocido '{x}'")),
            };
            reply(format!("verificación: {}", v["verdict"].as_str().unwrap_or("")), v, Coverage::unknown("solo los casos probados"), vec![Limitation::new("finite_cases", "la coincidencia en los casos probados no demuestra equivalencia total")])
        }
        "reva_generate_theos_tweak" => {
            let id = srv.sid(a, "session_id")?;
            let t = srv.targets.get(&id).ok_or("invalid_request: sesión desconocida")?;
            let TargetKind::Native(Some(sess)) = &t.kind else {
                return Err("invalid_request: la sesión no es un binario nativo con ObjC".into());
            };
            let class = arg_str(a, "class").ok_or("invalid_request: falta class")?;
            let classes = reva_engine::rpc::call(sess, "classes", &json!({}))?;
            let found: Vec<&Value> = classes.as_array().into_iter().flatten().filter(|c| c["name"] == class).collect();
            if found.is_empty() {
                return Err(format!("invalid_request: la clase {class} no está en el binario"));
            }
            let want = strs(a, "methods");
            let force = a.get("force_return").and_then(Value::as_object).cloned().unwrap_or_default();
            let mut methods = Vec::new();
            for c in &found {
                for m in c["methods"].as_array().into_iter().flatten() {
                    let sel = m["name"].as_str().unwrap_or("");
                    let cm = m["kind"] == "+";
                    if (want.is_empty() && !cm && !sel.starts_with('.')) || want.iter().any(|w| w == sel || w.trim_start_matches(['-', '+']) == sel) {
                        methods.push(reva_lab::theos::Method { selector: sel.to_string(), types: m["types"].as_str().unwrap_or("").to_string(), class_method: cm, force_return: force.get(sel).and_then(|v| v.as_str().map(str::to_string).or_else(|| Some(v.to_string()))) });
                    }
                }
            }
            methods.truncate(40);
            if methods.is_empty() {
                return Err(format!("invalid_request: ningún método de {class} coincide con {want:?}"));
            }
            let bundle = t.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let spec = reva_lab::theos::TweakSpec {
                name: arg_str(a, "name").map(str::to_string).unwrap_or_else(|| format!("{class}Hook")),
                bundle_id: None,
                filter_bundles: { let f = strs(a, "filter_bundles"); if f.is_empty() { vec![format!("com.example.{}", bundle.to_lowercase())] } else { f } },
                hooks: vec![reva_lab::theos::Hook { class: class.to_string(), methods }],
                scheme: arg_str(a, "scheme").unwrap_or("rootless").to_string(),
                author: None,
                min_ios: None,
            };
            let v = reva_lab::theos::write_project(&spec, Path::new(arg_str(a, "out_dir").ok_or("invalid_request: falta out_dir")?))?;
            let mut lims = vec![Limitation::new("generated_code", "código generado: revisa los tipos (salen del type encoding) antes de compilar")];
            if arg_str(a, "filter_bundles").is_none() && strs(a, "filter_bundles").is_empty() {
                lims.push(Limitation::new("filter_guess", "el bundle del filtro es un marcador: pon el identificador real de la app"));
            }
            let mut r = reply(format!("proyecto Theos {} con {} hooks en {}", spec.name, v["hooks"][0]["methods"].as_array().map_or(0, Vec::len), v["dir"].as_str().unwrap_or("")), v, Coverage::complete(1), lims);
            r.session = Some(id);
            r
        }
        "reva_audit_release_exposure" => {
            let p = path_of(srv, a)?;
            let v = reva_lab::exposure::audit(&p)?;
            let locs: Vec<Location> = v["findings"].as_array().into_iter().flatten().take(60).filter_map(|f| Some(Location::file(f["path"].as_str()?.to_string()).fact(f["finding"].as_str().unwrap_or("").to_string()))).collect();
            let mut r = reply(format!("exposición: {} — {} hallazgos en {} ficheros", v["verdict"].as_str().unwrap_or(""), v["findings"].as_array().map_or(0, Vec::len), v["files_scanned"]), v, Coverage::unknown("detección por patrones"), vec![Limitation::new("pattern_based", "detección estática por patrones: confirma cada hallazgo")]);
            r.out.locations = locs;
            r
        }
        "reva_build_environment" => {
            let p = PathBuf::from(arg_str(a, "path").ok_or("invalid_request: falta path")?);
            let out = PathBuf::from(arg_str(a, "out_dir").ok_or("invalid_request: falta out_dir")?);
            let v = match arg_str(a, "kind").unwrap_or("") {
                "web" => reva_lab::envbuild::from_web_session(&p, &out, arg_str(a, "host"))?,
                "desktop" => reva_lab::envbuild::desktop(&p, &out, arg_str(a, "arch"))?,
                x => return Err(format!("invalid_request: kind desconocido '{x}'")),
            };
            reply(format!("entorno en {}", out.display()), v, Coverage::complete(1), vec![Limitation::new("privacy", "revisa los datos grabados antes de compartir el entorno")])
        }
        _ => return Err(format!("invalid_request: herramienta desconocida {name}")),
    })
}

