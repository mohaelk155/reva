# Informe de análisis · Native_arm64.so

Reva 0.1.0 · arm64 · ELF shared object (.so) · libnative.so · 3 hallazgos · 1 ms

## Resumen ejecutivo

- Qué es: ELF shared object (.so) · libnative.so arm64 para Linux/Android; 6 funciones, 0 clases ObjC y 2 strings.
- Arquitectura: clases principales ; librerías detectadas: ninguna.
- Red: 1 endpoints.
- Cripto y datos: algoritmos ninguno; 0 claves/IV embebidos probables; 0 PEM; persistencia: ninguna detectada.
- Protecciones: strings/datos cifrados con XOR, confusión de símbolos — puntuación de dificultad 2.5/10.

## Puntuación de dificultad de análisis: **2.5/10**

- +1.0 strings/datos cifrados con XOR
- +0.5 confusión de símbolos

## Etapas

| # | Etapa | Hallazgos | Tiempo |
|---:|---|---:|---:|
| 1 | [Formato y estructura](#etapa-1) | 1 | 0.6 ms |
| 2 | [Símbolos y exportaciones](#etapa-2) | 0 | 0.0 ms |
| 3 | [Clases y objetos](#etapa-3) | 0 | 0.0 ms |
| 4 | [Funciones y flujo de control](#etapa-4) | 0 | 0.0 ms |
| 5 | [Strings y referencias](#etapa-5) | 0 | 0.1 ms |
| 6 | [Grafo de llamadas](#etapa-6) | 0 | 0.0 ms |
| 7 | [Puntos de entrada](#etapa-7) | 0 | 0.0 ms |
| 8 | [Recursos y assets](#etapa-8) | 0 | 0.1 ms |
| 9 | [Criptografía y secretos](#etapa-9) | 0 | 0.4 ms |
| 10 | [Red y endpoints](#etapa-10) | 0 | 0.0 ms |
| 11 | [Persistencia](#etapa-11) | 0 | 0.0 ms |
| 12 | [Alteraciones de control](#etapa-12) | 0 | 0.0 ms |
| 13 | [Detección de ofuscación](#etapa-13) | 2 | 0.0 ms |
| 14 | [Informe consolidado](#etapa-14) | 0 | 0.0 ms |

<a id="etapa-1"></a>
## 1. Formato y estructura

| | |
|---|---|
| Fichero | Native_arm64.so |
| Tipo | ELF shared object (.so) · libnative.so |
| Arquitectura | arm64 |
| Tamaño del slice | 4776 bytes |
| Flags | PIE |
| Segmentos / secciones | 3 / 18 |
| Fixups | None |
| Cifrado | sin LC_ENCRYPTION_INFO |
| Firma | sin firma |
| Librerías dinámicas | 0 |

### 🔵 Sin firma de código 

_Gravedad info · confianza alta_

No hay LC_CODE_SIGNATURE: el binario debe firmarse para ejecutarse en iOS.

<a id="etapa-2"></a>
## 2. Símbolos y exportaciones

| | |
|---|---|
| Símbolos | 21 |
| Locales / externos / importados | 12 / 5 / 4 |
| Exports | 5 |
| Function starts | 0 |
| Funciones sin nombre (sub_) | 0 de 6 |
| Nombradas desde metadatos ObjC | 0 |
| Binds clásicos | 4 |

**Imports por librería**

| Librería | Nº | Ejemplos |
|---|---|---|
| ? | 4 | malloc, memcpy, printf, strlen |

<a id="etapa-3"></a>
## 3. Clases y objetos

| | |
|---|---|
| Clases | 0 |
| Categorías | 0 |
| Protocolos | 0 |
| Métodos | 0 |
| Ivars | 0 |
| Propiedades | 0 |

<a id="etapa-4"></a>
## 4. Funciones y flujo de control

| | |
|---|---|
| Funciones | 6 |
| Instrucciones / bloques | 75 / 12 |
| Tamaño medio | 50 bytes |
| Cobertura de __text | 100.0% (0 huecos) |
| Thunks | 0 |
| noreturn | 0 |
| Jump tables (switch) | 0 |
| Origen de la detección | symbol 6 |

**Funciones más grandes**

| Función | Tamaño | Bloques | Llamadas |
|---|---|---|---|
| check_license (0x6a8) | 176 | 4 | 6 |
| compute (0x670) | 56 | 1 | 0 |
| xor_decrypt (0x62c) | 44 | 4 | 0 |
| op_add (0x658) | 8 | 1 | 0 |
| op_mul (0x660) | 8 | 1 | 0 |
| op_xor (0x668) | 8 | 1 | 0 |

<a id="etapa-5"></a>
## 5. Strings y referencias

| | |
|---|---|
| Strings (sin metadatos ObjC) | 2 |
| CFStrings | 0 |
| Selectores ObjC | 0 |

**Strings por categoría**

| Categoría | Nº | Ejemplos |
|---|---|---|
| url | 1 | "https://api.native-demo.com/v1/license/c…" |
| format | 1 | "%s %s %s⏎" |

<a id="etapa-6"></a>
## 6. Grafo de llamadas

| | |
|---|---|
| Nodos / aristas | 6 / 1 |
| Raíces (sin llamantes locales) | 5 |
| Hojas (no llaman a nada local) | 5 |
| Subsistemas (componentes con ≥2 funciones) | 1 |
| Ciclos de recursión | 0 |

**Más llamadas (fan-in)**

| Función | Llamantes | Llama a |
|---|---|---|
| op_mul (0x660) | 1 | 0 |

**Más llamadoras (fan-out)**

| Función | Llama a | Llamantes |
|---|---|---|
| check_license (0x6a8) | 1 | 0 |

**Subsistemas más grandes**

| Funciones | Ejemplos |
|---|---|
| 2 | op_mul, check_license |

<a id="etapa-7"></a>
## 7. Puntos de entrada

| | |
|---|---|
| Funciones exportadas (API de la dylib) | 3 |
| Puntos de entrada | 4 |

**Puntos de entrada**

| Tipo | Función | Cuándo se ejecuta |
|---|---|---|
| callback (puntero en datos) | xor_decrypt (0x62c) | invocado indirectamente |
| callback (puntero en datos) | op_add (0x658) | invocado indirectamente |
| callback (puntero en datos) | op_mul (0x660) | invocado indirectamente |
| callback (puntero en datos) | op_xor (0x668) | invocado indirectamente |

<a id="etapa-8"></a>
## 8. Recursos y assets

| | |
|---|---|
| Info.plist embebido | no (en una app está en el bundle, junto al ejecutable) |
| Recursos referenciados | 0 |

<a id="etapa-9"></a>
## 9. Criptografía y secretos

| | |
|---|---|
| Llamadas a APIs criptográficas | 0 |
| Algoritmos por constantes | ninguno |

<a id="etapa-10"></a>
## 10. Red y endpoints

| | |
|---|---|
| Endpoints | 1 |
| Dominios | api.native-demo.com |
| Pila de red |  |

**Mapa de endpoints**

| Endpoint | Tipo | Usado en |
|---|---|---|
| https://api.native-demo.com/v1/license/check (0x4f2) | URL | check_license+0x78 |

<a id="etapa-11"></a>
## 11. Persistencia

| | |
|---|---|
| Operaciones de persistencia | 0 |

<a id="etapa-12"></a>
## 12. Alteraciones de control


<a id="etapa-13"></a>
## 13. Detección de ofuscación

| | |
|---|---|
| Técnicas de ofuscación detectadas | 2 |

### 🔴 Confusión de símbolos 

_Gravedad alta · confianza media · `0x780`_

Stubs o símbolos con nombre de API del sistema que en realidad apuntan a código propio: engaña al decompilador.

- `0x780` stub xor_decrypt apunta a código local 0x62c (xor_decrypt)

> **Cómo deshacerlo / rodearlo:** Ignora el nombre: sigue la dirección real del destino (evidencias).

### 🟠 1 rutinas de descifrado XOR 

_Gravedad media · confianza media · `0x62c`_

Bucles que leen bytes, aplican XOR y los escriben: descifrado de strings o datos en tiempo de ejecución.

- `0x62c` xor_decrypt — bucle con 1 EOR + carga + guardado

> **Cómo deshacerlo / rodearlo:** Mira qué datos reciben (argumentos en los sitios de llamada) y aplica la misma clave; la etapa 5 ya intenta XOR de un byte automáticamente.

<a id="etapa-14"></a>
## 14. Informe consolidado

| | |
|---|---|
| Hallazgos totales | 3 |
| Puntuación de dificultad | 2.5/10 |

**Hallazgos por gravedad**

| Gravedad | Nº |
|---|---|
| alta | 1 |
| media | 1 |
| baja | 0 |
| info | 1 |

**Protecciones detectadas**

| Técnica | Gravedad | Dónde |
|---|---|---|
| 1 rutinas de descifrado XOR | media | 0x62c |
| Confusión de símbolos | alta | 0x780 |

**Inventario de secretos y endpoints**

| Tipo | Valor | Dónde |
|---|---|---|
| endpoint (URL) | https://api.native-demo.com/v1/license/check | 0x4f2 |
