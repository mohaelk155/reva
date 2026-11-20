# Informe de análisis · Audit_arm64

Reva 0.1.0 · arm64 · MH_EXECUTE · 29 hallazgos · 4 ms

## Resumen ejecutivo

- Qué es: MH_EXECUTE arm64 para iOS 15.0; 22 funciones, 3 clases ObjC y 32 strings.
- Arquitectura: clases principales SecureStore (4 métodos), Swizzler (3 métodos), ApiClient (3 métodos); librerías detectadas: OpenSSL 1.1.1w, CommonCrypto, Security.framework, SQLite, Substrate/ElleKit, Frida.
- Red: 4 endpoints vía NSURLSession, Sockets BSD; con TLS pinning.
- Cripto y datos: algoritmos AES, SHA-256; 2 claves/IV embebidos probables; 1 PEM; persistencia: Keychain, NSKeyedArchiver, NSUserDefaults, SQLite.
- Protecciones: anti-debug (ptrace/sysctl), syscalls inline (svc), APIs sensibles ocultas tras dlsym, detección de jailbreak, detección de Frida/hooking, comprobación de imágenes cargadas, control-flow flattening, strings/datos cifrados con XOR, predicados opacos, tablas/datos cifrados, TLS pinning — puntuación de dificultad 10.0/10.

## Puntuación de dificultad de análisis: **10.0/10**

- +1.5 anti-debug (ptrace/sysctl)
- +1.0 syscalls inline (svc)
- +0.5 APIs sensibles ocultas tras dlsym
- +1.0 detección de jailbreak
- +0.5 detección de Frida/hooking
- +0.5 comprobación de imágenes cargadas
- +1.5 control-flow flattening
- +1.0 strings/datos cifrados con XOR
- +0.5 predicados opacos
- +0.5 tablas/datos cifrados
- +1.0 TLS pinning

## Etapas

| # | Etapa | Hallazgos | Tiempo |
|---:|---|---:|---:|
| 1 | [Formato y estructura](#etapa-1) | 1 | 3.3 ms |
| 2 | [Símbolos y exportaciones](#etapa-2) | 0 | 0.0 ms |
| 3 | [Clases y objetos](#etapa-3) | 1 | 0.0 ms |
| 4 | [Funciones y flujo de control](#etapa-4) | 0 | 0.0 ms |
| 5 | [Strings y referencias](#etapa-5) | 2 | 0.3 ms |
| 6 | [Grafo de llamadas](#etapa-6) | 0 | 0.0 ms |
| 7 | [Puntos de entrada](#etapa-7) | 1 | 0.0 ms |
| 8 | [Recursos y assets](#etapa-8) | 1 | 0.2 ms |
| 9 | [Criptografía y secretos](#etapa-9) | 6 | 2.3 ms |
| 10 | [Red y endpoints](#etapa-10) | 1 | 0.1 ms |
| 11 | [Persistencia](#etapa-11) | 1 | 0.0 ms |
| 12 | [Alteraciones de control](#etapa-12) | 9 | 0.1 ms |
| 13 | [Detección de ofuscación](#etapa-13) | 6 | 0.2 ms |
| 14 | [Informe consolidado](#etapa-14) | 0 | 0.1 ms |

<a id="etapa-1"></a>
## 1. Formato y estructura

| | |
|---|---|
| Fichero | Audit_arm64 |
| Tipo | MH_EXECUTE |
| Arquitectura | arm64 |
| Tamaño del slice | 70936 bytes |
| UUID | 4C4C443F-5555-3144-A192-3139A285FD9E |
| Plataforma | iOS 15.0 (SDK 17.0) |
| Enlazado con | lld 20.1.2 |
| Flags | NOUNDEFS DYLDLINK TWOLEVEL PIE |
| Segmentos / secciones | 5 / 18 |
| Fixups | ChainedFixups |
| Cifrado | no (cryptid=0) |
| Firma | sin firma |
| Librerías dinámicas | 0 |

### 🔵 Sin firma de código 

_Gravedad info · confianza alta_

No hay LC_CODE_SIGNATURE: el binario debe firmarse para ejecutarse en iOS.

**Librerías detectadas por huella (estáticas o embebidas)**

| Librería | Tipo | Versión | Evidencia |
|---|---|---|---|
| OpenSSL | cripto/TLS | 1.1.1w | OpenSSL 1.1.1w  11 Sep 2023 (0x1000049a6) |
| CommonCrypto | cripto (sistema) | — | _CCCrypt |
| Security.framework | keychain/TLS (sistema) | — | _SecItemAdd |
| SQLite | persistencia | — | _sqlite3_open |
| Substrate/ElleKit | hooking | — | /var/jb/usr/lib/libellekit.dylib (0x100004a91) |
| Frida | instrumentación | — | frida_agent_main (0x100004ab2) |

<a id="etapa-2"></a>
## 2. Símbolos y exportaciones

| | |
|---|---|
| Símbolos | 101 |
| Locales / externos / importados | 38 / 28 / 35 |
| Exports | 28 |
| Function starts | 22 |
| Funciones sin nombre (sub_) | 0 de 22 |
| Nombradas desde metadatos ObjC | 0 |
| Chained fixups | 56 rebases, 53 binds, 35 imports (DYLD_CHAINED_PTR_64) |
| Punteros autenticados (PAC) | 0 |

**Imports por librería**

| Librería | Nº | Ejemplos |
|---|---|---|
| <flat namespace> | 35 | _CCCrypt, _CC_SHA256, _OBJC_CLASS_$_NSKeyedArchiver, _OBJC_CLASS_$_NSMutableURLRequest, _OBJC_CLASS_$_NSObject, _OBJC_CLASS_$_NSURL, _OBJC_CLASS_$_NSURLSession, _OBJC_CLASS_$_NSUserDefaults |

<a id="etapa-3"></a>
## 3. Clases y objetos

| | |
|---|---|
| Clases | 3 |
| Categorías | 0 |
| Protocolos | 0 |
| Métodos | 10 |
| Ivars | 0 |
| Propiedades | 0 |

### 🟡 1 métodos +load 

_Gravedad baja · confianza alta · `0x10000429c`_

Se ejecutan al cargar la imagen, antes de main: lugar habitual para hooks y comprobaciones tempranas.

- `0x10000429c` +[Swizzler load]

**Clases**

| Clase | Superclase | Métodos | Ivars | Protocolos | Notas |
|---|---|---|---|---|---|
| SecureStore (0x10000c280) | NSObject | 4 | 0 |  |  |
| Swizzler (0x10000c230) | NSObject | 3 | 0 |  | +load |
| ApiClient (0x10000c2d0) | NSObject | 3 | 0 |  |  |

<a id="etapa-4"></a>
## 4. Funciones y flujo de control

| | |
|---|---|
| Funciones | 22 |
| Instrucciones / bloques | 484 / 63 |
| Tamaño medio | 88 bytes |
| Cobertura de __text | 100.0% (0 huecos) |
| Thunks | 3 |
| noreturn | 0 |
| Jump tables (switch) | 0 |
| Origen de la detección | entry 1 · symbol 21 |

**Funciones más grandes**

| Función | Tamaño | Bloques | Llamadas |
|---|---|---|---|
| _anti_debug (0x10000413c) | 352 | 17 | 8 |
| _main (0x10000460c) | 308 | 7 | 9 |
| _flattened (0x100004024) | 252 | 11 | 0 |
| -[ApiClient login:] (0x10000449c) | 200 | 1 | 1 |
| -[SecureStore encrypt:length:out:] (0x100004368) | 176 | 3 | 3 |
| -[SecureStore rememberUser:] (0x100004418) | 132 | 1 | 2 |
| +[Swizzler load] (0x10000429c) | 100 | 1 | 4 |
| -[ApiClient rawSocket] (0x1000045ac) | 96 | 1 | 4 |
| -[ApiClient URLSession:didReceiveChallenge:completionHandler:] (0x100004564) | 72 | 1 | 3 |
| -[SecureStore saveToken:] (0x100004318) | 40 | 1 | 1 |
| -[SecureStore loadToken] (0x100004340) | 40 | 1 | 1 |
| _xor_decrypt (0x100004000) | 36 | 4 | 0 |
| _inline_syscall_exit (0x100004740) | 28 | 1 | 0 |
| _opaque (0x100004124) | 24 | 1 | 0 |
| _opaque_guard (0x10000475c) | 24 | 3 | 0 |

<a id="etapa-5"></a>
## 5. Strings y referencias

| | |
|---|---|
| Strings (sin metadatos ObjC) | 32 |
| CFStrings | 7 |
| Selectores ObjC | 19 |

### 🔴 String cifrada con XOR (clave 0x5a): "https://secret.example.com" 

_Gravedad alta · confianza alta · `0x100004944`_

El texto almacenado "2..*)`uu)?9(?.t?";7*6?t957" es ilegible; descifrado con XOR 0x5a da "https://secret.example.com".

- `0x100004944` "2..*)'uu)?9(?.t?";7*6?t957" ← _main+0x28

> **Cómo deshacerlo / rodearlo:** Aplica XOR 0x5a a los bytes en 0x100004944. Busca la rutina que los descifra entre los usuarios de la string (etapa 13).

### 🟠 Posible secreto: "eyJ1c2VyIjoiZGVtbyIsInJvbGUiOiJhZG1pbiIsImV4cCI6…" 

_Gravedad media · confianza media · `0x1000049f6`_

Parece JSON/JWT en base64. Decodificado: {"user":"demo","role":"admin","exp":1999999999}

- `0x1000049f6` "eyJ1c2VyIjoiZGVtbyIsInJvbGUiOiJhZG1pbiIsImV4cCI6MTk5OTk5OTk5OX0=" ← _main+0x88

**Strings por categoría**

| Categoría | Nº | Ejemplos |
|---|---|---|
| url | 2 | "fallback 203.0.113.77:9001 wss://ws.audi…", "https://api.audit-demo.com/v2/auth/login" |
| domain | 1 | "telemetry.audit-demo.net" |
| path | 5 | "/usr/lib/libSystem.B.dylib", "/Applications/Cydia.app", "/usr/sbin/sshd", "/var/jb/usr/lib/libellekit.dylib" |
| format | 4 | "%s", "%s %d %d %d⏎", "%p %p %p %p %p %s %s⏎", "%d %d" |
| base64 | 1 | "eyJ1c2VyIjoiZGVtbyIsInJvbGUiOiJhZG1pbiIs…" |
| text | 19 | "2..*)'uu)?9(?.t?";7*6?t957", "-----BEGIN PUBLIC KEY-----⏎MFkwEwYHKoZIz…", "OpenSSL 1.1.1w  11 Sep 2023", "sha256/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA…" |

<a id="etapa-6"></a>
## 6. Grafo de llamadas

| | |
|---|---|
| Nodos / aristas | 22 / 10 |
| Raíces (sin llamantes locales) | 12 |
| Hojas (no llaman a nada local) | 18 |
| Subsistemas (componentes con ≥2 funciones) | 1 |
| Alcanzables desde main | 11 funciones · profundidad máx. 4 |
| Ciclos de recursión | 0 |

**Más llamadas (fan-in)**

| Función | Llamantes | Llama a |
|---|---|---|
| _xor_decrypt (0x100004000) | 1 | 0 |
| _flattened (0x100004024) | 1 | 0 |
| _opaque (0x100004124) | 1 | 0 |
| _anti_debug (0x10000413c) | 1 | 0 |
| _inline_syscall_exit (0x100004740) | 1 | 0 |
| _opaque_guard (0x10000475c) | 1 | 0 |
| _udf_trick (0x100004774) | 1 | 0 |
| _thunk_a (0x100004784) | 1 | 1 |
| _thunk_b (0x100004788) | 1 | 1 |
| _thunk_c (0x10000478c) | 1 | 1 |

**Más llamadoras (fan-out)**

| Función | Llama a | Llamantes |
|---|---|---|
| _main (0x10000460c) | 7 | 0 |
| _thunk_a (0x100004784) | 1 | 1 |
| _thunk_b (0x100004788) | 1 | 1 |
| _thunk_c (0x10000478c) | 1 | 1 |

**Subsistemas más grandes**

| Funciones | Ejemplos |
|---|---|
| 11 | _xor_decrypt, _flattened, _opaque, _anti_debug, _main |

<a id="etapa-7"></a>
## 7. Puntos de entrada

| | |
|---|---|
| Puntos de entrada | 2 |

### 🟡 1 rutinas se ejecutan antes de main 

_Gravedad baja · confianza alta · `0x10000429c`_

Constructores y +load: aquí suelen ir hooks, anti-debug y comprobaciones de integridad.

- `0x10000429c` +load: +[Swizzler load]

**Puntos de entrada**

| Tipo | Función | Cuándo se ejecuta |
|---|---|---|
| LC_MAIN | _main (0x10000460c) | al arrancar el proceso |
| +load | +[Swizzler load] (0x10000429c) | al registrar la clase, antes de main |

**Secuencia de arranque (journey)**

| Origen | Función | Llama a (nivel 1 → 2) |
|---|---|---|
| main | _main (0x10000460c) | _xor_decrypt · _flattened · _opaque · _anti_debug → [_mprotect, _dlsym, _access, _printf] · _inline_syscall_exit · _udf_trick · _thunk_a → [_thunk_b] · _printf · ___stack_chk_fail |
| +load | +[Swizzler load] (0x10000429c) | _method_exchangeImplementations · _class_getInstanceMethod · _sel_registerName · _objc_getClass |

<a id="etapa-8"></a>
## 8. Recursos y assets

| | |
|---|---|
| Info.plist embebido | no (en una app está en el bundle, junto al ejecutable) |
| Recursos referenciados | 2 |

### 🔵 1 ficheros o bloques embebidos en el binario 

_Gravedad info · confianza alta · `0x10000492c`_

Datos con cabecera de fichero conocida dentro de secciones de datos.

- `0x10000492c` imagen PNG en __TEXT,__const

**Ficheros/datos embebidos**

| Dirección | Tipo | Sección | Usado en |
|---|---|---|---|
| 0x10000492c | imagen PNG | __TEXT,__const | _main+0x98 |

**Blobs base64 decodificados**

| String | Decodificado | Usado en |
|---|---|---|
| eyJ1c2VyIjoiZGVtbyIsInJvbGUiOiJhZG1pbiIs… (0x1000049f6) | {"user":"demo","role":"admin","exp":1999999999} | _main+0x88 |

**Recursos referenciados desde el código**

| Recurso | Usado en |
|---|---|
| /usr/lib/libSystem.B.dylib (0x100004a45) | _anti_debug+0x3c |
| /var/jb/usr/lib/libellekit.dylib (0x100004a91) | _anti_debug+0xec |

<a id="etapa-9"></a>
## 9. Criptografía y secretos

| | |
|---|---|
| Llamadas a APIs criptográficas | 2 |
| Librería OpenSSL | 1.1.1w |
| Librería CommonCrypto | detectada |
| Algoritmos por constantes | AES, SHA-256 |

### 🔴 Posible IV/nonce embebida: _kIV (16 bytes) 

_Gravedad alta · confianza media · `0x10000491c`_

Datos de alta entropía (4.00 bits/byte) usados por -[SecureStore encrypt:length:out:] junto a APIs criptográficas.

- `0x10000491c` 10 32 54 76 98 ba dc fe 01 23 45 67 89 ab cd ef
- `0x1000043c4` referenciada en -[SecureStore encrypt:length:out:]+0x5c

### 🔴 Posible clave embebida: _kEmbeddedKey (32 bytes) 

_Gravedad alta · confianza media · `0x1000048fc`_

Datos de alta entropía (4.94 bits/byte) usados por -[SecureStore encrypt:length:out:] junto a APIs criptográficas.

- `0x1000048fc` 9f 3a c1 58 7e 02 d4 b9 61 ee 13 8c 47 f5 2a 90 bd 06 7f c3 58 e1 24 9a 3b d8 6c 15 a7 4e f2 81
- `0x1000043bc` referenciada en -[SecureStore encrypt:length:out:]+0x54

### 🟠 Clave pública/certificado embebido (PEM) 

_Gravedad media · confianza alta · `0x10000495f`_

Material criptográfico en texto dentro del binario.

- `0x10000495f` "-----BEGIN PUBLIC KEY-----⏎MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEexample" ← _main+0x78

### 🔵 AES: S-box 

_Gravedad info · confianza alta · `0x1000048bc`_

Constantes del algoritmo presentes en el binario: implementación propia o librería estática.

- `0x1000048bc` AES: S-box en __TEXT,__const
- `0x1000046b8` usada en _main+0xac

### 🔵 CCCrypt: cifrar con AES-CBC + PKCS7, clave de 32 bytes (AES-256) 

_Gravedad info · confianza media · `0x1000043e4`_

Parámetros constantes leídos de los registros justo antes de la llamada.

- `0x1000043e4` CCCrypt — -[SecureStore encrypt:length:out:]+0x7c (call)

### 🔵 SHA-256: constantes K 

_Gravedad info · confianza alta · `0x1000048dc`_

Constantes del algoritmo presentes en el binario: implementación propia o librería estática.

- `0x1000048dc` SHA-256: constantes K en __TEXT,__const
- `0x1000046b0` usada en _main+0xa4

**APIs criptográficas usadas**

| API | Qué es | Llamada desde |
|---|---|---|
| CC_SHA256 | CommonCrypto · SHA-256 | -[SecureStore encrypt:length:out:]+0x40 (0x1000043a8) |
| CCCrypt | CommonCrypto · cifrado simétrico | -[SecureStore encrypt:length:out:]+0x7c (0x1000043e4) |

<a id="etapa-10"></a>
## 10. Red y endpoints

| | |
|---|---|
| Endpoints | 4 |
| Dominios | api.audit-demo.com, telemetry.audit-demo.net, ws.audit-demo.com |
| Pila de red | NSURLSession, Sockets BSD |

### 🟠 TLS pinning probable 

_Gravedad media · confianza alta · `0x100004564`_

4 señales: evaluación de confianza, extracción de clave/certificado, delegado de challenge y/o pins.

- `0x100004564` implementa -[ApiClient URLSession:didReceiveChallenge:completionHandler:]
- `0x100004584` SecTrustEvaluateWithError — -[ApiClient URLSession:didReceiveChallenge:completionHandler:]+0x20 (call)
- `0x10000458c` SecTrustCopyKey — -[ApiClient URLSession:didReceiveChallenge:completionHandler:]+0x28 (call)
- `0x1000049c2` "sha256/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=" ← -[ApiClient URLSession:didReceiveChallenge:completionHandler:]+0x30

> **Cómo deshacerlo / rodearlo:** Para analizar el tráfico en un entorno propio: localiza la comparación tras SecTrust* (ver evidencias) y comprueba qué clave/hash se espera.

**Mapa de endpoints**

| Endpoint | Tipo | Usado en |
|---|---|---|
| telemetry.audit-demo.net (0x100004bb6) | dominio | -[ApiClient rawSocket]+0x10 |
| wss://ws.audit-demo.com/live (0x100004c12) | WebSocket | -[ApiClient rawSocket]+0x48 |
| 203.0.113.77:9001 (0x100004c12) | IP | -[ApiClient rawSocket]+0x48 |
| https://api.audit-demo.com/v2/auth/login (0x1000080f0) | URL | -[ApiClient login:]+0x1c |

**Librerías / APIs de red**

| Librería | Uso | Desde |
|---|---|---|
| NSURLSession | 2 llamadas | -[ApiClient login:] |
| Sockets BSD | 3 llamadas | -[ApiClient rawSocket] |

**Protocolo (HTTP)**

| Tipo | Valor | Usado en |
|---|---|---|
| método | POST (0x100008110) | -[ApiClient login:]+0x4c |
| content-type | application/json (0x100008130) | -[ApiClient login:]+0x60 |
| cabecera | Content-Type (0x100008150) | -[ApiClient login:]+0x68 |
| user-agent | AuditDemo/2.4 (iPhone; iOS 17.0) (0x100008170) | -[ApiClient login:]+0x7c |
| cabecera | User-Agent (0x100008190) | -[ApiClient login:]+0x84 |

<a id="etapa-11"></a>
## 11. Persistencia

| | |
|---|---|
| Operaciones de persistencia | 6 |

### 🔵 Usa el Keychain (2 llamadas) 

_Gravedad info · confianza alta · `0x100004330`_

Desde: -[SecureStore loadToken], -[SecureStore saveToken:]

- `0x100004330` SecItemAdd — -[SecureStore saveToken:]+0x18 (call)
- `0x100004354` SecItemCopyMatching — -[SecureStore loadToken]+0x14 (call)

**Qué se guarda y dónde**

| Mecanismo | Operación | Desde |
|---|---|---|
| Keychain | SecItemAdd | -[SecureStore saveToken:]+0x18 (0x100004330) |
| Keychain | SecItemCopyMatching | -[SecureStore loadToken]+0x14 (0x100004354) |
| NSUserDefaults | +[NSUserDefaults standardUserDefaults] | -[SecureStore rememberUser:]+0x24 (0x10000443c) |
| NSUserDefaults | -[? setObject:forKey:] | -[SecureStore rememberUser:]+0x3c (0x100004454) |
| SQLite | sqlite3_open | -[SecureStore rememberUser:]+0x70 (0x100004488) |
| NSKeyedArchiver | +[NSKeyedArchiver archivedDataWithRootObject:requiringSecureCoding:error:] | -[SecureStore rememberUser:]+0x5c (0x100004474) |

**Claves de NSUserDefaults (probables)**

| Clave | Usada en |
|---|---|
| last_user_id (0x1000080d0) | -[SecureStore rememberUser:]+0x30 |

**Rutas y ficheros referenciados**

| Ruta | Usada en |
|---|---|
| /var/mobile/Containers/Data/Application/cache.sqlite (0x100004b09) | -[SecureStore rememberUser:]+0x64 |

<a id="etapa-12"></a>
## 12. Alteraciones de control


### 🔴 1 syscalls inline (svc #0x80) 

_Gravedad alta · confianza alta · `0x100004754`_

Llamadas directas al kernel sin pasar por libSystem: evitan hooks y breakpoints en las funciones de librería.

- `0x100004754` svc en _inline_syscall_exit+0x14 — syscall 26 (ptrace)

> **Cómo deshacerlo / rodearlo:** Pon el breakpoint en la propia instrucción svc (no en la función de librería) o emula la función.

### 🔴 3 APIs sensibles resueltas con dlsym 

_Gravedad alta · confianza alta · `0x10000418c`_

Se buscan por nombre en tiempo de ejecución para esconderlas de la tabla de imports.

- `0x10000418c` ptrace — _anti_debug+0x50 (dlsym)
- `0x10000423c` frida_agent_main — _anti_debug+0x100 (dlsym)
- `0x100004250` MSHookFunction — _anti_debug+0x114 (dlsym)

> **Cómo deshacerlo / rodearlo:** Pon un breakpoint en dlsym (o lee los argumentos x1 en estos sitios) para ver qué se resuelve.

### 🔴 Detección de instrumentación/hooking (2 indicadores) 

_Gravedad alta · confianza alta · `0x100004ab2`_

Busca Frida, Substrate u otras herramientas de hooking.

- `0x100004ab2` "frida_agent_main" ← _anti_debug+0x100
- `0x100004ac3` "MSHookFunction" ← _anti_debug+0x114

### 🔴 Detección de jailbreak (3 indicadores) 

_Gravedad alta · confianza alta · `0x100004a6a`_

Comprueba rutas, esquemas URL o librerías típicas de dispositivos con jailbreak.

- `0x100004a6a` "/Applications/Cydia.app" ← _anti_debug+0xc4
- `0x100004a82` "/usr/sbin/sshd" ← _anti_debug+0xd8
- `0x100004a91` "/var/jb/usr/lib/libellekit.dylib" ← _anti_debug+0xec

> **Cómo deshacerlo / rodearlo:** Las comprobaciones están en las funciones que usan estas strings (ver evidencias).

### 🔴 Interrogación del sistema / anti-debug (2 usos) 

_Gravedad alta · confianza alta · `0x100004174`_

Comprueba si hay un depurador (P_TRACED, puertos de excepción, ptrace). En: _anti_debug.

- `0x100004174` sysctlbyname — _anti_debug+0x38 (call)
- `0x10000418c` ptrace — _anti_debug+0x50 (dlsym)

> **Cómo deshacerlo / rodearlo:** Para depurar tu propio binario: salta o neutraliza las llamadas listadas (breakpoint en el sitio y retorno 0).

### 🟠 Cambio de permisos de memoria (parcheo en runtime) (1 usos) 

_Gravedad media · confianza alta · `0x100004290`_

Permite escribir código en memoria o crear zonas ejecutables. En: _anti_debug.

- `0x100004290` mprotect — _anti_debug+0x154 (call)

### 🟠 Enumeración de imágenes cargadas (detección de inyección) (3 usos) 

_Gravedad media · confianza alta · `0x1000041b4`_

Recorre las librerías cargadas: típico para detectar tweaks/Frida o verificar integridad. En: _anti_debug.

- `0x1000041b4` _dyld_image_count — _anti_debug+0x78 (call)
- `0x1000041d0` _dyld_image_count — _anti_debug+0x94 (call)
- `0x1000041e0` _dyld_get_image_name — _anti_debug+0xa4 (call)

### 🟠 Swizzling / sustitución de métodos (1 usos) 

_Gravedad media · confianza alta · `0x1000042fc`_

Cambia en tiempo de ejecución qué código responde a un selector. En: +[Swizzler load].

- `0x1000042fc` method_exchangeImplementations — +[Swizzler load]+0x60 (tailcall)

### 🟡 Carga y búsqueda dinámica de código (7 usos) 

_Gravedad baja · confianza alta · `0x100004184`_

Símbolos y clases resueltos por nombre en tiempo de ejecución (no aparecen como imports normales). En: +[Swizzler load], _anti_debug.

- `0x100004184` dlopen — _anti_debug+0x48 (call)
- `0x100004194` dlsym — _anti_debug+0x58 (call)
- `0x100004248` dlsym — _anti_debug+0x10c (call)
- `0x10000425c` dlsym — _anti_debug+0x120 (call)
- `0x1000042b0` objc_getClass — +[Swizzler load]+0x14 (call)
- `0x1000042c0` sel_registerName — +[Swizzler load]+0x24 (call)
- `0x1000042dc` sel_registerName — +[Swizzler load]+0x40 (call)

**APIs de alteración de control**

| Grupo | API | Desde | Vía |
|---|---|---|---|
| Swizzling / sustitución de métodos | method_exchangeImplementations | +[Swizzler load]+0x60 (0x1000042fc) | tailcall |
| Carga y búsqueda dinámica de código | dlopen | _anti_debug+0x48 (0x100004184) | call |
| Carga y búsqueda dinámica de código | dlsym | _anti_debug+0x58 (0x100004194) | call |
| Carga y búsqueda dinámica de código | dlsym | _anti_debug+0x10c (0x100004248) | call |
| Carga y búsqueda dinámica de código | dlsym | _anti_debug+0x120 (0x10000425c) | call |
| Carga y búsqueda dinámica de código | objc_getClass | +[Swizzler load]+0x14 (0x1000042b0) | call |
| Carga y búsqueda dinámica de código | sel_registerName | +[Swizzler load]+0x24 (0x1000042c0) | call |
| Carga y búsqueda dinámica de código | sel_registerName | +[Swizzler load]+0x40 (0x1000042dc) | call |
| Enumeración de imágenes cargadas (detección de inyección) | _dyld_image_count | _anti_debug+0x78 (0x1000041b4) | call |
| Enumeración de imágenes cargadas (detección de inyección) | _dyld_image_count | _anti_debug+0x94 (0x1000041d0) | call |
| Enumeración de imágenes cargadas (detección de inyección) | _dyld_get_image_name | _anti_debug+0xa4 (0x1000041e0) | call |
| Cambio de permisos de memoria (parcheo en runtime) | mprotect | _anti_debug+0x154 (0x100004290) | call |
| Interrogación del sistema / anti-debug | sysctlbyname | _anti_debug+0x38 (0x100004174) | call |
| Interrogación del sistema / anti-debug | ptrace | _anti_debug+0x50 (0x10000418c) | dlsym |

<a id="etapa-13"></a>
## 13. Detección de ofuscación

| | |
|---|---|
| Strings descifradas por emulación | 1 |
| Técnicas de ofuscación detectadas | 6 |

### 🔴 Control-flow flattening en _flattened 

_Gravedad alta · confianza media · `0x1000040a4`_

Bloque despachador 0x1000040a4 con 6 predecesores (4 vuelven atrás) de 11 bloques.

- `0x100004024` función _flattened (11 bloques)
- `0x1000040a4` despachador ← 6 bloques

> **Cómo deshacerlo / rodearlo:** Sigue la variable de estado: para cada bloque, calcula el siguiente estado (constante) y reconstruye las aristas directas; la emulación (iteración 8) lo automatiza.

### 🟠 1 instrucciones udf dentro de funciones 

_Gravedad media · confianza media · `0x100004778`_

Instrucciones inválidas en medio de código vivo: rompen el desensamblado lineal o esconden datos/claves entre el código.

- `0x100004778` udf #0x4242 en _udf_trick+0x4

> **Cómo deshacerlo / rodearlo:** Trata esos bytes como datos y sigue el flujo real (los saltos los esquivan).

### 🟠 1 predicados opacos 

_Gravedad media · confianza alta · `0x100004760`_

Saltos condicionales sobre registros constantes: una rama es código muerto puesto para confundir.

- `0x100004760` _opaque_guard+0x4: x8=0x0 → el salto NUNCA se toma

> **Cómo deshacerlo / rodearlo:** Sustituye el salto por incondicional (o elimina la rama muerta) al leer el código.

### 🟠 1 rutinas de descifrado XOR 

_Gravedad media · confianza media · `0x100004000`_

Bucles que leen bytes, aplican XOR y los escriben: descifrado de strings o datos en tiempo de ejecución.

- `0x100004000` _xor_decrypt — bucle con 1 EOR + carga + guardado
- `0x10000464c` emulado desde _main+0x40 → "https://secret.example.com"

> **Cómo deshacerlo / rodearlo:** Mira qué datos reciben (argumentos en los sitios de llamada) y aplica la misma clave; la etapa 5 ya intenta XOR de un byte automáticamente.

### 🟠 Tabla de punteros mezclados con datos en __DATA,__vdata 

_Gravedad media · confianza media · `0x10000c028`_

3 punteros y 3 valores no-puntero intercalados en una sección propia: suele ser una tabla cifrada/indexada (p. ej. punteros XOR o índices de strings).

> **Cómo deshacerlo / rodearlo:** Exporta la sección y prueba a descifrar las entradas no-puntero (XOR con constantes de las funciones que la leen).

### 🟡 2 cadenas de thunks 

_Gravedad baja · confianza alta · `0x100004784`_

Funciones que solo saltan a otra que solo salta…: ocultan el destino real.

- `0x100004784` _thunk_a → … (3 saltos) → _opaque_guard
- `0x100004788` _thunk_b → … (2 saltos) → _opaque_guard

> **Cómo deshacerlo / rodearlo:** Reva ya resuelve cada cadena hasta la implementación final (columna thunk→).

**Secciones no estándar**

| Sección | Tamaño | Entropía | Punteros | Otros datos |
|---|---|---|---|---|
| __DATA,__vdata (0x10000c028) | 48 | 2.29 | 3 | 3 |

<a id="etapa-14"></a>
## 14. Informe consolidado

| | |
|---|---|
| Hallazgos totales | 29 |
| Puntuación de dificultad | 10.0/10 |

**Hallazgos por gravedad**

| Gravedad | Nº |
|---|---|
| alta | 9 |
| media | 10 |
| baja | 4 |
| info | 6 |

**Protecciones detectadas**

| Técnica | Gravedad | Dónde |
|---|---|---|
| Swizzling / sustitución de métodos (1 usos) | media | 0x1000042fc |
| Enumeración de imágenes cargadas (detección de inyección) (3 usos) | media | 0x1000041b4 |
| Cambio de permisos de memoria (parcheo en runtime) (1 usos) | media | 0x100004290 |
| Interrogación del sistema / anti-debug (2 usos) | alta | 0x100004174 |
| 3 APIs sensibles resueltas con dlsym | alta | 0x10000418c |
| 1 syscalls inline (svc #0x80) | alta | 0x100004754 |
| Detección de jailbreak (3 indicadores) | alta | 0x100004a6a |
| Detección de instrumentación/hooking (2 indicadores) | alta | 0x100004ab2 |
| Control-flow flattening en _flattened | alta | 0x1000040a4 |
| 1 rutinas de descifrado XOR | media | 0x100004000 |
| 1 predicados opacos | media | 0x100004760 |
| 1 instrucciones udf dentro de funciones | media | 0x100004778 |
| Tabla de punteros mezclados con datos en __DATA,__vdata | media | 0x10000c028 |

**Inventario de secretos y endpoints**

| Tipo | Valor | Dónde |
|---|---|---|
| secret | Posible secreto: "eyJ1c2VyIjoiZGVtbyIsInJvbGUiOiJhZG1pbiIsImV4cCI6…" | 0x1000049f6 |
| xor | String cifrada con XOR (clave 0x5a): "https://secret.example.com" | 0x100004944 |
| key | Posible clave embebida: _kEmbeddedKey (32 bytes) | 0x1000048fc |
| key | Posible IV/nonce embebida: _kIV (16 bytes) | 0x10000491c |
| pem | Clave pública/certificado embebido (PEM) | 0x10000495f |
| endpoint (dominio) | telemetry.audit-demo.net | 0x100004bb6 |
| endpoint (WebSocket) | wss://ws.audit-demo.com/live | 0x100004c12 |
| endpoint (IP) | 203.0.113.77:9001 | 0x100004c12 |
| endpoint (URL) | https://api.audit-demo.com/v2/auth/login | 0x1000080f0 |
