# Reva — cómo abrirla y usarla

## 1. La app visual (interfaz)

La app es **Tauri** (Rust + React). Para abrirla hay que compilarla **una sola vez**.

### Opción A — automático (recomendado)

Doble clic en:

```
C:\Users\ksimo\Desktop\Reva\scripts\build-windows.cmd
```

Ese script instala con winget lo que falte (Rust, Visual Studio Build Tools con C++),
compila, pasa los tests y genera los instaladores. **La primera vez tarda 20-40 min.**

Al terminar tendrás:

```
C:\Users\ksimo\Desktop\Reva\target\release\bundle\msi\Reva_0.1.0_x64_en-US.msi
C:\Users\ksimo\Desktop\Reva\target\release\bundle\nsis\Reva_0.1.0_x64-setup.exe
C:\Users\ksimo\Desktop\Reva\target\release\reva-desktop.exe     ← sin instalar
C:\Users\ksimo\Desktop\Reva\target\release\reva.exe             ← CLI
```

Abre `reva-desktop.exe` (o instala el `.msi`) y ya tienes la app.

### Opción B — modo desarrollo (recarga en caliente)

```
cd C:\Users\ksimo\Desktop\Reva
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\build-windows.ps1 -Dev
```

Abre la ventana directamente y recarga al guardar.

---

## 2. El CLI (ya compilado y funcionando)

Ya lo tienes listo, sin esperar al build visual:

```
C:\Users\ksimo\Desktop\Reva\reva.cmd
```

Es un lanzador que ejecuta el binario compilado en WSL. Ejemplos:

```cmd
reva.cmd --help
reva.cmd info C:\ruta\App
reva.cmd functions C:\ruta\App
reva.cmd decompile C:\ruta\App 0x10000449c --addrs
reva.cmd audit C:\ruta\App --format html -o informe.html
```

> El CLI de Linux corre en WSL, así que las rutas de los binarios conviene pasarlas
> en formato WSL (`/mnt/c/Users/...`) o tenerlos dentro de WSL.

---

## 3. Comandos útiles

| Comando | Qué hace |
|---|---|
| `info` | Resumen: formato, secciones, dylibs, clases con métodos e IMP |
| `sections` | Segmentos y secciones con permisos |
| `classes` | Clases ObjC, categorías, protocolos |
| `swift` | Tipos Swift con campos, vtables, protocolos |
| `decompile <file> [func]` | Pseudo-C de una función (sin función: todas) |
| `demangle` | Desenmaraña Swift / C++ / Rust / MSVC |
| `functions` | Funciones con tamaño, llamantes, cobertura |
| `disasm` | Desensamblado anotado |
| `strings` | Strings clasificadas con referencias |
| `xrefs` | Referencias cruzadas |
| `audit` | **ANALIZAR TODO**: 14 etapas + informe |
| `diff viejo nuevo` | Compara dos versiones |
| `emu` | Emula ARM64 (descifra rutinas XOR, etc.) |
| `python <file> -c "..."` | Consola Python con API IDAPython |
| `script <file> script.py` | Ejecuta script Python |
| `mcp [binario]` | Servidor MCP para que Claude consulte el binario |
| `export` | Exporta funciones con desensamblado |
| `inspect <ruta>` | Cualquier fichero o carpeta: APK, .NET, WASM, firmware, capturas, Electron, .app… |
| `android` / `dotnet` / `web` / `firmware` / `capture` | Análisis específico de cada tipo |
| `compare a b [--behavior]` | Compara artefactos o el comportamiento de dos versiones |
| `trace <bin> feature login` | Trazas: path, build-path, feature, values, ui, graph, unknowns |
| `evidence <bin> --export x.json` | Evidencias guardadas y paquete verificable |
| `providers` | IDA / Ghidra / Hopper / Rizin / objdump y herramientas opcionales detectadas |
| `setup` | Registra Reva en Claude Code, Claude Desktop, Cursor, Codex, Gemini CLI y Grok Build (`--plugin dir`: plugin de Claude Code) |
| `doctor` | Qué tienes instalado (Ghidra, IDA, Hopper, JEB, Frida, adb…) y cómo arreglar lo que falta |
| `tools install ghidra` | Instala Ghidra / Java / JADX / Apktool / adb / Rizin / WABT / Frida en `%USERPROFILE%\.reva\tools` |
| `external ghidra <bin> --function main` | Análisis y pseudo-C con Ghidra, IDA o Hopper en modo headless |
| `bridge ida` | Usa el plugin MCP de IDA (o JEB) desde Reva |
| `run <prog> --steps '[…]'` | Ejecuta acotado con PTY: salida, interacciones, ficheros, syscalls (`--save` + `compare-runs`) |
| `browse <url>` | Web en vivo con Chrome/Edge headless: red, scripts, cookies, consola, hallazgos |
| `adb devices\|info\|packages\|package` | Móvil Android conectado (`--pull` para bajar el APK) |
| `frida --spawn … --objc "-[Clase sel:]"` | Traza en ejecución con Frida (local o `--usb`) |
| `patch <bin> --at 0x… --asm return:1` | Parchea a un fichero nuevo (ARM64 y x86) |
| `verify oracle --spec spec.json` | Comprueba una reconstrucción (differential / oracle / byte_compare) |
| `tweak <bin> --class Clase --out dir` | Proyecto Theos con `%hook` tipados + script de Frida |
| `audit-release-exposure <ruta>` | Secretos, source maps, símbolos, .git/.env en una release |
| `environment-build web <har> --out dir` | Entorno reproducible para agentes (web o escritorio con noVNC) |

Idioma: añade `--lang en` a cualquier comando (o `REVA_LANG=en`). En la app, botón **ES | EN** arriba.
En la app, el botón **Laboratorio** da acceso a todas las herramientas (también sin binario abierto).

### Conectar Reva a Claude (u otro agente)
```cmd
reva.exe setup            (detecta tus agentes, enseña el cambio y pide confirmación)
reva.exe setup --dry-run  (solo enseña lo que haría)
reva.exe mcp --http --port 8765   (servidor HTTP en http://127.0.0.1:8765/mcp)
reva.exe mcp --http --token MISECRETO --allow-exec   (con token y permitiendo herramientas que ejecutan)
```

---

## 4. Lo que ya probamos (resultados reales)

### Fl0rkFF (binario real, 5.6 MB, arm64e)
```
info        → 0.024 s · 18 clases · 300 métodos · 11 dylibs
audit       → 8.5 s · 5592 funciones · 614 hallazgos · dificultad 8.5/10
```

Detectó automáticamente:
- Anti-debug (ptrace/sysctl)
- Detección de Frida/hooking
- Control-flow flattening (549 funciones)
- Strings cifradas con XOR
- mbedTLS, libcurl, Security.framework
- 33 endpoints de red
- Persistencia: Keychain, NSUserDefaults, ficheros

### Fixture Audit_arm64 — el decompilador
Reconstruyó `-[ApiClient login:]` completo:

```c
-[ApiClient login:](void)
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

### SwiftDemo — soporte Swift
```
class Demo.Vault: Demo.Securable {
    var key: String
    var attempts: Int
    // vtable: Vault.unlock(Swift.String) -> Swift.Bool @ 0x100004038
}
```

Y descompiló:
```c
__int64 __fastcall Vault.unlock(__int64 a1)
{
  return *(_BYTE *)a1 == 107;      // 107 = 'k'
}
```

---

## 5. Informes ya generados

En `C:\Users\ksimo\Desktop\reva-flork\`:

```
Fl0rkFF-informe.html    775 KB   (abrir en navegador)
Fl0rkFF-informe.md      505 KB   (9815 líneas)
Fl0rkFF-informe.json    2.1 MB   (datos completos)
```

---

## 6. Notas

- El CLI en WSL funciona ya. La app visual necesita el build de arriba.
- Para usar `mcp`, configura Claude Desktop/Code:
  ```json
  { "mcpServers": { "reva": { "command": "C:\\Users\\ksimo\\Desktop\\Reva\\target\\release\\reva.exe", "args": ["mcp", "C:\\ruta\\App"] } } }
  ```
- Los renombres y comentarios se guardan en SQLite (`%APPDATA%\Reva\reva.db`).
