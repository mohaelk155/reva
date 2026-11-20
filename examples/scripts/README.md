# Scripts de ejemplo

| Script | Qué hace |
|---|---|
| `ida_classico.py` | IDAPython puro (`idc`/`idautils`/`idaapi`): funciones con llamantes, URLs y quién las usa, instrucciones y bytes |
| `renombrar_por_strings.py` | Renombra funciones `sub_…` según la string que usan (binarios stripped) y deja un comentario |
| `objc_y_auditoria.py` | API nativa `reva`: clases ObjC con métodos e IMPs, y los hallazgos graves de ANALIZAR TODO |

```bash
reva script fixtures/App_arm64 examples/scripts/ida_classico.py
reva script fixtures/App_arm64_stripped examples/scripts/renombrar_por_strings.py
reva script fixtures/Audit_arm64 examples/scripts/objc_y_auditoria.py
```

En la app: botón **Python** → **Ejecutar script…**
