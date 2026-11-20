# Reva · App_arm64 — clase AuthGateViewController

| | |
|---|---|
| Binario | `App_arm64` · arm64 · MH_EXECUTE |
| Plataforma | iOS 15.0 |
| UUID | `4C4C441A-5555-3144-A185-9508837E3CA2` |
| Selección | clase AuthGateViewController |
| Dependencias | 2 nivel(es) |
| Funciones | 4 raíz + 5 dependencias (de 15 · cobertura 100.0%) |
| Generado por | Reva 0.1.0 |

## Índice

| # | Nivel | Dirección | Tamaño | Función | Llegó desde |
|---:|---|---|---:|---|---|
| 1 | raíz | `0x1000041b0` | 76 | [`-[AuthGateViewController initWithUnlockHandler:]`](#f-1000041b0) |  |
| 2 | raíz | `0x1000041fc` | 132 | [`-[AuthGateViewController beginInitialValidation]`](#f-1000041fc) |  |
| 3 | raíz | `0x100004280` | 68 | [`-[AuthGateViewController validate:]`](#f-100004280) |  |
| 4 | raíz | `0x1000042c4` | 28 | [`-[AuthGateViewController lockOut]`](#f-1000042c4) |  |
| 5 | 1 | `0x100004014` | 192 | [`_classify`](#f-100004014) | [`-[AuthGateViewController beginInitialValidation]`](#f-1000041fc) |
| 6 | 1 | `0x1000040d4` | 60 | [`_checksum`](#f-1000040d4) | [`-[AuthGateViewController validate:]`](#f-100004280) |
| 7 | 1 | `0x100004114` | 48 | [`+[NetworkClient shared]`](#f-100004114) | [`-[AuthGateViewController beginInitialValidation]`](#f-1000041fc) |
| 8 | 1 | `0x100004144` | 64 | [`-[NetworkClient sendRequest:]`](#f-100004144) | [`-[AuthGateViewController beginInitialValidation]`](#f-1000041fc) |
| 9 | 1 | `0x100004184` | 12 | [`-[NetworkClient fetchConfig]`](#f-100004184) | [`-[AuthGateViewController beginInitialValidation]`](#f-1000041fc) |

## Grafo de llamadas

```mermaid
graph LR
  n1000041b0["-[AuthGateViewController initWithUnlockHandler:]"]:::root
  n1000041fc["-[AuthGateViewController beginInitialValidation]"]:::root
  n100004280["-[AuthGateViewController validate:]"]:::root
  n1000042c4["-[AuthGateViewController lockOut]"]:::root
  n100004014["_classify"]
  n1000040d4["_checksum"]
  n100004114["+[NetworkClient shared]"]
  n100004144["-[NetworkClient sendRequest:]"]
  n100004184["-[NetworkClient fetchConfig]"]
  n1000041fc --> n100004014
  n1000041fc --> n100004114
  n1000041fc --> n100004144
  n1000041fc --> n100004184
  n1000041fc --> n100004280
  n1000041fc --> n1000042c4
  n100004280 --> n1000040d4
  classDef root fill:#2d6cdf,color:#fff
```

## Strings referenciadas (14)

| Dirección | Categoría | Valor | Usada en |
|---|---|---|---|
| `0x1000044e0` | base64 | `c2VjcmV0LWtleS0xMjM0NTY3ODkwYWJjZGVm` | -[AuthGateViewController validate:]+0x24 |
| `0x100004511` | text | `ok` | _classify+0x68 |
| `0x100004514` | text | `retry` | _classify+0xb4 |
| `0x10000451a` | error | `denied` | _classify+0x40 |
| `0x100004521` | error | `expired` | _classify+0x9c |
| `0x100004529` | error | `banned` | _classify+0x20 |
| `0x100004530` | text | `maintenance` | _classify+0xa8 |
| `0x10000453c` | text | `update-required` | _classify+0x5c |
| `0x10000454c` | format | `unknown code %d⏎` | _classify+0x84 |
| `0x10000455d` | format | `POST %s%s⏎` | -[NetworkClient sendRequest:]+0x18 |
| `0x100004585` | path | `/session` | -[AuthGateViewController beginInitialValidation]+0x30 |
| `0x10000458e` | error | `Too many attempts, locking out` | -[AuthGateViewController lockOut]+0x8 |
| `0x1000045b6` | url | `https://api.example.com/v1/validate` | -[NetworkClient sendRequest:]+0xc |
| `0x100008040` | text | `{"mode":"strict","ttl":3600}` | -[NetworkClient fetchConfig] |

## Imports usados (6)

| Import | Usado por |
|---|---|
| `_puts` | [`_classify`](#f-100004014), [`-[AuthGateViewController lockOut]`](#f-1000042c4) |
| `_printf` | [`_classify`](#f-100004014), [`-[NetworkClient sendRequest:]`](#f-100004144) |
| `_objc_alloc_init` | [`+[NetworkClient shared]`](#f-100004114) |
| `_objc_msgSendSuper2` | [`-[AuthGateViewController initWithUnlockHandler:]`](#f-1000041b0) |
| `_objc_msgSend` | [`-[AuthGateViewController beginInitialValidation]`](#f-1000041fc) |
| `_exit` | [`-[AuthGateViewController lockOut]`](#f-1000042c4) |

## Objective-C

**Clases referenciadas:** `AuthGateViewController`, `NetworkClient`

**Selectores:** `alloc`, `fetchConfig`, `init`, `lockOut`, `sendRequest:`, `shared`, `validate:`


## Funciones

<a id="f-1000041b0"></a>
### 1. `-[AuthGateViewController initWithUnlockHandler:]`

- `0x1000041b0`–`0x1000041fc` · 76 bytes · 19 instrucciones · 3 bloques · origen `symbol` · raíz
- **Llamada desde:** `_main+0x28` (msgSend `0x100004308`)
- **Llama a:** `_objc_msgSendSuper2`
- **objc_msgSend:**
  - `0x1000041dc` `-[super(NSObject) init]`
- **Datos:**
  - `0x10000c248` `superRef_AuthGateViewController` (read) — class AuthGateViewController
  - `0x10000c250` `selRef_init` (read) — sel "init"
- **ivars:** `0x1000041e4` self->_handler  [AuthGateViewController]  (escritura) · `0x1000041e8` self->_attempts  [AuthGateViewController]  (escritura)

```asm
-[AuthGateViewController initWithUnlockHandler:]:
     1000041b0  d100c3ff  sub      sp, sp, #0x30
     1000041b4  a9014ff4  stp      x20, x19, [sp, #0x10]
     1000041b8  a9027bfd  stp      x29, x30, [sp, #0x20]
     1000041bc  910083fd  add      x29, sp, #0x20
     1000041c0  aa0203f3  mov      x19, x2
     1000041c4  d503201f  nop
     1000041c8  58040408  ldr      x8, 0x10000c248                      ; superRef_AuthGateViewController
     1000041cc  a90023e0  stp      x0, x8, [sp]
     1000041d0  d503201f  nop
     1000041d4  580403e1  ldr      x1, 0x10000c250                      ; selRef_init  (sel "init")
     1000041d8  910003e0  mov      x0, sp
     1000041dc  940000b5  bl       _objc_msgSendSuper2                  ; -[super(NSObject) init]
     1000041e0  b4000060  cbz      x0, loc_1000041EC
loc_1000041E4:
     1000041e4  f9000813  str      x19, [x0, #0x10]                     ; self->_handler  [AuthGateViewController]  (escritura)
     1000041e8  b900081f  str      wzr, [x0, #0x8]                      ; self->_attempts  [AuthGateViewController]  (escritura)
loc_1000041EC:
     1000041ec  a9427bfd  ldp      x29, x30, [sp, #0x20]
     1000041f0  a9414ff4  ldp      x20, x19, [sp, #0x10]
     1000041f4  9100c3ff  add      sp, sp, #0x30
     1000041f8  d65f03c0  ret
```

<a id="f-1000041fc"></a>
### 2. `-[AuthGateViewController beginInitialValidation]`

- `0x1000041fc`–`0x100004280` · 132 bytes · 33 instrucciones · 3 bloques · origen `symbol` · raíz
- **Llamada desde:** `_main+0x34` (msgSend `0x100004314`), `_call_via_selector_stubs+0x4` (msgSend `0x100004340`)
- **Llama a:** [`_classify`](#f-100004014), [`+[NetworkClient shared]`](#f-100004114), [`-[NetworkClient sendRequest:]`](#f-100004144), [`-[NetworkClient fetchConfig]`](#f-100004184), [`-[AuthGateViewController validate:]`](#f-100004280), [`-[AuthGateViewController lockOut]`](#f-1000042c4), `_objc_msgSend`
- **objc_msgSend:**
  - `0x10000421c` `+[NetworkClient shared]` → [`0x100004114`](#f-100004114)
  - `0x100004234` `-[NetworkClient sendRequest:]` → [`0x100004144`](#f-100004144) _(implementador único)_
  - `0x100004244` `-[NetworkClient fetchConfig]` → [`0x100004184`](#f-100004184) _(implementador único)_
  - `0x100004258` `-[AuthGateViewController validate:]` → [`0x100004280`](#f-100004280)
  - `0x10000426c` `-[AuthGateViewController lockOut]` → [`0x1000042c4`](#f-1000042c4)
- **Strings:**
  - `0x100004585` _path_ `/session`
- **Datos:**
  - `0x10000c258` `selRef_shared` (read) — sel "shared"
  - `0x10000c260` `selRef_sendRequest:` (read) — sel "sendRequest:"
  - `0x10000c268` `selRef_fetchConfig` (read) — sel "fetchConfig"
  - `0x10000c270` `selRef_validate:` (read) — sel "validate:"
  - `0x10000c278` `selRef_lockOut` (read) — sel "lockOut"
  - `0x10000c2c8` `classRef_NetworkClient` (read) — class NetworkClient
- **ivars:** `0x100004270` self->_attempts  [AuthGateViewController]

```asm
-[AuthGateViewController beginInitialValidation]:
     1000041fc  a9be4ff4  stp      x20, x19, [sp, #-0x20]!
     100004200  a9017bfd  stp      x29, x30, [sp, #0x10]
     100004204  910043fd  add      x29, sp, #0x10
     100004208  aa0003f3  mov      x19, x0
     10000420c  d503201f  nop
     100004210  580405c0  ldr      x0, 0x10000c2c8                      ; classRef_NetworkClient
     100004214  d503201f  nop
     100004218  58040201  ldr      x1, 0x10000c258                      ; selRef_shared  (sel "shared")
     10000421c  940000a8  bl       _objc_msgSend                        ; +[NetworkClient shared]  → 0x100004114
     100004220  aa0003f4  mov      x20, x0
     100004224  d503201f  nop
     100004228  580401c1  ldr      x1, 0x10000c260                      ; selRef_sendRequest:  (sel "sendRequest:")
     10000422c  30001ac2  adr      x2, 0x100004585                      ; "/session"
     100004230  d503201f  nop
     100004234  940000a2  bl       _objc_msgSend                        ; -[NetworkClient sendRequest:]  → 0x100004144  (implementador único)
     100004238  d503201f  nop
     10000423c  58040161  ldr      x1, 0x10000c268                      ; selRef_fetchConfig  (sel "fetchConfig")
     100004240  aa1403e0  mov      x0, x20
     100004244  9400009e  bl       _objc_msgSend                        ; -[NetworkClient fetchConfig]  → 0x100004184  (implementador único)
     100004248  aa0003e2  mov      x2, x0
     10000424c  d503201f  nop
     100004250  58040101  ldr      x1, 0x10000c270                      ; selRef_validate:  (sel "validate:")
     100004254  aa1303e0  mov      x0, x19
     100004258  94000099  bl       _objc_msgSend                        ; -[AuthGateViewController validate:]  → 0x100004280
     10000425c  350000a0  cbnz     w0, loc_100004270
loc_100004260:
     100004260  d503201f  nop
     100004264  580400a1  ldr      x1, 0x10000c278                      ; selRef_lockOut  (sel "lockOut")
     100004268  aa1303e0  mov      x0, x19
     10000426c  94000094  bl       _objc_msgSend                        ; -[AuthGateViewController lockOut]  → 0x1000042c4
loc_100004270:
     100004270  b9400a60  ldr      w0, [x19, #0x8]                      ; self->_attempts  [AuthGateViewController]
     100004274  a9417bfd  ldp      x29, x30, [sp, #0x10]
     100004278  a8c24ff4  ldp      x20, x19, [sp], #0x20
     10000427c  17ffff66  b        _classify
```

<a id="f-100004280"></a>
### 3. `-[AuthGateViewController validate:]`

- `0x100004280`–`0x1000042c4` · 68 bytes · 17 instrucciones · 3 bloques · origen `symbol` · raíz
- **Llamada desde:** [`-[AuthGateViewController beginInitialValidation]+0x5c`](#f-1000041fc) (msgSend `0x100004258`)
- **Llama a:** [`_checksum`](#f-1000040d4)
- **Strings:**
  - `0x1000044e0` _base64_ `c2VjcmV0LWtleS0xMjM0NTY3ODkwYWJjZGVm`
- **ivars:** `0x100004280` self->_attempts  [AuthGateViewController] · `0x100004288` self->_attempts  [AuthGateViewController]  (escritura)

```asm
-[AuthGateViewController validate:]:
     100004280  b9400808  ldr      w8, [x0, #0x8]                       ; self->_attempts  [AuthGateViewController]
     100004284  11000509  add      w9, w8, #0x1
     100004288  b9000809  str      w9, [x0, #0x8]                       ; self->_attempts  [AuthGateViewController]  (escritura)
     10000428c  7100091f  cmp      w8, #0x2
     100004290  5400006d  b.le     loc_10000429C
loc_100004294:
     100004294  52800000  mov      w0, #0x0
     100004298  d65f03c0  ret
loc_10000429C:
     10000429c  a9bf7bfd  stp      x29, x30, [sp, #-0x10]!
     1000042a0  910003fd  mov      x29, sp
     1000042a4  100011e0  adr      x0, 0x1000044e0                      ; "c2VjcmV0LWtleS0xMjM0NTY3ODkwYWJjZGVm"
     1000042a8  d503201f  nop
     1000042ac  52800201  mov      w1, #0x10
     1000042b0  97ffff89  bl       _checksum
     1000042b4  7100001f  cmp      w0, #0x0
     1000042b8  1a9f07e0  cset     w0, ne
     1000042bc  a8c17bfd  ldp      x29, x30, [sp], #0x10
     1000042c0  d65f03c0  ret
```

<a id="f-1000042c4"></a>
### 4. `-[AuthGateViewController lockOut]`

- `0x1000042c4`–`0x1000042e0` · 28 bytes · 7 instrucciones · 1 bloques · origen `symbol` · raíz · **noreturn**
- **Llamada desde:** [`-[AuthGateViewController beginInitialValidation]+0x70`](#f-1000041fc) (msgSend `0x10000426c`), `_call_via_selector_stubs+0x8` (msgSend `0x100004344`)
- **Llama a:** `_puts`, `_exit`
- **Strings:**
  - `0x10000458e` _error_ `Too many attempts, locking out`

```asm
-[AuthGateViewController lockOut]:
     1000042c4  a9bf7bfd  stp      x29, x30, [sp, #-0x10]!
     1000042c8  910003fd  mov      x29, sp
     1000042cc  50001600  adr      x0, 0x10000458e                      ; "Too many attempts, locking out"
     1000042d0  d503201f  nop
     1000042d4  9400006b  bl       _puts
     1000042d8  52800060  mov      w0, #0x3
     1000042dc  9400007b  bl       _exit
```

<a id="f-100004014"></a>
### 5. `_classify`

- `0x100004014`–`0x1000040d4` · 192 bytes · 48 instrucciones · 17 bloques · origen `symbol` · dependencia nivel 1
- **Llamada desde:** `_helper_thunk` (tailcall `0x100004110`), [`-[AuthGateViewController beginInitialValidation]+0x80`](#f-1000041fc) (tailcall `0x10000427c`)
- **Llama a:** `_puts`, `_printf`
- **Strings:**
  - `0x100004511` _text_ `ok`
  - `0x100004514` _text_ `retry`
  - `0x10000451a` _error_ `denied`
  - `0x100004521` _error_ `expired`
  - `0x100004529` _error_ `banned`
  - `0x100004530` _text_ `maintenance`
  - `0x10000453c` _text_ `update-required`
  - `0x10000454c` _format_ `unknown code %d⏎`

```asm
_classify:
     100004014  7100081f  cmp      w0, #0x2
     100004018  5400014d  b.le     loc_100004040
loc_10000401C:
     10000401c  7100101f  cmp      w0, #0x4
     100004020  5400020c  b.gt     loc_100004060
loc_100004024:
     100004024  71000c1f  cmp      w0, #0x3
     100004028  54000440  b.eq     loc_1000040B0
loc_10000402C:
     10000402c  7100101f  cmp      w0, #0x4
     100004030  540002c1  b.ne     loc_100004088
loc_100004034:
     100004034  300027a0  adr      x0, 0x100004529                      ; "banned"
     100004038  d503201f  nop
     10000403c  14000111  b        _puts
loc_100004040:
     100004040  340001e0  cbz      w0, loc_10000407C
loc_100004044:
     100004044  7100041f  cmp      w0, #0x1
     100004048  54000400  b.eq     loc_1000040C8
loc_10000404C:
     10000404c  7100081f  cmp      w0, #0x2
     100004050  540001c1  b.ne     loc_100004088
loc_100004054:
     100004054  50002620  adr      x0, 0x10000451a                      ; "denied"
     100004058  d503201f  nop
     10000405c  14000109  b        _puts
loc_100004060:
     100004060  7100141f  cmp      w0, #0x5
     100004064  540002c0  b.eq     loc_1000040BC
loc_100004068:
     100004068  7100181f  cmp      w0, #0x6
     10000406c  540000e1  b.ne     loc_100004088
loc_100004070:
     100004070  10002660  adr      x0, 0x10000453c                      ; "update-required"
     100004074  d503201f  nop
     100004078  14000102  b        _puts
loc_10000407C:
     10000407c  300024a0  adr      x0, 0x100004511                      ; "ok"
     100004080  d503201f  nop
     100004084  140000ff  b        _puts
loc_100004088:
     100004088  d10083ff  sub      sp, sp, #0x20
     10000408c  a9017bfd  stp      x29, x30, [sp, #0x10]
     100004090  910043fd  add      x29, sp, #0x10
     100004094  f90003e0  str      x0, [sp]
     100004098  100025a0  adr      x0, 0x10000454c                      ; "unknown code %d⏎"
     10000409c  d503201f  nop
     1000040a0  940000fb  bl       _printf
     1000040a4  a9417bfd  ldp      x29, x30, [sp, #0x10]
     1000040a8  910083ff  add      sp, sp, #0x20
     1000040ac  d65f03c0  ret
loc_1000040B0:
     1000040b0  30002380  adr      x0, 0x100004521                      ; "expired"
     1000040b4  d503201f  nop
     1000040b8  140000f2  b        _puts
loc_1000040BC:
     1000040bc  100023a0  adr      x0, 0x100004530                      ; "maintenance"
     1000040c0  d503201f  nop
     1000040c4  140000ef  b        _puts
loc_1000040C8:
     1000040c8  10002260  adr      x0, 0x100004514                      ; "retry"
     1000040cc  d503201f  nop
     1000040d0  140000ec  b        _puts
```

<a id="f-1000040d4"></a>
### 6. `_checksum`

- `0x1000040d4`–`0x100004110` · 60 bytes · 15 instrucciones · 5 bloques · origen `symbol` · dependencia nivel 1 · **leaf**
- **Llamada desde:** [`-[AuthGateViewController validate:]+0x30`](#f-100004280) (call `0x1000042b0`)

```asm
_checksum:
     1000040d4  7100043f  cmp      w1, #0x1
     1000040d8  5400016b  b.lt     loc_100004104
loc_1000040DC:
     1000040dc  2a0103e9  mov      w9, w1
     1000040e0  52800b48  mov      w8, #0x5a
loc_1000040E4:
     1000040e4  531b690a  lsl      w10, w8, #0x5
     1000040e8  4b080148  sub      w8, w10, w8
     1000040ec  3840140a  ldrb     w10, [x0], #0x1
     1000040f0  4a0a0108  eor      w8, w8, w10
     1000040f4  f1000529  subs     x9, x9, #0x1
     1000040f8  54ffff61  b.ne     loc_1000040E4
loc_1000040FC:
     1000040fc  aa0803e0  mov      x0, x8
     100004100  d65f03c0  ret
loc_100004104:
     100004104  52800b48  mov      w8, #0x5a
     100004108  aa0803e0  mov      x0, x8
     10000410c  d65f03c0  ret
```

<a id="f-100004114"></a>
### 7. `+[NetworkClient shared]`

- `0x100004114`–`0x100004144` · 48 bytes · 12 instrucciones · 3 bloques · origen `symbol` · dependencia nivel 1
- **Llamada desde:** [`-[AuthGateViewController beginInitialValidation]+0x20`](#f-1000041fc) (msgSend `0x10000421c`)
- **Llama a:** `_objc_alloc_init`
- **objc_msgSend:**
  - `0x10000412c` `-[NetworkClient alloc+init]`
- **Datos:**
  - `0x10000c348` `_shared.s` (read/write) — (zerofill: 0 al cargar)

```asm
+[NetworkClient shared]:
     100004114  a9be4ff4  stp      x20, x19, [sp, #-0x20]!
     100004118  a9017bfd  stp      x29, x30, [sp, #0x10]
     10000411c  910043fd  add      x29, sp, #0x10
     100004120  90000053  adrp     x19, 0x10000c120                     ; _shared.s
     100004124  f941a668  ldr      x8, [x19, #0x348]                    ; _shared.s
     100004128  b5000068  cbnz     x8, loc_100004134
loc_10000412C:
     10000412c  940000db  bl       _objc_alloc_init                     ; -[NetworkClient alloc+init]
     100004130  f901a660  str      x0, [x19, #0x348]                    ; [w] _shared.s
loc_100004134:
     100004134  f941a660  ldr      x0, [x19, #0x348]                    ; _shared.s
     100004138  a9417bfd  ldp      x29, x30, [sp, #0x10]
     10000413c  a8c24ff4  ldp      x20, x19, [sp], #0x20
     100004140  d65f03c0  ret
```

<a id="f-100004144"></a>
### 8. `-[NetworkClient sendRequest:]`

- `0x100004144`–`0x100004184` · 64 bytes · 16 instrucciones · 1 bloques · origen `symbol` · dependencia nivel 1
- **Llamada desde:** [`-[AuthGateViewController beginInitialValidation]+0x38`](#f-1000041fc) (msgSend `0x100004234`)
- **Llama a:** `_printf`
- **Strings:**
  - `0x10000455d` _format_ `POST %s%s⏎`
  - `0x1000045b6` _url_ `https://api.example.com/v1/validate`
- **Datos:**
  - `0x10000c340` `_gCounter` (read/write) — (zerofill: 0 al cargar)

```asm
-[NetworkClient sendRequest:]:
     100004144  d10083ff  sub      sp, sp, #0x20
     100004148  a9017bfd  stp      x29, x30, [sp, #0x10]
     10000414c  910043fd  add      x29, sp, #0x10
     100004150  50002328  adr      x8, 0x1000045b6                      ; "https://api.example.com/v1/validate"
     100004154  d503201f  nop
     100004158  a9000be8  stp      x8, x2, [sp]
     10000415c  30002000  adr      x0, 0x10000455d                      ; "POST %s%s⏎"
     100004160  d503201f  nop
     100004164  940000ca  bl       _printf
     100004168  90000048  adrp     x8, 0x10000c168                      ; _gCounter
     10000416c  b9434109  ldr      w9, [x8, #0x340]                     ; _gCounter
     100004170  11000529  add      w9, w9, #0x1
     100004174  b9034109  str      w9, [x8, #0x340]                     ; [w] _gCounter
     100004178  a9417bfd  ldp      x29, x30, [sp, #0x10]
     10000417c  910083ff  add      sp, sp, #0x20
     100004180  d65f03c0  ret
```

<a id="f-100004184"></a>
### 9. `-[NetworkClient fetchConfig]`

- `0x100004184`–`0x100004190` · 12 bytes · 3 instrucciones · 1 bloques · origen `symbol` · dependencia nivel 1 · **leaf**
- **Llamada desde:** [`-[AuthGateViewController beginInitialValidation]+0x48`](#f-1000041fc) (msgSend `0x100004244`)
- **Strings:**
  - `0x100008040` _text_ `{"mode":"strict","ttl":3600}`

```asm
-[NetworkClient fetchConfig]:
     100004184  1001f5e0  adr      x0, 0x100008040                      ; @"{"mode":"strict","ttl":3600}"
     100004188  d503201f  nop
     10000418c  d65f03c0  ret
```
