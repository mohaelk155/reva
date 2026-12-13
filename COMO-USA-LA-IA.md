# Cómo una IA usa Reva para analizar cualquier binario

Este documento explica, paso a paso, cómo un agente (Claude, GPT, Cursor,
Codex…) analiza un binario desconocido usando Reva a través de MCP.

No es una guía de usuario: es el **contrato de trabajo** entre el agente y Reva.
Todo lo que sigue está verificado contra el binario real (`reva.exe`, v0.1.0,
82 herramientas MCP).

---

## 1. Qué recibe el agente

Cuando el agente arranca, Reva se registra como servidor MCP y le ofrece:

```
82 herramientas (tools)
 6 flujos guiados (prompts)
 + instrucciones del servidor (instructions)
```

Cada herramienta devuelve **`structuredContent`** con esta forma exacta:

```jsonc
{
  "schema": "reva.evidence/1",
  "operation": "reva_open_binary",
  "evidence_id": "ev_88c0993a4d76f31bd6871c7f",   // ← identidad verificable
  "normalized_result": { /* el resultado canónico */ },
  "raw_result": null,
  "analysis_profile": {
    "name": "reva-static",
    "provider": "reva",
    "version": "0.1.0",
    "format": "native",
    "arch": "arm64",
    "target_sha256": "572190aa…"
  },
  "coverage": {                  // ← ¿se examinó todo?
    "status": "complete",        // complete | partial | unknown
    "examined": 1,
    "total": 1,
    "exhausted": true
  },
  "locations": [ /* dónde se vio */ ],
  "limitations": [ /* qué NO se pudo determinar */ ],
  "relationship_coverage": {     // ← ¿se resolvieron todas las llamadas?
    "callers": "unknown",
    "callees": "unknown",
    "references": "unknown"
  }
}
```

**Esto es el núcleo de todo.** El agente no recibe "texto de un análisis": recibe
un objeto con la respuesta, su cobertura, sus limitaciones y su identidad.

---

## 2. Las cuatro reglas que el agente debe seguir

### Regla 1 — No inventar
Cada afirmación técnica se apoya en una evidencia:

> ❌ "La función `validateKey` hace la validación de licencia."
>
> ✅ "La función en `0x1001B0468` (`-[AuthGateViewController validateSavedKey]`)
> compara su argumento contra un literal y devuelve un booleano.
> [ev_d775a8d2caab0cfa11800ef2]"

### Regla 2 — Separar los tres estados

| Estado | Qué significa | Ejemplo |
|---|---|---|
| **OBSERVADO** | Leído directamente del binario | "El string `Activation key is invalid` está en 0x1001017B0" |
| **INFERIDO** | Heurística, emulación, deducción | "Probablemente compara contra un servidor: hay un `NSURLSession` referenciado" |
| **DESCONOCIDO** | No se puede determinar con la evidencia disponible | "El contenido de la respuesta HTTP no es visible estáticamente" |

### Regla 3 — Una lista vacía no prueba ausencia
```
coverage.status == "complete"  →  la lista vacía SÍ prueba ausencia
coverage.status == "partial"   →  no prueba nada
coverage.status == "unknown"   →  no prueba nada
```

Un ejemplo real de Reva:

```jsonc
"relationship_coverage": { "callers": "unknown" }
// ↑ significa: "no sé si esta función tiene más llamantes"
// NO significa: "esta función no tiene llamantes"
```

### Regla 4 — Leer `limitations` antes de concluir
Reva es explícito sobre lo que no puede ver:

```jsonc
"limitations": [
  "llamadas indirectas sin resolver (blr)",
  "regiones sin firma reconocida (posible cifrado)",
  "no IL-only: exporta funciones nativas vía VTableFixups"
]
```

Si el agente ignora `limitations`, miente sin querer.

---

## 3. El flujo completo

### Paso 0 — Descubrir qué puede hacer

```jsonc
→ reva_capabilities { "detail": "complete" }
← 82 herramientas agrupadas + proveedores disponibles + herramientas externas
```

```jsonc
→ reva_providers {}
← objdump ✓ instalado
  IDA     · no instalado
  Ghidra  · no instalado
  JADX    · no instalado
```

**Por qué importa**: si falta JADX, el análisis de APKs será parcial. El agente
debe saberlo antes de empezar, no después.

---

### Paso 1 — Abrir el objetivo

```jsonc
→ reva_open_binary { "path": "C:\\app\\Payload\\App.app\\App" }
```

Reva detecta el formato solo:

```
Binarios nativos (Mach-O/ELF/PE)  →  motor estático
Cualquier otro fichero o carpeta    →  motor de artefactos
```

Respuesta real:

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

**El `session_id` es la llave de todo lo que sigue.** Se guarda y se pasa en cada
llamada siguiente. Si no se pasa, Reva usa la última sesión abierta.

---

### Paso 2 — Panorama

```jsonc
→ reva_inspect_binary_layout {}
← segmentos, secciones, permisos, entry point, dylibs
```

```jsonc
→ reva_inspect_imports {}
← librerías importadas (Security, NetworkExtension, UIKit…)
```

```jsonc
→ reva_inspect_sections {}
← __text, __DATA_CONST, __LINKEDIT, __swift5_*
```

**Qué busca el agente aquí:**

| Señal | Qué indica |
|---|---|
| `Security.framework` | Keychain, cripto, certificados |
| `NetworkExtension` | VPN, proxy, pinning de TLS |
| `__swift5_types` | Es app Swift → `reva_swift` |
| `__objc_classlist` | Es ObjC → `reva_classes` |
| `CryptoKit` | Cripto de alto nivel (Secure Enclave) |
| `libcurl` / `mbedTLS` | Cripto embebida (más fácil de extraer) |

---

### Paso 3 — Inventario

**Por el layout** (lo barato):

```jsonc
→ reva_inspect_analysis_view { "view": "functions", "limit": 100, "offset": 0 }
→ reva_inspect_analysis_view { "view": "classes" }
→ reva_inspect_analysis_view { "view": "swift" }
→ reva_inspect_analysis_view { "view": "strings",  "limit": 200 }
```

**Por búsqueda** (lo dirigido):

```jsonc
→ reva_search_procedures { "query": "auth" }
← -[AuthGateViewController validateSavedKey]   @ 0x1001B0468
  -[AuthGateViewController beginInitialValidation] @ 0x1001AE8D0
  -[X85SecureLicenseClient authorizeIfNeeded]   @ 0x100016EF4

→ reva_search_strings { "query": "licen" }
← 0x1001017B0  "Activation key is invalid or expired."
  0x100101780  "This key is already active on another device."
  0x100102350  "Could not verify your key. Check your connection…"
```

**Regla práctica**: si hay símbolos, buscar por nombre es 100× más rápido que
leer el listado entero. Si está stripped, hay que ir por strings.

---

### Paso 4 — Trazar una funcionalidad

Esta es la herramienta más potente para empezar sin saber nada:

```jsonc
→ reva_trace_feature { "query": "license", "depth": 2, "max_functions": 300 }
```

Real, sobre un binario de prueba:

```
1 seeds, 2 functions
coverage: unknown (trazado heurístico a partir de semillas léxicas)
  limit [lexical_seeds]: seeds are chosen by substring: review those not
         belonging to the feature

evidence_id: ev_5d54021193c9d0c39a496d4c

{
  "core_callees": [
    { "address": "0x100004790", "name": "_mprotect", "called_by": ["_anti_debug"] }
  ]
}
```

**Cómo se lee esto:**

- `1 seeds` → encontró 1 punto de entrada por la palabra "license"
- `coverage: unknown` → **no** es un inventario completo, es heurístico
- `limit [lexical_seeds]` → las semillas se eligen por substring; puede haber
  falsos positivos ("license" también aparece en "licenses" de un fichero legal)

El agente **debe citar esa limitación** al usuario. No puede decir "esto es todo
lo relacionado con licencias".

---

### Paso 5 — Analizar una función concreta

```jsonc
→ reva_analyze_function { "target": "0x1001B0468", "detail": "summary" }
```

Devuelve:

```jsonc
← {
    "evidence_id": "ev_…",         // resumen
    "normalized_result": {
      "parent_evidence_id": "ev_…" // ← el dossier completo
    },
    "coverage": { … },
    "relationship_coverage": { "callers": "complete", "callees": "unknown" }
  }
```

**Por defecto `detail: "summary"`**. Esto es deliberado: un dossier completo de
una función puede ocupar 200 KB y llenar el contexto del modelo.

Para leer el dossier:

```jsonc
→ reva_inspect_analysis_view {
    "source": { "kind": "retained-evidence", "evidence_id": "ev_<parent>" },
    "view": { "kind": "native", "facet": "pseudocode", "offset": 0, "limit": 128 }
  }
```

**El agente pagina.** Igual que un humano no lee un libro de golpe.

---

### Paso 6 — Descompilar

```jsonc
→ reva_decompile { "target": "0x10000449c" }
```

Resultado real:

```c
// -[ApiClient login:] — pseudo-C generado por Reva (ARM64)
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

**Aquí el agente razona**:

- OBSERVADO: URL `https://api.audit-demo.com/v2/auth/login`
- OBSERVADO: método POST, header `Content-Type: application/json`
- OBSERVADO: usa `NSURLSession` (no `Network` ni `libcurl`)
- INFERIDO: el endpoint recibe un login y devuelve un token
- DESCONOCIDO: la forma del JSON del body (está en `-login:` del llamante, no aquí)

**Ese último punto es crucial**: el agente sabe que le falta algo y **sabe dónde
buscarlo**, en vez de inventarlo.

---

### Paso 7 — Seguir las llamadas

```jsonc
→ reva_procedure_callers { "target": "0x1001B0468" }   // quién lo llama
→ reva_procedure_callees { "target": "0x1001B0468" }   // a quién llama
```

Grafo completo:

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

**Aquí aparecen las llamadas indirectas no resueltas** (`blr`). Eso es el `unknown`
que el agente debe respetar.

---

### Paso 8 — Ver los valores reales

Cuando una función descifra o transforma datos:

```jsonc
→ reva_trace_native_values { "target": "0x100004000", "max_depth": 1 }
```

```jsonc
→ reva_emulate { "target": "0x100004000", "args": ["buf:256", 16] }
```

Real:

```
OK · 3 instrucciones · 0.1 ms
fin: ret
x0 = 0x0 (0)

Últimas instrucciones:
  0x100004000  cmp w2, #0x1
  0x100004004  b.lt 0x100004020
  0x100004020  ret
```

**El emulador no ejecuta el binario.** Interpreta las instrucciones ARM64 en un
sandbox de registros y memoria. El agente puede "ejecutar" una rutina de descifrado
sin riesgo.

```jsonc
→ reva_emulate_call { "address": "0x100004790" }
← emula esa llamada con los argumentos que prepara el código
```

---

### Paso 9 — Comparar versiones

```jsonc
→ reva_find_changed_behavior { "old": "app_v8.4", "new": "app_v8.5" }
```

```jsonc
→ reva_match_native_functions {
    "left_observations":  { "kind": "retained-evidence", "evidence_id": "ev_…" },
    "right_observations": { "kind": "retained-evidence", "evidence_id": "ev_…" }
  }
```

Empareja funciones aunque todo el código se haya movido o el binario esté
stripped, por:

1. Nombre único
2. Hash normalizado (saltos y offsets enmascarados)
3. Propagación por llamadas
4. Firma (strings + imports)
5. Parecido de instrucciones (≥ 85%)

---

### Paso 10 — Cerrar con honestidad

```jsonc
→ reva_audit_residual_unknowns {}
← lista de todo lo que quedó sin resolver
```

```jsonc
→ reva_export_evidence_bundle { "path": "C:\\análisis\\evidencias.json" }
← bundle completo, canónico, verificable
```

**El bundle es la prueba.** Cualquiera puede recalcular el `evidence_id` y
comprobar que la evidencia no fue manipulada.

---

## 4. Qué hace cuando el formato no es un ejecutable

`reva_open_binary` acepta **cualquier fichero o carpeta**. El agente no necesita
saber qué es:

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

**26 formatos de artefacto** cubiertos: APK, DEX, .NET, WASM, EVM, GGUF,
safetensors, IL2CPP, Godot PCK, LNK, IPS, BEAM, SQLite, PyInstaller, Deno,
CUDA/HIP, .ko, Go, Rust, PE certs/imports, DWARF, ELF deps, hardening, NuGet,
pcap, HAR, SAZ, firmware, Electron/ASAR.

Para el específico, hay herramienta dedicada:

```jsonc
→ reva_inspect_dotnet_assembly { "path": "C:\\app\\Loader.dll" }
← 6 types, 23 methods, 0 P/Invoke

→ reva_analyze_javascript_application { "input_path": "C:\\app" }
← 5 JS files, 2 imports, 3 routes, 3 endpoints, IPC 3↔4, 3 insecure settings

→ reva_inspect_firmware { "path": "C:\\fw.bin" }
← 6 regions (uimage, fdt, gzip, squashfs, xz, pem), 1 PEM private key
```

---

## 5. Errores: qué hacer cuando algo falla

Los errores **no son solo texto**: tienen código y remediación.

```jsonc
← {
    "isError": true,
    "content": [{
      "type": "text",
      "text": "{\"error\":{
        \"code\":\"provider_missing\",
        \"message\":\"jadx no está instalado\",
        \"remediation\":{\"action\":\"instala jadx o define REVA_JADX\"}
      }}"
    }]
  }
```

| Código | Qué significa | Qué hace el agente |
|---|---|---|
| `provider_missing` | Falta herramienta externa | Dice al usuario cómo instalarla; sigue con lo parcial |
| `capability_unavailable` | Ese proveedor no soporta la operación | Usa la herramienta alternativa |
| `resource_constraint` | La respuesta no cabe en el transporte | Pide con `detail: "summary"` y pagina |
| `evidence_integrity_mismatch` | El digest no cuadra | La evidencia fue manipulada o es de otra versión |
| `invalid_request` | Argumentos mal | Corrige y reintenta; **no repite igual** |

**Nunca reintentar a ciegas.** Cada error dice qué hacer.

---

## 6. Los 6 flujos guiados

Reva expone `prompts` que el agente puede cargar:

| Prompt | Para qué |
|---|---|
| `investigate_feature` | "Entiende cómo funciona X en esta app" |
| `compare_application_versions` | "¿Qué cambió entre 8.4 y 8.5?" |
| `verify_reconstruction` | "¿Es correcta mi reimplementación?" |
| `trace_crash` | "¿Por qué crashea aquí?" |
| `audit_residual_unknowns` | "¿Qué quedó sin resolver?" |
| `prepare_bounded_process_capture` | "Diseña un experimento controlado" |

Cada uno renderiza instrucciones con los nombres reales de las herramientas:

```jsonc
→ prompts/get {
    "name": "investigate_feature",
    "arguments": { "feature": "license validation", "document": "App" }
  }
← guía paso a paso con reva_trace_feature, reva_analyze_function, etc.
```

---

## 7. Cómo se conecta

### Automático
```bash
reva setup
```
Detecta Claude Code, Claude Desktop, Cursor, Codex, Gemini CLI. Muestra el
cambio, pide confirmación, hace backup, instala la skill.

### Manual (Claude Desktop / Code)
```json
{
  "mcpServers": {
    "reva": {
      "command": "C:\\ruta\\reva.exe",
      "args": ["mcp"]
    }
  }
}
```

### HTTP (varios clientes)
```bash
reva mcp --http --port 8765
```
```
http://127.0.0.1:8765/mcp
```
Solo acepta conexiones locales. Cada cliente tiene su propia sesión.

---

## 8. Un ejemplo completo de razonamiento

**Pregunta del usuario**: *"¿Cómo valida esta app la licencia?"*

```
Agente: reva_open_binary { path: "…\\App" }
        ← native, arm64, 22 functions, 3 classes

Agente: reva_inspect_imports {}
        ← Security, NetworkExtension, SwiftUI
        → INFERIDO: usa Keychain y hace red. Muy probable que valide contra servidor.

Agente: reva_search_strings { query: "key" }
        ← 0x1001017B0 "Activation key is invalid or expired."
          0x100102350 "Could not verify your key. Check your connection…"
        → OBSERVADO: hay una pantalla de activación con mensajes de error

Agente: reva_trace_feature { query: "license" }
        ← 1 seeds, 2 functions, coverage: unknown
        → el punto de entrada está en 0x1001B0468

Agente: reva_analyze_function { target: "0x1001B0468", detail: "complete" }
        ← callers: complete, callees: unknown (hay blr sin resolver)
        → OBSERVADO: 1 llamante, llamadas indirectas no resueltas

Agente: reva_decompile { target: "0x1001B0468" }
        ← return sub_100097258();

Agente: reva_procedure_callees { target: "0x1001B0468" }
        ← sub_100097258
        → OBSERVADO: el thunk va a sub_100097258

Agente: reva_get_call_graph { root: "0x1001B0468", direction: "callees", depth: 3 }
        ← 12 nodes, 31 edges, coverage: complete
        → OBSERVADO: cadena completa hasta el cliente de red

Agente: reva_trace_native_ui_action { action: "loginButtonPressed:" }
        ← conecta el botón con el flujo de validación

Agente: reva_audit_residual_unknowns {}
        ← 3 unknown: llamadas indirectas, contenido de respuesta, epoch del servidor

RESPUESTA FINAL:

  OBSERVADO
  · La pantalla de activación está en -[AuthGateViewController viewDidAppear:]
    (0x1001AE4A8). [ev_…]
  · La validación arranca en -[AuthGateViewController validateSavedKey]
    (0x1001B0468), que delega en sub_100097258. [ev_…]
  · Los mensajes de error indican comparación remota:
    "Could not verify your key. Check your connection and try again."
    @ 0x100102350. [ev_…]
  · Importa Security.framework (Keychain) y usa NSURLSession. [ev_…]

  INFERIDO
  · La key se guarda en Keychain y se revalida contra un servidor.

  DESCONOCIDO
  · El endpoint exacto: las llamadas de red se resuelven por blr en
    sub_100097258 (relationship_coverage.callees = unknown).
  · El contenido de la respuesta del servidor: no es visible estáticamente.
  · Cómo se firma la petición: requiere seguir el handle del cliente HTTP.

  EVIDENCIAS EXPORTADAS
  · bundle en C:\análisis\evidencias.json (14 evidencias, todas verificables)
```

---

## 9. Resumen: lo que hace buena a esta IA

| Sin Reva | Con Reva |
|---|---|
| El agente adivina | El agente lee |
| "Probablemente valida contra un servidor" | "Importa Security + NSURLSession [ev_…]" |
| No sabe qué le falta | `limitations` y `coverage` explícitos |
| Inventa el endpoint | Dice "desconocido, está tras un `blr`" |
| Sin prueba | `evidence_id` verificable |

**La regla final**: Reva no le dice al modelo qué pensar. Le da los datos, con
su procedencia y sus límites. El modelo razona sobre eso.

Y cuando no puede saber algo, **lo dice**. Eso es lo que separa un análisis
técnico de una alucinación.
