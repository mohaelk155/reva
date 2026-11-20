---
name: reva
description: Binary and artifact analysis with Reva over MCP (Mach-O/ELF/PE, APK/DEX, .NET, WASM, Electron, firmware, captures, AI models). Use it to understand what an executable does, compare versions, trace a feature, explain a crash or audit an app, with verifiable evidence.
---

# Reva — evidence-based analysis

Reva exposes an MCP server (`reva mcp`). Every tool returns `structuredContent`
with **evidence**: `evidence_id`, `normalized_result`, `coverage`, `locations`,
`limitations` and `relationship_coverage`.

## Rules
1. **Never invent.** Every claim must rest on evidence (cite the `evidence_id` and the address/file in `locations`).
2. Separate **observed** (read from the binary), **inferred** (heuristics, emulation) and **unknown**.
3. An empty list only proves absence when `coverage.status == "complete"`. If it is `partial`/`unknown`, say so.
4. Always read `limitations` (unresolved indirect calls, encryption, partial formats…) before concluding.
5. Default is `detail: "summary"`; use `detail: "complete"` or `reva_get_evidence_bundle` with `parent_evidence_id` for everything.
6. Page with `offset`/`limit` until `coverage.exhausted == true` when completeness matters.
7. On error read `error.code` and `remediation.action` (`provider_missing` → optional external tool not installed; `capability_unavailable` → use another tool).

## Basic flow
- `reva_open_binary {path}` → `session_id` (native or artifact).
- Native: `reva_inspect_binary_layout`, `reva_inspect_imports`, `reva_search_procedures`, `reva_analyze_function`, `reva_decompile`, `reva_procedure_callers/callees`.
- Tracing: `reva_trace_feature {query}`, `reva_trace_call_path {from,to}`, `reva_build_call_path {target}`, `reva_trace_native_values {target}`, `reva_trace_native_ui_action {action}`.
- Comparing: `reva_find_changed_behavior`, `reva_match_native_functions`, `reva_compare_functions`, `reva_compare_artifacts`.
- Artifacts: `reva_inspect_artifact` (auto-detect) or the specific one (`reva_analyze_android_apk`, `reva_inspect_dotnet_assembly`, `reva_analyze_javascript_application`, `reva_inspect_firmware`, `reva_inspect_network_capture`, `reva_inspect_wasm_artifact`…).
- Wrap-up: `reva_audit_residual_unknowns` and `reva_export_evidence_bundle {path}`.

## Bundled prompts
`investigate_feature`, `compare_application_versions`, `verify_reconstruction`, `trace_crash`, `audit_residual_unknowns`, `prepare_bounded_process_capture`.

## Safety
- Reva never runs the binary. Process captures are only **planned** (`reva_plan_process_capture`); run them yourself in a test environment.
- Credentials in captures are shown truncated.
