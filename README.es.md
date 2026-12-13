# Reva

Ingeniería inversa de lo que sea: binarios Mach-O (iOS/macOS), ELF (Android/Linux), PE
(Windows) y DOS de 16 bits, ARM64 y x86-64, con decompilador y emulador ARM64 propios; apps
(APK/DEX, IPA, .deb de Theos, .NET, Electron, webs), firmware, capturas, crashes y 50
formatos de artefacto; y comportamiento en ejecución (procesos con PTY, navegador, Android
por adb, Frida). Ghidra, IDA, Hopper y JEB como proveedores opcionales gestionados.
Español e inglés. Servidor MCP con evidencias (105 herramientas). Núcleo en Rust · app de
escritorio Tauri 2 + React · CLI `reva`.

## Compilar la app en Windows

1. Doble clic en `scripts\build-windows.cmd`.
   Instala con winget lo que falte (Rust, Node.js, Visual Studio Build Tools con C++),
   pasa los tests y genera los instaladores. La primera vez tarda bastante.
2. Resultado:
   - Instaladores: `target\release\bundle\msi\Reva_0.1.0_x64_en-US.msi` y `target\release\bundle\nsis\Reva_0.1.0_x64-setup.exe`
   - App sin instalar: `target\release\reva-desktop.exe` · CLI: `target\release\reva.exe`

Modo desarrollo con recarga en caliente: `powershell -ExecutionPolicy Bypass -File scripts\build-windows.ps1 -Dev`.
En WSL/Linux: `./scripts/build-linux.sh --deps`. Instaladores de las 3 plataformas sin
tocar tu máquina: sube el repo a GitHub y lanza el workflow **Instaladores** (`.github/workflows/release.yml`).

## Iteración 11 — Todo lo de REA, y más ✅

Comparado con REA (morluto/rea), Reva cubre ya todas sus capacidades y añade lo propio.
Todo funciona igual desde la CLI, el servidor MCP y la app (panel **Laboratorio**).

### En vivo (`crates/reva-live`)
- **Procesos** (`reva run`, `reva_capture_process`): ejecución acotada con **PTY nativo**
  (ConPTY en Windows) o tuberías, **interacciones guionizadas** (`expect`/`send`), código de
  salida y señal, **ficheros creados/modificados/borrados** (con SHA-256) y, en Linux,
  **syscalls** con strace. `reva compare-runs` / `reva_compare_process_runs` comparan
  ejecuciones (salida normalizada, código, ficheros, syscalls).
- **Navegador** (`reva browse`, `reva_analyze_website_live`): Chrome/Edge/Brave headless por
  DevTools Protocol: estructura (formularios, scripts, iframes, frameworks, globals propias,
  storage), red (peticiones, terceros, websockets, contenido mixto), cookies sin valores,
  consola, excepciones, cabeceras de seguridad, interacciones (click/fill/submit/eval),
  captura de pantalla y descarga de los scripts.
- **Android por adb** (`reva adb`): dispositivos, estado de seguridad (root, SELinux,
  arranque verificado), paquetes, permisos concedidos, extracción de APK, procesos,
  conexiones y logcat.
- **Frida** (`reva frida`, `reva_frida_trace`): hooks ObjC, Java, exports nativos y
  direcciones, con argumentos, retorno y pila; local, USB o remoto. *(Mejora sobre REA.)*

### Proveedores gestionados (`crates/reva-backends`)
- `reva doctor` / `reva_doctor`: estado de Ghidra (con su Java), IDA, Hopper, JEB, Rizin,
  objdump, JADX, Apktool, adb, WABT, Frida, pwntools, unblob, Binwalk, TShark y sigrok, de
  los puentes MCP, de lo que hay en vivo y de los agentes; `--deep` hace una prueba real de
  Ghidra headless.
- `reva tools install ghidra|java|jadx|apktool|adb|rizin|wabt|frida|pwntools|unblob`:
  instala en `~/.reva/tools` desde las releases oficiales (verifica el SHA-256 cuando el
  origen lo publica). IDA, Hopper y JEB son comerciales: instrucciones (Hopper con `--approve`).
- `reva external ghidra|ida|hopper <fichero> [--function f]` / `reva_external_analyze`:
  análisis headless con scripts de exportación propios (funciones con firma, memoria,
  imports, exports, strings y descompilación con llamantes/llamadas), cacheado por SHA-256.
  Ghidra cubre también DOS de 16 bits y NE.
- `reva bridge <ida|jeb|ghidra|URL> [herramienta]` / `reva_external_bridge`: cliente MCP
  (Streamable HTTP + SSE) para el plugin MCP de IDA, JEB u otro servidor de RE.
- `reva toolbox wasm2wat|checksec|capinfos|extract_firmware` para contrastar resultados.
- `reva update`: actualiza Reva (git + cargo, o `REVA_UPDATE_URL`) y las herramientas.

### Formatos nuevos
Crashes de Linux (volcados ELF `ET_CORE` con hilos, registros, ficheros mapeados, módulo
que falla y pila inferida; informes de apport), **DOS de 16 bits** (MZ, NE, .COM con
desensamblado 8086 e INT 21h resueltas, empaquetadores), **mitmproxy** (tnetstring),
proyectos **JEB**, extracción de **Godot PCK**, **IPA** (FairPlay, frameworks, motor,
detección de jailbreak, dylibs inyectadas) y **.deb de jailbreak** (rootless/rootful/roothide,
scripts del mantenedor, filtro de MobileSubstrate y **clases y métodos hookeados** leídos de
los símbolos de Logos). *(IPA y .deb: mejora sobre REA.)*

### Laboratorio (`crates/reva-lab`) — resultados comprobables
- `reva patch` / `reva_patch_binary`: parches por dirección u offset en ELF, PE y Mach-O
  (fino o fat), con atajos ARM64 y x86 (`nop`, `ret`, `return:V`, `jmp:`, `call:`),
  comprobación de bytes y desensamblado antes/después; siempre a un fichero nuevo.
- `reva verify` / `reva_verify_reconstruction`: **differential** (original y reconstrucción
  con los mismos casos), **oracle** (un keygen reconstruido produce claves que el original
  acepta; probado con 40 nombres) y **byte_compare** (compila la función reconstruida y la
  compara instrucción a instrucción con la original).
- `reva tweak <binario> --class X` / `reva_generate_theos_tweak`: proyecto Theos completo
  (Tweak.x con `%hook` tipados desde el type encoding, Makefile rootless/rootful/roothide,
  control, filtro y script de Frida equivalente). *(Mejora sobre REA.)*
- `reva audit-release-exposure`: source maps con código fuente, DWARF/PDB, claves y tokens,
  .git/.env, rutas del equipo de compilación y hosts internos/staging (APK/IPA por dentro).
- `reva environment-build web|desktop`: sesión HAR/mitmproxy → servidor de reproducción +
  `tools.json` (cada endpoint como herramienta) + registro para evaluar + Docker; app de
  Linux → contenedor Xvfb + noVNC para amd64/arm64 con dependencias deducidas de DT_NEEDED.

### MCP y agentes
- 105 herramientas (23 nuevas). `REVA_MCP_OUTPUT_SCHEMA_PROFILE=compact|full` anuncia
  `outputSchema` (el compacto ≤ 4096 bytes); `REVA_MCP_INPUT_SCHEMA=compact` reduce
  `tools/list`.
- HTTP: `--token` (o `REVA_MCP_TOKEN`; obligatorio fuera de loopback) y `--allow-exec`
  (las herramientas que ejecutan programas están desactivadas por HTTP salvo que lo pidas).
- `reva setup` añade **Grok Build** (`~/.grok/config.toml` y su skill);
  `reva setup --plugin <carpeta>` genera el **plugin de Claude Code** (marketplace + MCP +
  skill).
- App de escritorio: botón **Laboratorio** con todas las herramientas (formulario generado
  desde su esquema, resultado con evidencia y limitaciones).

## Iteración 10 — Idiomas, todos los formatos e IA (MCP) ✅

### Idioma español / inglés
- App: selector **ES | EN** en la barra superior; cambia en caliente y se recuerda (`localStorage reva.lang`).
  Por defecto español (o el idioma del sistema si no es español).
- CLI: `--lang en` en cualquier comando (o `REVA_LANG=en`). `reva --lang en --help`, `reva audit app --lang en --format md`.
- Los datos técnicos (nombres, direcciones, strings del binario) nunca se traducen.

### Modelo de evidencias
Cada resultado nuevo es una **evidencia** (`reva-core::evidence`): `evidence_id` canónico (`ev_` + SHA-256 del
JSON canónico), `normalized_result`, `raw_result`, `analysis_profile`, `coverage` (complete / partial / unknown,
con `next_offset`/`exhausted`), `locations`, `limitations` y `relationship_coverage`. Se distingue lo
**observado**, lo **inferido** y lo **desconocido**; una lista vacía solo prueba ausencia con cobertura completa.
Se guardan en SQLite por SHA-256 + arquitectura y se exportan como paquete verificable.

### Formatos nuevos (`reva inspect <fichero|carpeta>` detecta solo)
| Crate | Qué cubre |
|---|---|
| `reva-artifacts` | 26 formatos: firmas APK v1/v2/v3/v3.1, AndroidManifest/resources.arsc, Flutter, NuGet, GGUF, safetensors, IL2CPP (v24–v39), Godot PCK (suelto/embebido), LNK, IPS de Apple, BEAM, WASM (validación + WAT), EVM (selectores, mutabilidad), SQLite, PyInstaller, Deno compile, CUDA/HIP, módulos .ko, Go (buildinfo, pclntab), Rust (cargo-auditable), certificados e imports PE (imphash), DWARF, dependencias y notas ELF, hardening (ELF/PE/Mach-O) |
| `reva-dotnet` | Metadatos ECMA-335, firmas legibles, **CIL desensamblado** con tokens resueltos, P/Invoke y dependencias nativas, atributos, ofuscadores, bundles single-file |
| `reva-android` | APK/DEX: clases, métodos, **Dalvik desensamblado**, llamadas, APIs sensibles con su llamante, JNI, URLs y secretos, frameworks; JADX opcional |
| `reva-web` | Electron/JS: ASAR, imports, rutas de servidor, endpoints, IPC main↔renderer, contextBridge, webPreferences inseguros, source maps, add-ons N-API, fuses |
| `reva-firmware` | Regiones (uImage, FDT, SquashFS, gzip/xz/lzma, cpio, ext, UBI, JFFS2, TRX, PEM, UEFI…), entropía, **extracción recursiva segura**, triage y handoff a unsquashfs/jefferson/ubireader |
| `reva-capture` | pcap/pcapng nativo (DNS, SNI/ALPN, HTTP), HAR/SAZ, sigrok, plists/perfiles/bundles .app, strace, Procmon CSV, plan de captura acotada, webs guardadas, inventario de instalaciones; TShark/sigrok-cli opcionales |
| `reva-insight` | Grafo de llamadas, rutas (`trace path`/`build-path`), `trace feature`, valores en sitios de llamada (estático + emulación), acciones de UI, comparación de funciones por dimensiones, emparejado, cambios de comportamiento, comparación de artefactos, desconocidos residuales, proveedores (IDA, Ghidra, Hopper, Rizin, objdump) |

Ninguna herramienta externa es obligatoria: si falta, el resultado lo dice con su remedio (`provider_missing`).

### IA: servidor MCP ampliado (`reva-mcp`)
- `reva mcp [binario]` (stdio) o `reva mcp --http --port 8765` (`POST/DELETE /mcp`, una sesión por cliente,
  solo loopback salvo `--allowed-hosts`, validación de Host/Origin).
- 82 herramientas: las 16 de siempre (misma salida) + `reva_open_binary`, `reva_trace_feature`, `reva_find_changed_behavior`,
  `reva_analyze_android_apk`, `reva_inspect_dotnet_assembly`, `reva_inspect_firmware`… (`reva_capabilities` las lista).
- Contrato: texto + `structuredContent` con la evidencia; errores `invalid_request`, `capability_unavailable`,
  `resource_constraint`, `evidence_integrity_mismatch`, `provider_missing` con `remediation.action`;
  `detail: summary|complete`; paginación `offset/limit`.
- 6 prompts: `investigate_feature`, `compare_application_versions`, `verify_reconstruction`, `trace_crash`,
  `audit_residual_unknowns`, `prepare_bounded_process_capture`.
- `reva setup` detecta Claude Code, Claude Desktop, Cursor, Codex y Gemini CLI, muestra el diff, pide
  confirmación, hace copia de seguridad e instala la skill (`docs/agent-skill/SKILL.md`, también en inglés).
  `--agent claude-code`, `--dry-run`, `-y`.

### Comandos nuevos
```
reva inspect <ruta> [--kind K] [--json]      reva inspect x --list
reva android <apk> [--method 'Lpkg/C;->m'] [--jadx dir]
reva dotnet  <dll> [--method Tipo::Metodo]
reva web     <carpeta|app.asar|.js>
reva firmware <img> [--extract dir]
reva capture <pcap|har|saz|sr|strace|csv> [--tshark]
reva capture-plan <app> --platform windows --seconds 60
reva compare <a> <b> [--behavior] [--func A[:B]]
reva trace <bin> path|build-path|feature|values|ui|graph|unknowns <arg> [--to B]
reva evidence <bin> [--export bundle.json]
reva providers
reva setup [--agent X] [--dry-run] [-y]
reva mcp [bin] [--http --host 127.0.0.1 --port 8765 --allowed-hosts h1,h2]
```
Fixtures de todos los formatos: `fixtures/artifacts/` (se regeneran con `fixtures/src/gen_dex.py` y `gen_artifacts.py`).

## Iteración 9 — Decompilador, ELF/PE y Swift ✅

### Decompilador a pseudo-C (ARM64) — pestaña **Pseudo-C**, tecla **F5** o **Tab**
`crates/reva-decomp` (Rust puro):
- **Lifting** de cada instrucción a RTL (aritmética, lógicas, bitfields, `csel/cset`,
  `ccmp` encadenados, cargas/stores con pre/post-índice y pares, `adrp+add`, saltos).
- **Liveness** de registros y flags → solo se crean variables (`a1…`, `v19`, `var_30`)
  para lo que sigue vivo; expresiones propagadas, prólogos/epílogos eliminados
  (también con *shrink-wrapping*), registros constantes (`adrp x19`) propagados.
- **Llamadas** con su aridad (tabla de libc/ObjC + parámetros reales de las funciones
  internas), variádicas de Darwin reconstruidas desde la pila (`printf("%s", x)`),
  `objc_msgSend` como `[recv sel:arg]`, imports por GOT/IAT, strings y globales por nombre.
- **Estructuración**: dominadores, post-dominadores y bucles naturales →
  `if/else if/else`, `while`, `do … while`, `switch` (tablas de saltos), `break/continue`
  y `goto` solo si no hay alternativa (≤ 3 en todos los fixtures).
- Cada línea lleva su dirección: clic = seleccionar, doble clic = ir.
- También en CLI (`reva decompile fichero [función] [--addrs] [--json]`), RPC,
  Python (`reva.decompile(ea)`, `ida_hexrays.decompile(ea)`) y MCP (`reva_decompile`).

```c
void __fastcall xor_decrypt(__int64 a1, __int64 a2, __int64 a3, __int64 a4)
{
  if ((int)a3 >= 1) {
    v8 = a3; v9 = a1;
    do {
      *(_BYTE *)v9 = *(_BYTE *)v1 ^ a4;
      v1++; v8--; v9++;
    } while (v8 != 0);
  }
  *(_BYTE *)(a1 + (int)a3) = 0;
}
```

### ELF y PE (ARM64 y x86 / x86-64)
- `goblin` traduce ELF/PE al mismo modelo que Mach-O: segmentos `PT_LOAD`/secciones PE,
  símbolos (`.dynsym`/`.symtab`, exports), PLT de AArch64 y x86-64 → stubs de imports,
  relocaciones (`RELATIVE`, `GLOB_DAT`, `JUMP_SLOT`, base relocations de PE) e IAT,
  funciones desde `.pdata` (PE) y punteros a código en datos.
- Análisis **x86 / x86-64** (yaxpeax-x86): funciones por descenso recursivo, bloques/CFG,
  xrefs RIP-relativas a strings y datos, `call [rip+x]` → nombre del import, thunks
  `j_…`, PLT hacia símbolos propios. Listado, grafo, diff, auditoría, Python y MCP
  funcionan igual; el emulador y el decompilador son de ARM64 (avisan con claridad).
- El emulador sigue la PLT de ELF hacia el código local: en `Native_arm64.so` la
  auditoría descifra `https://secret.example.com` igual que en Mach-O.

### Swift
- **Nombres desmangleados** (Swift 5 `$s…`, legacy `_Tt…`, C++ Itanium, MSVC, Rust) con
  `symbolic-demangle`: listado, grafo, inspector y tabla de funciones muestran
  `Vault.unlock`; la forma completa (`Demo.Vault.unlock(Swift.String) -> Swift.Bool`)
  queda en la cabecera de la función y en la búsqueda.
- **Metadatos Swift** (`__swift5_types`, `__swift5_fieldmd`, `__swift5_protos`,
  `__swift5_proto`): clases, structs y enums con sus campos y tipos (`String?`,
  `[Int]`, referencias simbólicas), vtables, protocolos y conformidades. Pestaña
  **Clases → Swift**, `reva swift`, `reva.swift()`, MCP `reva_swift`, tabla en el informe.

```swift
class Demo.Vault: Demo.Securable {
    var key: String
    var attempts: Int
    // vtable method: Demo.Vault.unlock(Swift.String) -> Swift.Bool  @ 0x100004038
}
```

## Iteración 8 — Diff, ofuscación y emulación ✅

### Diff entre versiones (botón **Diff…** o `reva diff antiguo nuevo`)
Empareja funciones aunque todo el código se haya movido o el binario esté stripped:
1. **nombre** único (símbolos y métodos ObjC `-[Clase sel]`, estables entre builds);
2. **hash normalizado** (saltos, ADR/ADRP, literales y offsets de página enmascarados);
3. **propagación por llamadas** (llamados en la misma posición, único llamante);
4. **firma** (strings usadas + llamadas a imports y funciones con nombre);
5. **parecido** de instrucciones (≥ 85 %, mismo nº de bloques).

Muestra funciones modificadas (ordenadas por cuánto cambian), nuevas, eliminadas e
idénticas; strings nuevas/eliminadas; clases y métodos/ivars añadidos o quitados;
**claves, constantes criptográficas y secretos que cambian**; y cualquier función
**lado a lado** alineada instrucción a instrucción. Exporta a HTML/MD/JSON/TXT.
También: `reva-desktop antiguo nuevo` abre los dos y compara directamente.

### Ofuscación (etapa 13) + emulación
Las heurísticas de la etapa 13 (flattening, VM, XOR, predicados opacos, `udf`,
thunks, confusión de símbolos, tablas mezcladas, secciones cifradas) ahora además
**emulan cada llamada a una rutina de descifrado con sus argumentos reales** y
muestran el texto descifrado: en el fixture, `_xor_decrypt` desde `main` →
`"https://secret.example.com"` sin tocar nada.

### Emulador ARM64 (`crates/reva-emu`, Rust puro, sin Unicorn)
- **Inspector → Emular** (desde una instrucción `BL`: emula esa llamada con los
  argumentos que prepara el código, búferes en pila incluidos; si no, la función
  con tus argumentos: `123`, `0x10`, `"texto"`, `hex:de ad`, `buf:256`).
- Resultado: x0 (y la string a la que apunta), memoria escrita con el texto que
  aparece, llamadas a imports, traza y registros.
- Enteros completos (aritmética, lógica, bitfields, multiplicación/división,
  flags, condicionales, cargas/almacenamientos de todos los modos, pares,
  exclusivas), PAC como NOP, SIMD básico; `strlen/memcpy/memset/malloc/strcmp…`
  emulados; `svc`, `brk/udf`, recursión infinita y límite de pasos paran limpio.
- Verificado contra ejecución nativa del mismo C: un intérprete de 315 bloques con
  4 programas aleatorios y la máquina de estados aplanada dan exactamente el mismo
  resultado.
- CLI `reva emu binario función args…` / `reva emu binario 0xSITIO --call`;
  Python `reva.emulate("_f", "buf:64", 0x10, 26)` y `reva.emulate_call(0x…)`.

### Claude puede usar Reva directamente (servidor MCP)
`reva mcp [binario]` es un servidor MCP por stdio con 13 herramientas: abrir,
info, funciones, función con desensamblado, xrefs, strings, clases, búsqueda,
lectura de bytes, ANALIZAR TODO, emulación, renombrar y comentar. Configuración en
Claude Desktop / Claude Code:

```json
{ "mcpServers": { "reva": { "command": "C:\\ruta\\reva.exe", "args": ["mcp", "C:\\ruta\\App"] } } }
```

Así puedes pedir "¿qué hace -[LoginVC validate:]?" o "descifra las strings de
este binario" y el asistente consulta el binario real (y los renombres que haga
se guardan en tu base de datos).

### Tu trabajo se guarda (SQLite)
Renombres, comentarios y la nueva pestaña **Notas** se guardan en una base SQLite
indexada por el **SHA-256 del binario** y la arquitectura: al reabrir el mismo
fichero (aunque lo muevas o renombres) vuelve todo. También desde Python/CLI.
Ubicación: `%APPDATA%\Reva\reva.db` (Windows), `~/Library/Application Support/Reva`
(macOS), `~/.local/share/reva` (Linux); `REVA_DB=ruta` para otra, `REVA_DB=off` para
desactivarla.

## Iteración 7 — Grafo de flujo (CFG) y grafo de llamadas ✅

Pestaña **Grafo** (o **Espacio** desde el desensamblado, como en IDA):

- **Flujo (CFG)**: bloques con su código, aristas verde (salto tomado), roja (no
  tomado), azul (incondicional), morada (switch); bucles discontinuos; entrada en
  verde y salidas en rojo. Clic selecciona, doble clic sigue el salto, la dirección
  seleccionada se mantiene a la vista. Zoom con la rueda, arrastrar para moverse,
  minimapa, **Ajustar** y **1:1**; con poco zoom se pinta solo la forma (rápido).
- **Llamadas**: centrado en una función con N niveles de llamantes ↑ y llamadas ↓,
  con o sin imports; **grafo de una clase ObjC** (módulo) y **caminos entre dos
  funciones** (todas las funciones que están en algún camino A → B, con el más
  corto resaltado; si solo existe al revés lo dice). Cada nodo muestra llamantes,
  llamadas y cuántos vecinos quedan fuera (+N↑/↓). Doble clic recentra; el panel
  del nodo abre desensamblado, CFG o "camino hasta aquí". Botón **Grafo de
  llamadas** también en el inspector.

Layout propio por capas (`crates/reva-graph`, Sugiyama): ruptura de ciclos,
capas con ancho máximo (un switch de 160 casos se reparte en filas en vez de
una fila infinita), minimización de cruces por baricentro, nodos ficticios para
aristas largas y puertos repartidos. 315 bloques / 552 aristas en 8 ms; 3000
nodos en 0,1 s. Fixture `fixtures/Graphs_arm64` (intérprete con 315 bloques y un
módulo de red de 60 funciones con recursión).

## Iteración 6 — Python compatible con IDAPython ✅

Consola Python dentro de la app (botón **Python** o `Ctrl+Shift+P`) y scripts desde
el CLI. Los módulos `idc`, `idautils`, `idaapi` e `ida_*` (funcs, bytes, name,
segment, xref, ua, lines, nalt, kernwin, entry, auto) imitan la API de IDAPython,
así que muchos scripts de IDA funcionan tal cual. Además, la API nativa `reva`:

```python
import reva
for f in reva.functions():                       # 162k funciones en 0,4 s
    if "login" in f.name:
        print(hex(f.start), f.name, [hex(c) for c in f.callers()])
reva.set_name(0x100004124, "predicado_opaco")   # se ve al momento en la interfaz
reva.jump(0x100004124)                           # mueve la vista (idc.jumpto también)
r = reva.audit()                                 # ANALIZAR TODO como dict
reva.find_bytes("01 10 00 d4")                   # svc #0x80, con comodines ??
```

| | |
|---|---|
| Consola | estado persistente, la última expresión se muestra, bloques con autoindentado, historial ↑↓, direcciones clicables en la salida, `here()` = selección actual |
| Scripts | **Ejecutar script…** (o `reva script binario script.py args…`), `sys.argv`, `__file__`, imports junto al script |
| Integración | renombres y comentarios desde Python se reflejan al momento en todas las vistas; `jumpto()` navega |
| Robustez | Python corre en **proceso aparte** (tu Python, con tus paquetes de pip): un bucle infinito se para con **Detener** sin cerrar Reva; la app no depende de ninguna DLL de Python |
| Detección | `REVA_PYTHON` → `py -3` → `python` → `python3` |

CLI: `reva python binario` (consola en terminal), `reva python binario -c "código"`,
`reva script binario script.py [args]`. Ejemplos en `examples/scripts/`.

## Iteración 5 — ANALIZAR TODO ✅

Un botón (o `Ctrl+Shift+A`, o `reva audit fichero`) ejecuta **14 etapas en paralelo** con
progreso en vivo. Cada hallazgo lleva **dirección clicable, evidencia concreta, gravedad y
confianza**; las técnicas de protección incluyen además **cómo deshacerlas**.

| # | Etapa | Qué detecta |
|---:|---|---|
| 1 | Formato y estructura | tipo, plataforma, UUID, cifrado FairPlay, segmentos W+X, PIE, **firma y entitlements** (get-task-allow, privados…), dependencias, **librerías estáticas por huella con versión** (OpenSSL, BoringSSL, Firebase, Unity, Flutter, Frida…) |
| 2 | Símbolos | stripped, sub_ %, imports por librería, débiles, PAC |
| 3 | Clases | categorías que sustituyen métodos, +load, Swift/C++ |
| 4 | Funciones | huecos sin analizar, funciones recuperadas, gigantes |
| 5 | Strings | categorías, secretos (base64/JWT decodificados), **strings cifradas con XOR de 1 byte (descifradas)**, huérfanas, escondidas entre relleno |
| 6 | Grafo de llamadas | fan-in/out, subsistemas, profundidad desde main, recursión (SCC) |
| 7 | Puntos de entrada | LC_MAIN, constructores, +load/+initialize, callbacks, delegates, secuencia de arranque |
| 8 | Recursos | ficheros embebidos por cabecera (PNG, ZIP, SQLite, Mach-O, PEM…), blobs base64 |
| 9 | Criptografía | constantes (AES, SHA, MD5, ChaCha, CRC32, curvas…), APIs con sitio de llamada, **parámetros de CCCrypt leídos de los registros** (AES-256-CBC…), **claves/IV embebidos**, PEM |
| 10 | Red | mapa de endpoints (URL/dominio/IP/WebSocket), pila de red, método/cabeceras/User-Agent, **TLS pinning**, ATS |
| 11 | Persistencia | Keychain, NSUserDefaults (+claves), SQLite, NSKeyedArchiver, Core Data, rutas |
| 12 | Alteraciones de control | swizzling, dlopen/dlsym (**APIs ocultas tras dlsym**), anti-debug, **syscalls inline `svc #0x80` con número**, jailbreak/Frida, mprotect, enumeración de imágenes |
| 13 | Ofuscación | control-flow flattening, VM, **rutinas de descifrado XOR**, predicados opacos (rama siempre/nunca), `udf` dentro de funciones, cadenas de thunks, confusión de símbolos, tablas de punteros mezclados, secciones custom/alta entropía |
| 14 | Informe | resumen en 5 puntos, **puntuación de dificultad 1–10 con motivos**, inventario de secretos y endpoints |

Informe exportable en **HTML autocontenido** (imprimible a PDF), Markdown y JSON.
Fixture de verificación `fixtures/Audit_arm64` con 26 técnicas plantadas: las detecta
todas sin falsos positivos en los demás fixtures. Binario de 34 MB: 0,3 s.

```bash
reva audit App                         # resumen en pantalla con progreso por etapa
reva audit App --format html -o informe.html
```

## Iteración 4 — App de escritorio ✅

| Pieza | Estado |
|---|---|
| App nativa Tauri 2 con **icono propio** (prisma sobre código) · `.msi`/`.exe`/`.dmg`/`.AppImage`/`.deb` | ✅ (`.deb` generado y probado aquí; el resto vía script/CI) |
| Abrir con diálogo nativo, **arrastrar y soltar**, o por línea de comandos (`reva-desktop fichero`) | ✅ |
| Panel de estructura: **clases → métodos → IMP**, funciones (paginadas, 160k+), segmentos/secciones, imports | ✅ |
| Desensamblado **virtualizado** anotado: destinos clicables, `loc_`, msgSend resuelto, ivars, comentarios | ✅ |
| Cabecera de función con **llamantes y llamados** navegables | ✅ |
| **Inspector**: dirección, función+offset, sección, string, msgSend, ivar, bytes, xrefs | ✅ |
| **Búsqueda global** (funciones, métodos, strings, imports, clases, símbolos, direcciones) — 26 ms sobre ~195k entradas | ✅ |
| Pestañas: Desensamblado · Funciones · Strings (por categoría) · Clases · Info (tiempos y diagnósticos) | ✅ |
| Atajos IDA: `G` ir a · `X` xrefs · `N` renombrar · `;` comentar · `Enter` seguir · `Esc`/`Alt+←→` historial · `Ctrl+K` buscar · `Ctrl+E` exportar · `Ctrl+O` abrir | ✅ |
| **Renombrar** se propaga a todas las llamadas, la búsqueda y las listas | ✅ |
| Exportar desde la app (clase/prefijo/función/todo · md/txt/json/html) | ✅ |

Probado con la app real (WebKitGTK bajo Xvfb, clics y teclado reales): abrir, navegar
clases → métodos, buscar, ir a, xrefs, renombrar, strings, info; y con el binario de
34 MB (162.176 funciones, carga en 2,2 s, scroll fluido).

(Persistencia, diff y emulación: ver iteración 8.)


## Estado: Iteraciones 1, 2 y 3 completadas ✅

### Iteración 3 — Exportador "todo en uno"

```bash
reva export App --class AuthGateViewController --depth 2              # → App_AuthGateViewController.md
reva export App --prefix "-[AuthGateViewController" --format html     # HTML navegable
reva export App --function _main --function _dispatch --depth 3 -o x.txt
reva export App --range 0x100004000-0x100004114 --format json
reva export App --contains Network --depth 1
reva export App --all --format txt -o todo.txt                        # binario completo
```

| Pieza | Estado |
|---|---|
| Selección por **prefijo**, **clase** (con categorías, `+` y `-`), texto, **rango**, funciones concretas o **todo** | ✅ |
| **Dependencias de N niveles** (llamadas directas, tail calls e IMPs resueltos de `objc_msgSend`); los thunks se siguen sin gastar nivel | ✅ |
| Por función: llamantes, llamados, `msgSend` resueltos, strings, **datos con su valor resuelto** (`sel "x"`, `class X`, `&_printf`, bytes, zerofill), ivars y desensamblado anotado | ✅ |
| Global: **índice**, strings con quién las usa, imports usados, selectores, clases y grafo de llamadas | ✅ |
| **txt** (estilo IDA) · **Markdown** (con grafo mermaid) · **JSON** · **HTML** navegable (índice filtrable, enlaces a funciones e instrucciones) | ✅ |

Verificado: enlaces internos de Markdown/HTML 100% válidos, HTML bien formado,
JSON con ida y vuelta, salida determinista byte a byte (`tools/check_export.py` + tests).
Rendimiento: exportar 162.176 funciones (34 MB) tarda ~5–6 s en cualquier formato.
Ejemplos generados en `examples/`.

### Iteración 2 — Disassembly, funciones, strings y xrefs

| Pieza | Estado |
|---|---|
| Decoder ARM64 con **semántica propia** (flujo, ADRP/ADD/LDR, registros escritos, PAC) + texto vía `yaxpeax-arm` (Rust puro) | ✅ |
| Verificado contra **Capstone**: 27.122 instrucciones reales + 60.000 encodings aleatorios, 0 discrepancias | ✅ |
| Funciones: entry, símbolos, exports, `LC_FUNCTION_STARTS`, IMPs ObjC, `__mod_init_func`, llamadas, tail calls, punteros en datos, prólogos en huecos | ✅ |
| CFG por función, **jump tables** (`adr`/`ldrb`/`add …, lsl #2`/`br`) con cota del `cmp`, **noreturn** por punto fijo, **thunks** con cadena resuelta | ✅ |
| **Stubs** (`__stubs`, `__auth_stubs`) y **selector stubs** (`__objc_stubs`, `objc_msgSend$sel`) nombrados | ✅ |
| **Resolución de `objc_msgSend`** a `-[Clase sel]` **y a su IMP**: `self` (también vía x19), `[super …]`, `objc_alloc`, `[[X alloc] init]`, clases por classref, implementador único | ✅ |
| **Accesos a ivars** anotados (`self->_attempts`, lectura/escritura) | ✅ |
| Strings: C-strings, CFStrings (ASCII/UTF-16), strings en datos; clasificadas (url, dominio, ruta, formato, base64, alta entropía, error…) con xrefs | ✅ |
| Xrefs: call, tailcall, msgSend, switch, read, write, addr, ptr (datos) | ✅ |
| Cobertura del análisis con huecos | ✅ |
| CLI: `functions`, `disasm`, `strings`, `xrefs`, `stubs` | ✅ |

Verificado contra `llvm-objdump` (`tools/crosscheck_code.py`): cada instrucción
cubierta por una función, cada `bl` a stub con el mismo nombre, cada literal y
cada selector con el mismo valor, en 7 binarios (incluido uno *stripped* y sin
`LC_FUNCTION_STARTS`). Las 4 variantes de App dan exactamente las mismas 15 funciones.

Rendimiento: binario de 34 MB, 162.176 funciones, cobertura 100% → análisis completo en ~1,7 s.

### Iteración 1 — Core Mach-O

| Pieza | Estado |
|---|---|
| Fat / universal (`fat_arch` y `fat_arch_64`, sin confundir `.class` de Java) | ✅ |
| Cabecera 32/64, little/big endian, arm64 / arm64e / x86_64 / armv7 | ✅ |
| Load commands (40+ tipos), segmentos y secciones con validación de layout | ✅ |
| **Chained fixups**: los 12 formatos de puntero, incl. arm64e con PAC (clave, diversidad, addrDiv) y USERLAND24 | ✅ |
| Imports de chained fixups (formatos 1, 2 y 3; ordinales especiales) | ✅ |
| Binds clásicos (opcodes bind / weak / lazy) para binarios pre-iOS 15 | ✅ |
| Símbolos `nlist`, export trie, `LC_FUNCTION_STARTS` | ✅ |
| **ObjC**: classlist → class_t → class_ro_t → method lists **absolutas y relativas** → IMP | ✅ |
| Metaclases (métodos `+`), ivars con offset real, propiedades, protocolos, categorías | ✅ |
| Superclases y categorías sobre clases **externas** (`NSObject`, `NSString`) | ✅ |
| Detección de categorías que **sobrescriben** métodos de la clase | ✅ |
| Clases non-lazy (`+load`), demangling Swift legacy (`_TtC…`) | ✅ |
| CLI `reva` con salida de texto y JSON | ✅ |

### Verificación

* **Cruzada contra LLVM** (`tools/crosscheck.py`): cada fixup se compara con
  `llvm-objdump --dyld-info` / `--bind`, y cada IMP con la dirección del símbolo
  `-[Clase sel]` de `llvm-nm`. Resultado actual: **0 discrepancias** en todos los fixtures.
* Fixtures reales generados con clang 20 + ld64.lld 20 (`fixtures/src/build.sh`):
  chained absoluto, chained relativo, binds clásicos, fat (x86_64 + arm64) y un
  binario de estrés (600 clases, cadenas multi-página).
* **Fuzzing por mutación**: 20.000 binarios corruptos por ejecución de tests, sin
  pánicos y con la memoria acotada. Ya encontró y se corrigió un OOM real
  (una sección con `size` gigante).
* Cero `unwrap`/`expect`/`panic` en código de producción (lints `deny` del workspace).

### Rendimiento medido

| Binario | Tamaño | Clases | Métodos | Fixups | `reva info` |
|---|---|---|---|---|---|
| Big (generado) | 34 MB | 15.000 | 162.176 | 557.014 | **0,56 s** |

Todos verificados 1:1 contra LLVM.

## Uso

```bash
# Linux / WSL
cargo build --release
./target/release/reva info     Fichero.dylib            # resumen + clases + métodos con IMP
./target/release/reva info     App --arch arm64 --types # con type encodings
./target/release/reva classes  App --filter Auth --tree # jerarquía
./target/release/reva fixups   App --limit 50           # chained fixups resueltos (con PAC)
./target/release/reva sections App
./target/release/reva symbols  App --imports
./target/release/reva dylibs   App
./target/release/reva info     App --json > info.json   # todo en JSON

# Iteración 2
./target/release/reva functions App                         # funciones, origen, llamantes, cobertura
./target/release/reva disasm    App "-[AuthGateViewController beginInitialValidation]"
./target/release/reva disasm    App 0x100004350             # por dirección
./target/release/reva disasm    App _main --count 20        # lineal
./target/release/reva disasm    App --all > app.asm         # todo el binario
./target/release/reva strings   App --category url          # url, domain, path, format, base64, entropy, error…
./target/release/reva xrefs     App 0x1000045b6             # quién usa esta string/función
./target/release/reva stubs     App
```

Tests y verificación:

```bash
cargo test --workspace
cargo clippy --workspace --all-targets
python3 tools/crosscheck.py      ./target/release/reva fixtures/*.dylib   # fixups + IMPs (llvm-objdump / llvm-nm)
python3 tools/crosscheck_code.py ./target/release/reva fixtures/App_arm64*  # código vs llvm-objdump
python3 tools/check_export.py examples/*                                     # enlaces/estructura de exports
fixtures/src/build.sh    # regenerar fixtures (clang-20 + ld64.lld-20)
```

## Arquitectura

```
crates/
  reva-core/    tipos comunes: Arch, Va, Diagnostics (errores recuperables)
  reva-macho/   reader (lectura con límites) · header · fat · commands
                fixups (chained) · dyld_info (binds) · symbols · image · objc
                foreign (ELF/PE con goblin → mismo modelo)
  reva-arch/    arm64: decode (semántica desde bits) · render (yaxpeax) · x86 (yaxpeax-x86)
  reva-analysis/ code · stubs · functions (CFG, jump tables, noreturn, thunks)
                dataflow (valores, objc_msgSend, ivars) · strings · listing
  reva-export/  build (selección + dependencias + valores) · render (txt/md/json/html)
  reva-audit/   ANALIZAR TODO: stages (14 etapas) · crypto (firmas y librerías) · codesign · report
  reva-engine/  session (binario abierto) · rpc (API de consulta común) · script (host Python)
  reva-graph/   layout de grafos por capas (CFG y llamadas)
  reva-diff/    diff entre versiones (emparejado, strings, clases, claves, lado a lado)
  reva-emu/     emulador ARM64 de enteros (funciones y sitios de llamada)
  reva-decomp/  decompilador ARM64 → pseudo-C (lift · liveness · simbólico · estructuración)
  reva-db/      SQLite: nombres, comentarios, notas y evidencias por SHA-256
  reva-artifacts/ 26 formatos de artefacto (APK, WASM, EVM, GGUF, IL2CPP, PCK, LNK, IPS, Go, Rust…)
  reva-dotnet/  metadatos .NET, CIL, P/Invoke, single-file
  reva-android/ DEX/APK, Dalvik, APIs sensibles, JNI, JADX opcional
  reva-web/     Electron/JS: ASAR, IPC, rutas, source maps, fuses
  reva-firmware/ regiones, entropía, extracción, handoff
  reva-capture/ pcap, HAR/SAZ, sigrok, plists, strace/Procmon, webs, instalaciones
  reva-inspect/ agregador: detecta e inspecciona cualquier fichero o carpeta
  reva-insight/ grafos, trazas, comparación, desconocidos, proveedores externos
  reva-live/    en vivo: procesos (PTY, ficheros, syscalls), navegador (CDP), adb, Frida
  reva-backends/ Ghidra/IDA/Hopper headless, puentes MCP, instalador, doctor, update, toolbox
  reva-lab/     parches, verificación de reconstrucciones, Theos, exposición, entornos
  reva-mcp/     servidor MCP (stdio + HTTP), contrato de evidencias, prompts
                python/ (paquete reva + idc/idautils/idaapi/ida_* compatibles)
apps/desktop/src-tauri/   app Tauri 2: session (self_cell) · api (pura, testeada) · comandos
ui/                       React 18 + TS + Vite + Tailwind + Zustand (Disasm, Structure, Inspector…)
scripts/                  build-windows.cmd/.ps1 · build-linux.sh
.github/workflows/        release.yml (instaladores Windows/macOS/Linux)
assets/                   icono fuente (SVG)
  reva-cli/     binario `reva`
fixtures/       Mach-O reales + fuentes y build.sh
tools/          crosscheck.py (verificación contra LLVM)
```

Principio clave: **el parser nunca aborta por culpa del binario**. Lo que no
entiende lo registra como `Diagnostic` y sigue. Un binario ofuscado o corrupto
se analiza igualmente, y todo `count`/`size` leído del fichero se acota a los
bytes que existen de verdad.

## Hoja de ruta (con mejoras sobre el spec original)

1. ~~Iteración 2~~ ✅ (con la resolución de `objc_msgSend` y los accesos a ivars).
2. ~~Iteración 3~~ ✅ Exportador (txt/md/json/html).
   ~~Iteración 4~~ ✅ App de escritorio. ~~Iteración 5~~ ✅ ANALIZAR TODO.
   ~~Iteración 6~~ ✅ Python compatible con IDAPython. ~~Iteración 7~~ ✅ Grafos.
   ~~Iteración 8~~ ✅ Diff + ofuscación con emulación + persistencia SQLite.
3. ~~Motor como servicio~~ ✅ API común (`reva-engine::rpc`) para GUI, CLI, Python y
   **servidor MCP** (`reva mcp`).
4. ~~Base de datos por hash~~ ✅ SQLite por SHA-256 (nombres, comentarios, notas).
5. ~~Diff anclado en ObjC~~ ✅ nombre → hash normalizado → llamadas → firma → parecido.
6. ~~Emulación~~ ✅ emulador ARM64 propio en Rust (sin dependencias C), validado
   contra ejecución nativa.

7. ~~Decompilador~~ ✅ pseudo-C ARM64. ~~ELF/PE~~ ✅ (ARM64 y x86-64). ~~Swift~~ ✅
   (nombres y metadatos).

Ideas siguientes: decompilador x86-64, tipos en el pseudo-C (structs desde ivars/Swift),
reconocimiento de división por constantes (`% 3`), diff de grafos con resaltado en el CFG.
