---
name: reva
description: Reverse engineering with Reva over MCP — binaries (Mach-O/ELF/PE, DOS), apps (APK, IPA, Theos .deb, .NET, Electron, websites), firmware, captures, crashes and runtime behavior (processes, browser, adb, Frida), with optional Ghidra/IDA/Hopper, patching, reconstruction verification and Theos tweaks. Use it to understand what something does, compare versions, trace a feature, explain a crash or audit an app, with verifiable evidence.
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
- More formats: `reva_inspect_ipa`, `reva_inspect_deb_package` (tweaks: filter and hooked methods), `reva_inspect_linux_crash`, `reva_inspect_dos_executable`, `reva_inspect_mitmproxy_flows`, `reva_inspect_jeb_project`, `reva_extract_godot_pck`.
- Live (only with the user's permission and in a test environment): `reva_capture_process` (PTY, `steps` expect/send, files, syscalls; `save_as`) → `reva_compare_process_runs`; `reva_analyze_website_live {url, steps}`; `reva_android_device {action}`; `reva_frida_trace {spawn|pid, objc/java/native}`.
- Providers: `reva_doctor` first; `reva_manage_tools` (install ghidra/java/jadx…); `reva_external_analyze {provider: ghidra|ida|hopper, function}`; `reva_external_bridge` (IDA/JEB MCP); `reva_toolbox` (wasm2wat, checksec, capinfos, unblob/Binwalk).
- Verifiable results: `reva_verify_reconstruction` (differential, oracle —e.g. a keygen the original accepts—, byte_compare), `reva_patch_binary` (always to a new file), `reva_generate_theos_tweak {class}`, `reva_audit_release_exposure`, `reva_build_environment {web|desktop}`.
- Wrap-up: `reva_audit_residual_unknowns` and `reva_export_evidence_bundle {path}`.

## Bundled prompts
`investigate_feature`, `compare_application_versions`, `verify_reconstruction`, `trace_crash`, `audit_residual_unknowns`, `prepare_bounded_process_capture`.

## Safety
- Static analysis never runs the binary. Live tools (`reva_capture_process`, `reva_frida_trace`, `reva_analyze_website_live`, `reva_verify_reconstruction`…) **do run code**: ask the user first and use them with trusted programs or in a VM. `reva_plan_process_capture` only plans.
- Over HTTP, executing tools are disabled unless `--allow-exec`; off loopback a `--token` is required.
- Patches are written to a new file; signatures (Mach-O, Authenticode) become invalid and the result explains how to re-sign.
- Credentials in captures and secrets found are shown truncated.
