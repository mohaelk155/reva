# How an AI uses Reva to analyze any binary

This document explains, step by step, how an agent (Claude, GPT, Cursor, Codex…)
analyzes an unknown binary using Reva through MCP.

It is not a user guide: it is the **working contract** between the agent and Reva.
Everything below is verified against the real binary (`reva.exe`, v0.1.0,
82 MCP tools).

---

## 1. What the agent receives

When the agent starts, Reva registers as an MCP server and offers it:

```
82 tools
 6 guided workflows (prompts)
 + server instructions
```

Every tool returns **`structuredContent`** in this exact shape:

```jsonc
{
  "schema": "reva.evidence/1",
  "operation": "reva_open_binary",
  "evidence_id": "ev_88c0993a4d76f31bd6871c7f",   // ← verifiable identity
  "normalized_result": { /* the canonical result */ },
  "raw_result": null,
  "analysis_profile": {
    "name": "reva-static",
    "provider": "reva",
    "version": "0.1.0",
    "format": "native",
    "arch": "arm64",
    "target_sha256": "572190aa…"
  },
  "coverage": {                  // ← was everything examined?
    "status": "complete",        // complete | partial | unknown
    "examined": 1,
    "total": 1,
    "exhausted": true
  },
  "locations": [ /* where it was seen */ ],
  "limitations": [ /* what could NOT be determined */ ],
  "relationship_coverage": {     // ← were all calls resolved?
    "callers": "unknown",
    "callees": "unknown",
    "references": "unknown"
  }
}
```

**This is the core of everything.** The agent does not receive "analysis text":
it receives an object with the answer, its coverage, its limitations and its
identity.

---

## 2. The four rules the agent must follow

### Rule 1 — Do not invent
Every technical claim rests on evidence:

> ❌ "The `validateKey` function performs license validation."
>
> ✅ "The function at `0x1001B0468` (`-[AuthGateViewController validateSavedKey]`)
> compares its argument against a literal and returns a boolean.
> [ev_d775a8d2caab0cfa11800ef2]"

### Rule 2 — Separate the three states

| State | Meaning | Example |
|---|---|---|
| **OBSERVED** | Read directly from the binary | "The string `Activation key is invalid` is at 0x1001017B0" |
| **INFERRED** | Heuristic, emulation, deduction | "Probably checks against a server: an `NSURLSession` is referenced" |
| **UNKNOWN** | Cannot be determined with available evidence | "The HTTP response content is not statically visible" |

### Rule 3 — An empty list does not prove absence
```
coverage.status == "complete"  →  an empty list DOES prove absence
coverage.status == "partial"   →  proves nothing
coverage.status == "unknown"   →  proves nothing
```

A real example from Reva:

```jsonc
"relationship_coverage": { "callers": "unknown" }
// ↑ means: "I don't know whether this function has more callers"
// NOT: "this function has no callers"
```

### Rule 4 — Read `limitations` before concluding
Reva is explicit about what it cannot see:

```jsonc
"limitations": [
  "unresolved indirect calls (blr)",
  "regions with no recognized signature (possible encryption)",
  "not IL-only: exports native functions via VTableFixups"
]
```

If the agent ignores `limitations`, it lies without meaning to.

---

## 3. The full flow

### Step 0 — Discover what it can do

```jsonc
→ reva_capabilities { "detail": "complete" }
← 82 tools grouped + available providers + external tools
```

```jsonc
→ reva_providers {}
← objdump ✓ installed
  IDA     · not installed
  Ghidra  · not installed
  JADX    · not installed
```

**Why it matters**: if JADX is missing, APK analysis will be partial. The agent
must know this before starting, not afterwards.

---

### Step 1 — Open the target

```jsonc
→ reva_open_binary { "path": "C:\\app\\Payload\\App.app\\App" }
```

Reva detects the format on its own:

```
Native binaries (Mach-O/ELF/PE)  →  static engine
Any other file or folder          →  artifact engine
```

Real response:

```jsonc
← {
    "normalized_result": {
      "session_id": "s1_572190aa",
      "format": "native",
      "arch": "arm64",
      "sha256": "572190aa284c…",
      "info": {
        "filetype": "MH_EXECUTE",
        "functions": 22,
        "classes": 3,
        "strings": 66,
        "entry": 4294985228,
        "uuid": "4C4C443F-5555-3144-A192-3139A285FD9E"
      }
    },
    "coverage": { "status": "complete", "examined": 1, "total": 1 }
  }
```

**The `session_id` is the key to everything that follows.** It is stored and
passed in every subsequent call. If omitted, Reva uses the last opened session.

---

### Step 2 — Overview

```jsonc
→ reva_inspect_binary_layout {}
← segments, sections, permissions, entry point, dylibs
```

```jsonc
→ reva_inspect_imports {}
← imported libraries (Security, NetworkExtension, UIKit…)
```

```jsonc
→ reva_inspect_sections {}
← __text, __DATA_CONST, __LINKEDIT, __swift5_*
```

**What the agent looks for here:**

| Signal | What it indicates |
|---|---|
| `Security.framework` | Keychain, crypto, certificates |
| `NetworkExtension` | VPN, proxy, TLS pinning |
| `__swift5_types` | It is a Swift app → `reva_swift` |
| `__objc_classlist` | It is ObjC → `reva_classes` |
| `CryptoKit` | High-level crypto (Secure Enclave) |
| `libcurl` / `mbedTLS` | Embedded crypto (easier to extract) |

---

### Step 3 — Inventory

**By layout** (the cheap way):

```jsonc
→ reva_inspect_analysis_view { "view": "functions", "limit": 100, "offset": 0 }
→ reva_inspect_analysis_view { "view": "classes" }
→ reva_inspect_analysis_view { "view": "swift" }
→ reva_inspect_analysis_view { "view": "strings",  "limit": 200 }
```

**By search** (the targeted way):

```jsonc
→ reva_search_procedures { "query": "auth" }
← -[AuthGateViewController validateSavedKey]      @ 0x1001B0468
  -[AuthGateViewController beginInitialValidation] @ 0x1001AE8D0
  -[X85SecureLicenseClient authorizeIfNeeded]      @ 0x100016EF4

→ reva_search_strings { "query": "licen" }
← 0x1001017B0  "Activation key is invalid or expired."
  0x100101780  "This key is already active on another device."
  0x100102350  "Could not verify your key. Check your connection…"
```

**Rule of thumb**: if there are symbols, searching by name is 100× faster than
reading the whole listing. If stripped, you must go through strings.

---

### Step 4 — Trace a feature

This is the most powerful tool for starting with no prior knowledge:

```jsonc
→ reva_trace_feature { "query": "license", "depth": 2, "max_functions": 300 }
```

Real, on a test binary:

```
1 seeds, 2 functions
coverage: unknown (heuristic trace from lexical seeds)
  limit [lexical_seeds]: seeds are chosen by substring: review those not
         belonging to the feature

evidence_id: ev_5d54021193c9d0c39a496d4c

{
  "core_callees": [
    { "address": "0x100004790", "name": "_mprotect", "called_by": ["_anti_debug"] }
  ]
}
```

**How to read this:**

- `1 seeds` → it found 1 entry point matching "license"
- `coverage: unknown` → this is **not** a complete inventory, it is heuristic
- `limit [lexical_seeds]` → seeds are chosen by substring; there may be false
  positives ("license" also appears in "licenses" in a legal file)

The agent **must cite that limitation** to the user. It cannot say "this is
everything related to licensing".

---

### Step 5 — Analyze a specific function

```jsonc
→ reva_analyze_function { "target": "0x1001B0468", "detail": "summary" }
```

Returns:

```jsonc
← {
    "evidence_id": "ev_…",         // summary
    "normalized_result": {
      "parent_evidence_id": "ev_…" // ← the complete dossier
    },
    "coverage": { … },
    "relationship_coverage": { "callers": "complete", "callees": "unknown" }
  }
```

**`detail: "summary"` is the default.** This is deliberate: a complete function
dossier can be 200 KB and would flood the model's context.

To read the dossier:

```jsonc
→ reva_inspect_analysis_view {
    "source": { "kind": "retained-evidence", "evidence_id": "ev_<parent>" },
    "view": { "kind": "native", "facet": "pseudocode", "offset": 0, "limit": 128 }
  }
```

**The agent paginates.** Just as a human does not read a book in one sitting.

---

### Step 6 — Decompile

```jsonc
→ reva_decompile { "target": "0x10000449c" }
```

Real output:

```c
// -[ApiClient login:] — pseudo-C generated by Reva (ARM64)
__int64 __fastcall -[ApiClient login:](void)
{
  v0 = [NSURL URLWithString:@"https://api.audit-demo.com/v2/auth/login"];
  v0 = [NSMutableURLRequest requestWithURL:v0];
  [v0 setHTTPMethod:@"POST"];
  [v0 setValue:@"application/json" forHTTPHeaderField:@"Content-Type"];
  [v0 setValue:@"AuditDemo/2.4 (iPhone; iOS 17.0)" forHTTPHeaderField:@"User-Agent"];
  v19 = v0;
  v0 = [NSURLSession sharedSession];
  return objc_msgSend(v0, @selector(dataTaskWithRequest:completionHandler:), v19, 0);
}
```

**Here the agent reasons:**

- OBSERVED: URL `https://api.audit-demo.com/v2/auth/login`
- OBSERVED: POST method, header `Content-Type: application/json`
- OBSERVED: uses `NSURLSession` (not `Network` nor `libcurl`)
- INFERRED: the endpoint receives a login and returns a token
- UNKNOWN: the JSON body shape (it is in `-login:` of the caller, not here)

**That last point is crucial**: the agent knows something is missing and
**knows where to look for it**, instead of making it up.

---

### Step 7 — Follow the calls

```jsonc
→ reva_procedure_callers { "target": "0x1001B0468" }   // who calls it
→ reva_procedure_callees { "target": "0x1001B0468" }   // what it calls
```

Full graph:

```jsonc
→ reva_get_call_graph { "root": "0x10000449c", "direction": "callees", "depth": 2 }
```

Real:

```
2 nodes, 7 edges
coverage: complete
locations with evidence: 1

evidence_id: ev_d775a8d2caab0cfa11800ef2

{
  "depth": 2,
  "direction": "callees",
  "edges": [
    { "from": "0x10000449c", "kind": "call", "site": "0x1000044c0", "to": "0x100004874" }
  ]
}
```

**Unresolved indirect calls** (`blr`) show up here. That is the `unknown` the
agent must respect.

---

### Step 8 — See the real values

When a function decrypts or transforms data:

```jsonc
→ reva_trace_native_values { "target": "0x100004000", "max_depth": 1 }
```

```jsonc
→ reva_emulate { "target": "0x100004000", "args": ["buf:256", 16] }
```

Real:

```
OK · 3 instructions · 0.1 ms
end: ret
x0 = 0x0 (0)

Last instructions:
  0x100004000  cmp w2, #0x1
  0x100004004  b.lt 0x100004020
  0x100004020  ret
```

**The emulator does not run the binary.** It interprets ARM64 instructions in a
sandbox of registers and memory. The agent can "run" a decryption routine
without any risk.

```jsonc
→ reva_emulate_call { "address": "0x100004790" }
← emulates that call with the arguments the code prepares
```

---

### Step 9 — Compare versions

```jsonc
→ reva_find_changed_behavior { "old": "app_v8.4", "new": "app_v8.5" }
```

```jsonc
→ reva_match_native_functions {
    "left_observations":  { "kind": "retained-evidence", "evidence_id": "ev_…" },
    "right_observations": { "kind": "retained-evidence", "evidence_id": "ev_…" }
  }
```

It matches functions even if all the code moved or the binary is stripped, by:

1. Unique name
2. Normalized hash (branches and offsets masked)
3. Call propagation
4. Signature (strings + imports)
5. Instruction similarity (≥ 85%)

---

### Step 10 — Close with honesty

```jsonc
→ reva_audit_residual_unknowns {}
← a list of everything that remained unresolved
```

```jsonc
→ reva_export_evidence_bundle { "path": "C:\\analysis\\evidence.json" }
← complete, canonical, verifiable bundle
```

**The bundle is the proof.** Anyone can recompute the `evidence_id` and check
that the evidence was not tampered with.

---

## 4. What it does when the format is not an executable

`reva_open_binary` accepts **any file or folder**. The agent does not need to
know what it is:

```jsonc
→ reva_open_binary { "path": "C:\\app.apk" }
← artifact: com.reva.demo, 1 DEX, 2 classes, 6 methods
```

```jsonc
→ reva_open_binary { "path": "C:\\game.pck" }
← Godot PCK 4.2.1 (format 2): 4 files, 1 scripts
```

```jsonc
→ reva_open_binary { "path": "C:\\model.gguf" }
← GGUF: metadata, tensor declarations
```

**26 artifact formats** covered: APK, DEX, .NET, WASM, EVM, GGUF, safetensors,
IL2CPP, Godot PCK, LNK, IPS, BEAM, SQLite, PyInstaller, Deno, CUDA/HIP, .ko, Go,
Rust, PE certs/imports, DWARF, ELF deps, hardening, NuGet, pcap, HAR, SAZ,
firmware, Electron/ASAR.

For specific formats there is a dedicated tool:

```jsonc
→ reva_inspect_dotnet_assembly { "path": "C:\\app\\Loader.dll" }
← 6 types, 23 methods, 0 P/Invoke

→ reva_analyze_javascript_application { "input_path": "C:\\app" }
← 5 JS files, 2 imports, 3 routes, 3 endpoints, IPC 3↔4, 3 insecure settings

→ reva_inspect_firmware { "path": "C:\\fw.bin" }
← 6 regions (uimage, fdt, gzip, squashfs, xz, pem), 1 PEM private key
```

---

## 5. Errors: what to do when something fails

Errors are **not just text**: they have a code and a remediation.

```jsonc
← {
    "isError": true,
    "content": [{
      "type": "text",
      "text": "{\"error\":{
        \"code\":\"provider_missing\",
        \"message\":\"jadx is not installed\",
        \"remediation\":{\"action\":\"install jadx or set REVA_JADX\"}
      }}"
    }]
  }
```

| Code | Meaning | What the agent does |
|---|---|---|
| `provider_missing` | External tool missing | Tells the user how to install it; continues with partial data |
| `capability_unavailable` | That provider does not support the operation | Uses the alternative tool |
| `resource_constraint` | Response does not fit in the transport | Requests `detail: "summary"` and paginates |
| `evidence_integrity_mismatch` | The digest does not match | The evidence was tampered with or is from another version |
| `invalid_request` | Bad arguments | Fixes and retries; **does not repeat unchanged** |

**Never retry blindly.** Every error says what to do.

---

## 6. The 6 guided workflows

Reva exposes `prompts` the agent can load:

| Prompt | Purpose |
|---|---|
| `investigate_feature` | "Understand how X works in this app" |
| `compare_application_versions` | "What changed between 8.4 and 8.5?" |
| `verify_reconstruction` | "Is my reimplementation correct?" |
| `trace_crash` | "Why does it crash here?" |
| `audit_residual_unknowns` | "What remained unresolved?" |
| `prepare_bounded_process_capture` | "Design a controlled experiment" |

Each renders instructions with the real tool names:

```jsonc
→ prompts/get {
    "name": "investigate_feature",
    "arguments": { "feature": "license validation", "document": "App" }
  }
← step-by-step guidance with reva_trace_feature, reva_analyze_function, etc.
```

---

## 7. How it connects

### Automatic
```bash
reva setup
```
Detects Claude Code, Claude Desktop, Cursor, Codex, Gemini CLI. Shows the change,
asks for confirmation, makes a backup, installs the skill.

### Manual (Claude Desktop / Code)
```json
{
  "mcpServers": {
    "reva": {
      "command": "C:\\path\\reva.exe",
      "args": ["mcp"]
    }
  }
}
```

### HTTP (multiple clients)
```bash
reva mcp --http --port 8765
```
```
http://127.0.0.1:8765/mcp
```
Accepts local connections only. Each client has its own session.

---

## 8. A complete reasoning example

**User question**: *"How does this app validate the license?"*

```
Agent: reva_open_binary { path: "…\\App" }
       ← native, arm64, 22 functions, 3 classes

Agent: reva_inspect_imports {}
       ← Security, NetworkExtension, SwiftUI
       → INFERRED: uses Keychain and does networking. Very likely validates against a server.

Agent: reva_search_strings { query: "key" }
       ← 0x1001017B0 "Activation key is invalid or expired."
         0x100102350 "Could not verify your key. Check your connection…"
       → OBSERVED: there is an activation screen with error messages

Agent: reva_trace_feature { query: "license" }
       ← 1 seeds, 2 functions, coverage: unknown
       → the entry point is at 0x1001B0468

Agent: reva_analyze_function { target: "0x1001B0468", detail: "complete" }
       ← callers: complete, callees: unknown (there are unresolved blr)
       → OBSERVED: 1 caller, unresolved indirect calls

Agent: reva_decompile { target: "0x1001B0468" }
       ← return sub_100097258();

Agent: reva_procedure_callees { target: "0x1001B0468" }
       ← sub_100097258
       → OBSERVED: the thunk goes to sub_100097258

Agent: reva_get_call_graph { root: "0x1001B0468", direction: "callees", depth: 3 }
       ← 12 nodes, 31 edges, coverage: complete
       → OBSERVED: complete chain down to the network client

Agent: reva_trace_native_ui_action { action: "loginButtonPressed:" }
       ← connects the button with the validation flow

Agent: reva_audit_residual_unknowns {}
       ← 3 unknown: indirect calls, response content, server epoch

FINAL ANSWER:

  OBSERVED
  · The activation screen is in -[AuthGateViewController viewDidAppear:]
    (0x1001AE4A8). [ev_…]
  · Validation starts in -[AuthGateViewController validateSavedKey]
    (0x1001B0468), which delegates to sub_100097258. [ev_…]
  · The error messages indicate remote comparison:
    "Could not verify your key. Check your connection and try again."
    @ 0x100102350. [ev_…]
  · Imports Security.framework (Keychain) and uses NSURLSession. [ev_…]

  INFERRED
  · The key is stored in Keychain and revalidated against a server.

  UNKNOWN
  · The exact endpoint: network calls are resolved via blr in
    sub_100097258 (relationship_coverage.callees = unknown).
  · The server response content: not statically visible.
  · How the request is signed: requires following the HTTP client handle.

  EVIDENCE EXPORTED
  · bundle at C:\analysis\evidence.json (14 evidences, all verifiable)
```

---

## 9. Summary: what makes this AI good

| Without Reva | With Reva |
|---|---|
| The agent guesses | The agent reads |
| "Probably validates against a server" | "Imports Security + NSURLSession [ev_…]" |
| Does not know what is missing | Explicit `limitations` and `coverage` |
| Invents the endpoint | Says "unknown, it is behind a `blr`" |
| No proof | Verifiable `evidence_id` |

**The final rule**: Reva does not tell the model what to think. It gives it the
data, with its provenance and its limits. The model reasons over that.

And when it cannot know something, **it says so**. That is what separates a
technical analysis from a hallucination.
