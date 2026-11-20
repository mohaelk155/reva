# Diff · Audit_arm64 → Audit_v2_arm64

| | |
|---|---|
| Funciones | 22 → 24 |
| Idénticas | 20 |
| Modificadas | 2 |
| Nuevas | 2 |
| Eliminadas | 0 |
| Parecido del código | 92.0% |
| Strings | +3 / −2 |
| Clases | +0 / −0 / ~1 |
| Claves y constantes | 2 cambios |

## Funciones modificadas

| Parecido | A | B | Función | Emparejada por |
|---:|---|---|---|---|
| 70.6% | `0x100004124` | `0x10000416c` | _opaque | name |
| 98.7% | `0x10000460c` | `0x1000046a0` | _main | name |

## Funciones nuevas

- `0x100004000` _telemetry_v2 (72 B)
- `0x100004474` -[SecureStore wipeAll] (56 B)

## Funciones eliminadas


## Clases y métodos

- **SecureStore** (changed): +-wipeAll −

## Claves, constantes y secretos

- [added] Posible clave embebida: _kEmbeddedKey (32 bytes) — `11 22 c1 58 7e 02 d4 b9 61 ee 13 8c 47 f5 2a 90 bd 06 7f c3 58 e1 24 9a 3b d8 6c 15 a7 4e f2 81`
- [removed] Posible clave embebida: _kEmbeddedKey (32 bytes) — `9f 3a c1 58 7e 02 d4 b9 61 ee 13 8c 47 f5 2a 90 bd 06 7f c3 58 e1 24 9a 3b d8 6c 15 a7 4e f2 81`

## Strings

- \+ `/var/mobile/Containers/Data/Application/wipe.flag`
- \+ `AuditDemo/2.5 (iPhone; iOS 17.2)`
- \+ `https://api.audit-demo.com/v3/auth/login`
- − `AuditDemo/2.4 (iPhone; iOS 17.0)`
- − `https://api.audit-demo.com/v2/auth/login`
