---
name: reva
description: Ingeniería inversa con Reva por MCP — binarios (Mach-O/ELF/PE, DOS), apps (APK, IPA, .deb de Theos, .NET, Electron, webs), firmware, capturas, crashes y comportamiento en ejecución (procesos, navegador, adb, Frida), con Ghidra/IDA/Hopper opcionales, parches, verificación de reconstrucciones y tweaks Theos. Úsala para entender qué hace algo, comparar versiones, trazar una funcionalidad, explicar un crash o auditar una app, con evidencias verificables.
---

# Reva — análisis con evidencias

Reva expone un servidor MCP (`reva mcp`). Todas las herramientas devuelven
`structuredContent` con una **evidencia**: `evidence_id`, `normalized_result`,
`coverage`, `locations`, `limitations` y `relationship_coverage`.

## Reglas
1. **No inventes.** Cada afirmación debe apoyarse en una evidencia (cita `evidence_id` y la dirección/fichero de `locations`).
2. Distingue **observado** (leído del binario), **inferido** (heurística, emulación) y **desconocido**.
3. Una lista vacía solo prueba ausencia si `coverage.status == "complete"`. Si es `partial`/`unknown`, dilo.
4. Lee siempre `limitations` (llamadas indirectas sin resolver, cifrado, formatos parciales…) antes de concluir.
5. Por defecto `detail: "summary"`; si necesitas todo, `detail: "complete"` o `reva_get_evidence_bundle` con `parent_evidence_id`.
6. Pagina con `offset`/`limit` hasta `coverage.exhausted == true` cuando la completitud importe.
7. Ante un error lee `error.code` y `remediation.action` (`provider_missing` → herramienta externa opcional no instalada; `capability_unavailable` → usa otra herramienta).

## Flujo básico
- `reva_open_binary {path}` → `session_id` (nativo o artefacto).
- Nativo: `reva_inspect_binary_layout`, `reva_inspect_imports`, `reva_search_procedures`, `reva_analyze_function`, `reva_decompile`, `reva_procedure_callers/callees`.
- Trazas: `reva_trace_feature {query}`, `reva_trace_call_path {from,to}`, `reva_build_call_path {target}`, `reva_trace_native_values {target}`, `reva_trace_native_ui_action {action}`.
- Comparar: `reva_find_changed_behavior`, `reva_match_native_functions`, `reva_compare_functions`, `reva_compare_artifacts`.
- Artefactos: `reva_inspect_artifact` (autodetección) o el específico (`reva_analyze_android_apk`, `reva_inspect_dotnet_assembly`, `reva_analyze_javascript_application`, `reva_inspect_firmware`, `reva_inspect_network_capture`, `reva_inspect_wasm_artifact`…).
- Más formatos: `reva_inspect_ipa`, `reva_inspect_deb_package` (tweaks: filtro y métodos hookeados), `reva_inspect_linux_crash`, `reva_inspect_dos_executable`, `reva_inspect_mitmproxy_flows`, `reva_inspect_jeb_project`, `reva_extract_godot_pck`.
- En vivo (solo con permiso del usuario y en un entorno de pruebas): `reva_capture_process` (PTY, `steps` expect/send, ficheros, syscalls; `save_as`) → `reva_compare_process_runs`; `reva_analyze_website_live {url, steps}`; `reva_android_device {action}`; `reva_frida_trace {spawn|pid, objc/java/native}`.
- Proveedores: `reva_doctor` primero; `reva_manage_tools` (install ghidra/java/jadx…); `reva_external_analyze {provider: ghidra|ida|hopper, function}`; `reva_external_bridge` (MCP de IDA/JEB); `reva_toolbox` (wasm2wat, checksec, capinfos, unblob/Binwalk).
- Resultados comprobables: `reva_verify_reconstruction` (differential, oracle —p. ej. un keygen que el original acepta—, byte_compare), `reva_patch_binary` (siempre a un fichero nuevo), `reva_generate_theos_tweak {class}`, `reva_audit_release_exposure`, `reva_build_environment {web|desktop}`.
- Cierre: `reva_audit_residual_unknowns` y `reva_export_evidence_bundle {path}`.

## Prompts incluidos
`investigate_feature`, `compare_application_versions`, `verify_reconstruction`, `trace_crash`, `audit_residual_unknowns`, `prepare_bounded_process_capture`.

## Seguridad
- El análisis estático nunca ejecuta el binario. Las herramientas en vivo (`reva_capture_process`, `reva_frida_trace`, `reva_analyze_website_live`, `reva_verify_reconstruction`…) **sí ejecutan**: pide confirmación al usuario y úsalas con programas de confianza o en una VM. `reva_plan_process_capture` solo planifica.
- Por HTTP, las herramientas que ejecutan están desactivadas salvo `--allow-exec`; fuera de loopback hace falta `--token`.
- Los parches se escriben en un fichero nuevo; las firmas (Mach-O, Authenticode) quedan invalidadas y se indica cómo volver a firmar.
- Las credenciales en capturas y los secretos encontrados aparecen truncados.
