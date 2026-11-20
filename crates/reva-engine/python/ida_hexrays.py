"""Compatibilidad mínima con ``ida_hexrays`` usando el decompilador de Reva (ARM64)."""
import reva as _r


class DecompilationFailure(Exception):
    pass


class _Line:
    def __init__(self, text, ea):
        self.line = text
        self.ea = ea


class cfunc_t:
    """Resultado de ``decompile(ea)``: ``str(cf)`` da el pseudo-C completo."""

    def __init__(self, d):
        self._d = d
        self.entry_ea = d["function"]
        self.name = d["name"]
        self.signature = d["signature"]
        self.warnings = d.get("warnings", [])

    def __str__(self):
        return "\n".join(l["text"] for l in self._d["lines"])

    def get_pseudocode(self):
        return [_Line(l["text"], l.get("addr")) for l in self._d["lines"]]


def init_hexrays_plugin(*_):
    return True


def decompile(ea, *_args, **_kw):
    try:
        return cfunc_t(_r.call("decompile", ea=_r._ea(ea)))
    except Exception as e:  # noqa: BLE001
        raise DecompilationFailure(str(e)) from e


def decompile_func(f, *a, **kw):
    return decompile(getattr(f, "start_ea", f), *a, **kw)
