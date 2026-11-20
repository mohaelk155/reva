---
name: reva
description: Análisis de binarios y artefactos con Reva por MCP (Mach-O/ELF/PE, APK/DEX, .NET, WASM, Electron, firmware, capturas, modelos de IA). Úsala cuando haya que entender qué hace un ejecutable, comparar versiones, trazar una funcionalidad, explicar un crash o auditar una app, con evidencias verificables.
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
- Cierre: `reva_audit_residual_unknowns` y `reva_export_evidence_bundle {path}`.

## Prompts incluidos
`investigate_feature`, `compare_application_versions`, `verify_reconstruction`, `trace_crash`, `audit_residual_unknowns`, `prepare_bounded_process_capture`.

## Seguridad
- Reva no ejecuta el binario. Las capturas de proceso solo se **planifican** (`reva_plan_process_capture`); ejecútalas tú en un entorno de pruebas.
- Las credenciales en capturas aparecen truncadas.
