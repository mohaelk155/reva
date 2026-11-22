//! Prompts MCP y flujos guiados.

use serde_json::{json, Value};

struct P {
    name: &'static str,
    es: &'static str,
    en: &'static str,
    args: &'static [(&'static str, bool, &'static str)],
    body_es: &'static str,
    body_en: &'static str,
}

const PROMPTS: &[P] = &[
    P {
        name: "investigate_feature",
        es: "Investiga cómo implementa un binario una funcionalidad concreta, con evidencias.",
        en: "Investigate how a binary implements a specific feature, with evidence.",
        args: &[("path", true, "Ruta del binario/artefacto"), ("feature", true, "Funcionalidad (p. ej. login, pinning, jailbreak)")],
        body_es: "Investiga la funcionalidad «{feature}» en {path} con Reva.\n1. reva_open_binary (path={path}) y guarda el session_id.\n2. reva_trace_feature (query={feature}) para obtener semillas y funciones.\n3. Para las 3–5 funciones núcleo: reva_analyze_function y reva_decompile; sigue rutas con reva_trace_call_path o reva_build_call_path.\n4. Si hay valores clave (claves, URLs, parámetros), usa reva_trace_native_values sobre la función receptora.\n5. Resume con afirmaciones marcadas como observado/inferido/desconocido y cita evidence_id y direcciones; termina con reva_audit_residual_unknowns.\nNo afirmes nada sin evidencia; si la cobertura no es complete, dilo.",
        body_en: "Investigate the feature “{feature}” in {path} using Reva.\n1. reva_open_binary (path={path}) and keep the session_id.\n2. reva_trace_feature (query={feature}) to get seeds and functions.\n3. For the 3–5 core functions: reva_analyze_function and reva_decompile; follow paths with reva_trace_call_path or reva_build_call_path.\n4. For key values (keys, URLs, parameters) use reva_trace_native_values on the receiving function.\n5. Summarize with claims marked observed/inferred/unknown, citing evidence_id and addresses; finish with reva_audit_residual_unknowns.\nNever claim without evidence; if coverage is not complete, say so.",
    },
    P {
        name: "compare_application_versions",
        es: "Compara dos versiones de una aplicación y explica qué cambió en su comportamiento.",
        en: "Compare two versions of an application and explain behavior changes.",
        args: &[("path_a", true, "Versión antigua"), ("path_b", true, "Versión nueva")],
        body_es: "Compara {path_a} (antes) con {path_b} (después).\n1. Abre ambas con reva_open_binary (session_a, session_b). Si no son binarios nativos, usa reva_compare_artifacts.\n2. reva_find_changed_behavior (session_a, session_b) y reva_match_native_functions.\n3. Para cada cambio relevante: reva_compare_functions y reva_decompile en ambas versiones.\n4. Informe: cambios por categoría (red, cripto, ficheros, procesos, anti-análisis), con evidence_id; señala dimensiones 'unknown'.",
        body_en: "Compare {path_a} (before) with {path_b} (after).\n1. Open both with reva_open_binary (session_a, session_b). If they are not native binaries, use reva_compare_artifacts.\n2. reva_find_changed_behavior (session_a, session_b) and reva_match_native_functions.\n3. For each relevant change: reva_compare_functions and reva_decompile on both versions.\n4. Report changes by category (network, crypto, files, processes, anti-analysis) with evidence_id; flag 'unknown' dimensions.",
    },
    P {
        name: "verify_reconstruction",
        es: "Verifica una reconstrucción (pseudocódigo o código fuente) de una función contra el binario.",
        en: "Verify a reconstruction (pseudocode or source) of a function against the binary.",
        args: &[("path", true, "Binario"), ("function", true, "Función"), ("reconstruction", true, "Código reconstruido")],
        body_es: "Verifica esta reconstrucción de {function} en {path}:\n```\n{reconstruction}\n```\n1. reva_open_binary; reva_analyze_function y reva_read_function_instructions (detail=complete) de {function}.\n2. Contrasta llamadas, constantes, strings, ramas y valores de retorno; usa reva_trace_native_values y reva_emulate para comprobar valores concretos.\n3. Si la reconstrucción compila, verifícala con reva_verify_reconstruction: byte_compare (misma función compilada), differential (mismo comportamiento con los mismos casos) u oracle (p. ej. un keygen que el original debe aceptar).\n4. Devuelve una tabla: afirmación de la reconstrucción → confirmada / contradicha / no verificable, con dirección y evidence_id.",
        body_en: "Verify this reconstruction of {function} in {path}:\n```\n{reconstruction}\n```\n1. reva_open_binary; reva_analyze_function and reva_read_function_instructions (detail=complete) for {function}.\n2. Check calls, constants, strings, branches and return values; use reva_trace_native_values and reva_emulate to confirm concrete values.\n3. If the reconstruction compiles, verify it with reva_verify_reconstruction: byte_compare (same compiled function), differential (same behavior on the same cases) or oracle (e.g. a keygen the original must accept).\n4. Return a table: reconstruction claim → confirmed / contradicted / unverifiable, with address and evidence_id.",
    },
    P {
        name: "trace_crash",
        es: "Explica un crash a partir del informe (.ips) y, si se da, del binario.",
        en: "Explain a crash from its report (.ips) and, if given, the binary.",
        args: &[("crash_report", true, "Ruta del .ips"), ("binary", false, "Binario de la app (opcional)")],
        body_es: "Analiza el crash {crash_report}.\n1. reva_inspect_ips_crash (Apple .ips) o reva_inspect_linux_crash (core de Linux o informe apport): clase, excepción/señal, hilo que falla, frames y registros.\n2. Si hay binario ({binary}): reva_open_binary, localiza el frame 0 de la app (imagen + offset), reva_inspect_native_instruction y reva_decompile de la función; reva_procedure_callers para el contexto.\n3. Explica la causa más probable (inferido) y lo que confirma la evidencia (observado). Indica qué faltaría para confirmarlo.",
        body_en: "Analyze the crash {crash_report}.\n1. reva_inspect_ips_crash (Apple .ips) or reva_inspect_linux_crash (Linux core or apport report): class, exception/signal, faulting thread, frames and registers.\n2. If a binary is given ({binary}): reva_open_binary, locate the app frame 0 (image + offset), reva_inspect_native_instruction and reva_decompile; reva_procedure_callers for context.\n3. Explain the most likely cause (inferred) and what the evidence confirms (observed). State what would be needed to confirm it.",
    },
    P {
        name: "audit_residual_unknowns",
        es: "Enumera y reduce lo que sigue sin saberse tras un análisis.",
        en: "List and reduce what remains unknown after an analysis.",
        args: &[("path", true, "Binario o artefacto")],
        body_es: "Sobre {path}: reva_open_binary y reva_audit_residual_unknowns. Para cada desconocido, intenta reducirlo con la herramienta sugerida (emulación, trazas, comparación) y vuelve a ejecutar reva_audit_residual_unknowns. Exporta el resultado con reva_export_evidence_bundle.",
        body_en: "On {path}: reva_open_binary and reva_audit_residual_unknowns. For each unknown, try to reduce it with the suggested tool (emulation, tracing, comparison) and run reva_audit_residual_unknowns again. Export the result with reva_export_evidence_bundle.",
    },
    P {
        name: "prepare_bounded_process_capture",
        es: "Prepara una captura de proceso acotada y segura, y cómo analizarla después con Reva.",
        en: "Prepare a bounded, safe process capture and how to analyze it afterwards with Reva.",
        args: &[("target", true, "Proceso/app"), ("platform", true, "linux | windows | macos | android"), ("seconds", false, "Duración (s)")],
        body_es: "Prepara una captura acotada de {target} en {platform} durante {seconds} s.\n1. reva_plan_process_capture (target={target}, platform={platform}, seconds={seconds}). No ejecutes nada sin confirmación del usuario y solo en un entorno de pruebas. Con confirmación, reva_capture_process ejecuta la captura acotada (PTY, ficheros, syscalls) y reva_compare_process_runs compara ejecuciones.\n2. Explica cada comando y sus límites.\n3. Tras la captura: reva_inspect_network_capture / reva_inspect_pcap con los ficheros generados y relaciona endpoints y ficheros con funciones del binario (reva_search_strings, reva_trace_feature).",
        body_en: "Prepare a bounded capture of {target} on {platform} for {seconds} s.\n1. reva_plan_process_capture (target={target}, platform={platform}, seconds={seconds}). Execute nothing without user confirmation and only in a test environment. With confirmation, reva_capture_process runs the bounded capture (PTY, files, syscalls) and reva_compare_process_runs compares runs.\n2. Explain each command and its limits.\n3. After the capture: reva_inspect_network_capture / reva_inspect_pcap on the output and relate endpoints and files to binary functions (reva_search_strings, reva_trace_feature).",
    },
];

pub fn list(en: bool) -> Value {
    json!(PROMPTS
        .iter()
        .map(|p| json!({ "name": p.name, "description": if en { p.en } else { p.es }, "arguments": p.args.iter().map(|(n, r, d)| json!({ "name": n, "required": r, "description": d })).collect::<Vec<_>>() }))
        .collect::<Vec<_>>())
}

pub fn get(name: &str, args: &Value, en: bool) -> Result<Value, String> {
    let p = PROMPTS
        .iter()
        .find(|p| p.name == name)
        .ok_or_else(|| format!("prompt desconocido: {name}"))?;
    let mut text = (if en { p.body_en } else { p.body_es }).to_string();
    for (n, req, _) in p.args {
        let v = args.get(*n).and_then(Value::as_str).map(str::to_string);
        if *req && v.is_none() {
            return Err(format!("falta el argumento {n}"));
        }
        let def = if *n == "seconds" {
            "60".to_string()
        } else {
            "—".to_string()
        };
        text = text.replace(&format!("{{{n}}}"), &v.unwrap_or(def));
    }
    Ok(
        json!({ "description": if en { p.en } else { p.es }, "messages": [{ "role": "user", "content": { "type": "text", "text": text } }] }),
    )
}

pub fn workflows(en: bool, goal: Option<&str>) -> Value {
    let w: Vec<(&str, &str, &str, Vec<&str>)> = vec![
        (
            "first_look",
            "Primer vistazo a un binario",
            "First look at a binary",
            vec![
                "reva_open_binary",
                "reva_inspect_binary_layout",
                "reva_inspect_binary_hardening",
                "reva_inspect_imports",
                "reva_audit",
            ],
        ),
        (
            "investigate_feature",
            "Investigar una funcionalidad",
            "Investigate a feature",
            vec![
                "reva_open_binary",
                "reva_trace_feature",
                "reva_analyze_function",
                "reva_decompile",
                "reva_trace_call_path",
                "reva_trace_native_values",
            ],
        ),
        (
            "compare_versions",
            "Comparar versiones",
            "Compare versions",
            vec![
                "reva_open_binary ×2",
                "reva_find_changed_behavior",
                "reva_match_native_functions",
                "reva_compare_functions",
            ],
        ),
        (
            "mobile_app",
            "Auditar una app móvil",
            "Audit a mobile app",
            vec![
                "reva_analyze_android_apk / reva_inspect_plist",
                "reva_inspect_apk_signature",
                "reva_inspect_flutter_apk",
                "reva_open_binary (lib nativa)",
                "reva_audit",
            ],
        ),
        (
            "desktop_app",
            "Auditar una app de escritorio",
            "Audit a desktop app",
            vec![
                "reva_inspect_artifact (carpeta de instalación)",
                "reva_analyze_javascript_application",
                "reva_inspect_dotnet_assembly",
                "reva_inspect_pe_certificates",
                "reva_inspect_binary_hardening",
            ],
        ),
        (
            "firmware",
            "Triage de firmware",
            "Firmware triage",
            vec![
                "reva_inspect_firmware",
                "reva_inspect_firmware (extract_to)",
                "reva_open_binary (ELF extraídos)",
                "reva_inspect_binary_hardening",
            ],
        ),
        (
            "network",
            "Relacionar tráfico y código",
            "Relate traffic and code",
            vec![
                "reva_plan_process_capture",
                "reva_inspect_network_capture",
                "reva_search_strings",
                "reva_trace_feature",
            ],
        ),
        (
            "crash",
            "Explicar un crash",
            "Explain a crash",
            vec![
                "reva_inspect_ips_crash",
                "reva_open_binary",
                "reva_inspect_native_instruction",
                "reva_decompile",
            ],
        ),
        (
            "runtime",
            "Observar el comportamiento en ejecución",
            "Observe runtime behavior",
            vec![
                "reva_capture_process (save_as=a)",
                "reva_capture_process (otra entrada, save_as=b)",
                "reva_compare_process_runs",
                "reva_frida_trace",
            ],
        ),
        (
            "website",
            "Analizar una web en vivo",
            "Analyze a live website",
            vec![
                "reva_analyze_website_live",
                "reva_analyze_javascript_application (save_scripts)",
                "reva_audit_release_exposure",
            ],
        ),
        (
            "linux_crash",
            "Triage de un crash de Linux",
            "Linux crash triage",
            vec![
                "reva_inspect_linux_crash",
                "reva_open_binary (ejecutable del volcado)",
                "reva_inspect_native_instruction (pc_module)",
                "reva_decompile",
            ],
        ),
        (
            "patch_and_verify",
            "Reconstruir, parchear y verificar",
            "Rebuild, patch and verify",
            vec![
                "reva_decompile / reva_external_analyze (ghidra)",
                "reva_verify_reconstruction (oracle | differential | byte_compare)",
                "reva_patch_binary",
                "reva_capture_process (binario parcheado)",
            ],
        ),
        (
            "ios_tweak",
            "Tweak de iOS con Theos",
            "iOS tweak with Theos",
            vec![
                "reva_inspect_ipa",
                "reva_open_binary (ejecutable de la app)",
                "reva_trace_feature",
                "reva_generate_theos_tweak",
                "reva_frida_trace (probar los hooks)",
                "reva_inspect_deb_package (paquete final)",
            ],
        ),
        (
            "android_device",
            "App Android en un dispositivo",
            "Android app on a device",
            vec![
                "reva_android_device (devices, info)",
                "reva_android_device (package, pull_to)",
                "reva_analyze_android_apk",
                "reva_frida_trace (usb, java)",
            ],
        ),
        (
            "external_providers",
            "Contrastar con Ghidra/IDA/Hopper",
            "Cross-check with Ghidra/IDA/Hopper",
            vec![
                "reva_doctor",
                "reva_manage_tools (install ghidra, java)",
                "reva_external_analyze",
                "reva_external_bridge (IDA/JEB MCP)",
            ],
        ),
        (
            "agent_environment",
            "Entorno reproducible para agentes",
            "Reproducible agent environment",
            vec![
                "reva_inspect_network_capture (HAR/mitmproxy)",
                "reva_build_environment (web | desktop)",
            ],
        ),
        (
            "evidence",
            "Cerrar con evidencias",
            "Close with evidence",
            vec![
                "reva_audit_residual_unknowns",
                "reva_get_evidence_bundle",
                "reva_export_evidence_bundle",
            ],
        ),
    ];
    json!(w
        .into_iter()
        .filter(|(id, es, en_t, _)| goal.is_none_or(|g| { let g = g.to_lowercase(); id.contains(&g) || es.to_lowercase().contains(&g) || en_t.to_lowercase().contains(&g) }))
        .map(|(id, es, en_t, steps)| json!({ "id": id, "title": if en { en_t } else { es }, "steps": steps }))
        .collect::<Vec<_>>())
}
