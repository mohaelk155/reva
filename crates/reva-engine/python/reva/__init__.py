"""API nativa de Reva para Python.

    import reva
    for f in reva.functions():
        if "login" in f.name:
            print(hex(f.start), f.name, len(reva.xrefs_to(f.start)))

Los módulos ``idc``, ``idautils``, ``idaapi`` e ``ida_*`` ofrecen la API de
IDAPython sobre esta misma base, así que muchos scripts de IDA funcionan tal cual.
"""
import bisect as _bisect

from ._chan import RevaError, call

__all__ = [
    "BADADDR", "RevaError", "call", "info", "functions", "function", "name", "set_name", "resolve",
    "comment", "set_comment", "read", "u8", "u16", "u32", "u64", "insn", "disasm", "xrefs_to",
    "xrefs_from", "strings", "segments", "segment", "classes", "imports", "exports", "entries", "search",
    "find_bytes", "string_at", "describe", "audit", "jump", "here", "names", "help", "emulate", "emulate_call",
]

BADADDR = 0xFFFFFFFFFFFFFFFF
_cache = {}


def _invalidate():
    _cache.clear()


def _cached(key, fn):
    if key not in _cache:
        _cache[key] = fn()
    return _cache[key]


def _fmt(v):
    """Representación para la consola: direcciones en hex."""
    if isinstance(v, bool) or not isinstance(v, int):
        return repr(v)
    return hex(v) if v > 0xFFFF else repr(v)


class _Obj:
    __slots__ = ()

    def __repr__(self):
        fields = ", ".join(f"{k}={_fmt(getattr(self, k))}" for k in self.__slots__ if not k.startswith("_"))
        return f"{type(self).__name__}({fields})"


class Function(_Obj):
    __slots__ = ("start", "end", "name")

    def __init__(self, d):
        self.start, self.end, self.name = d["start"], d["end"], d["name"]

    @property
    def size(self):
        return self.end - self.start

    def detail(self):
        """Bloques, llamadas, método ObjC…"""
        return call("func", ea=self.start)

    def disasm(self):
        return disasm(self.start)

    def callers(self):
        return sorted({x.frm for x in xrefs_to(self.start) if x.code})


class Xref(_Obj):
    __slots__ = ("frm", "to", "type", "code")

    def __init__(self, d):
        self.frm, self.to, self.type, self.code = d["frm"], d["to"], d["type"], d["code"]


class Insn(_Obj):
    __slots__ = ("ea", "size", "mnem", "ops", "text", "target", "comment")

    def __init__(self, d):
        self.ea, self.size, self.mnem, self.ops, self.text = d["ea"], d["size"], d["mnem"], d["ops"], d["text"]
        self.target, self.comment = d.get("target"), d.get("comment")

    def __str__(self):
        return self.text


class String(_Obj):
    __slots__ = ("ea", "value", "length", "kind", "category", "section")

    def __init__(self, d):
        for k in self.__slots__:
            setattr(self, k, d[k])

    def __str__(self):
        return self.value


class Segment(_Obj):
    __slots__ = ("name", "segment", "start", "end", "perm", "code")

    def __init__(self, d):
        for k in self.__slots__:
            setattr(self, k, d.get(k))


def info():
    """Fichero, arquitectura, tipo, entry, rango de direcciones, recuentos."""
    return _cached("info", lambda: call("info"))


def functions():
    """Todas las funciones (ordenadas por dirección)."""
    return _cached("functions", lambda: [Function(d) for d in call("functions")])


def _starts():
    return _cached("starts", lambda: [f.start for f in functions()])


def function(ea):
    """Función que contiene ``ea`` o None. Acepta también un nombre."""
    ea = _ea(ea)
    fs = functions()
    i = _bisect.bisect_right(_starts(), ea) - 1
    if 0 <= i < len(fs) and fs[i].start <= ea < fs[i].end:
        return fs[i]
    d = call("func", ea=ea)  # funciones con bloques fuera de [start, end)
    return Function(d) if d else None


def _ea(x):
    if isinstance(x, str):
        r = resolve(x)
        if r is None:
            raise RevaError(f"no existe: {x}")
        return r
    return int(x)


def name(ea):
    ea = _ea(ea)
    fs = functions()
    i = _bisect.bisect_left(_starts(), ea)
    if i < len(fs) and fs[i].start == ea:
        return fs[i].name
    return call("name", ea=ea)


def names():
    """Lista de (dirección, nombre)."""
    return [tuple(x) for x in call("names")]


def set_name(ea, new_name):
    """Renombra (se refleja al momento en la interfaz). Cadena vacía = quitar nombre."""
    _invalidate()
    return call("set_name", ea=_ea(ea), name=new_name)


def resolve(name_or_ea):
    """Nombre (``_main``, ``-[Clase sel]``, ``sub_…``) o ``0x…`` → dirección o None."""
    if isinstance(name_or_ea, int):
        return name_or_ea
    return call("resolve", name=str(name_or_ea))


def comment(ea):
    return call("cmt", ea=_ea(ea))


def set_comment(ea, text):
    return call("set_cmt", ea=_ea(ea), text=text)


def read(ea, size):
    """Bytes en ``ea`` (None si no hay datos en el fichero)."""
    h = call("read", ea=_ea(ea), size=int(size))
    return bytes.fromhex(h) if h is not None else None


def _int(ea, n):
    b = read(ea, n)
    return int.from_bytes(b, "little") if b and len(b) == n else None


def u8(ea):
    return _int(ea, 1)


def u16(ea):
    return _int(ea, 2)


def u32(ea):
    return _int(ea, 4)


def u64(ea):
    return _int(ea, 8)


def insn(ea):
    """Instrucción decodificada en ``ea`` (None si no es código)."""
    d = call("insn", ea=_ea(ea))
    return Insn(d) if d else None


def disasm(ea):
    """Lista de instrucciones de la función que contiene ``ea``."""
    return [Insn(d) for d in call("disasm", ea=_ea(ea))]


def xrefs_to(ea):
    return [Xref(d) for d in call("xrefs_to", ea=_ea(ea))]


def xrefs_from(ea):
    return [Xref(d) for d in call("xrefs_from", ea=_ea(ea))]


def strings():
    return _cached("strings", lambda: [String(d) for d in call("strings")])


def string_at(ea):
    return call("string_at", ea=_ea(ea))


def segments():
    """Secciones (como los segmentos de IDA para Mach-O)."""
    return _cached("segments", lambda: [Segment(d) for d in call("segments")])


def segment(ea):
    d = call("segment_at", ea=_ea(ea))
    return Segment(d) if d else None


def classes():
    """Clases y categorías ObjC con métodos (kind, name, types, imp) e ivars."""
    return _cached("classes", lambda: call("classes"))


def decompile(ea):
    """Pseudo-C de la función que contiene ``ea`` (ARM64). Devuelve el texto."""
    d = call("decompile", ea=_ea(ea))
    return "\n".join(l["text"] for l in d["lines"])


def swift():
    """Metadatos Swift: ``{"types": [...], "protocols": [...], "conformances": [...]}``.

    Cada tipo trae kind (class/struct/enum), full_name, fields (name, type, var),
    methods (vtable: imp, kind, name), conformances y una ``declaration`` legible."""
    return _cached("swift", lambda: call("swift"))


def demangle(name, short=False):
    """Desenmaraña un símbolo Swift / C++ / MSVC / Rust (``None`` si no lo es)."""
    return call("demangle", name=name, short=bool(short))


def imports():
    return _cached("imports", lambda: call("imports"))


def exports():
    return call("exports")


def entries():
    return call("entries")


def search(query, limit=100):
    return call("search", query=query, limit=limit)


def find_bytes(pattern, limit=1000):
    """Patrón hex con comodines: ``"fd 7b ?? a9"``."""
    return call("find_bytes", pattern=pattern, limit=limit)


def describe(ea):
    return call("describe", ea=_ea(ea))


def _emu_arg(a):
    if isinstance(a, bool):
        return int(a)
    if isinstance(a, int):
        return a if a >= 0 else a & 0xFFFFFFFFFFFFFFFF
    if isinstance(a, (bytes, bytearray)):
        return "hex:" + " ".join(f"{b:02x}" for b in a)
    if isinstance(a, str):
        return a if a.startswith(("buf:", "hex:", '"', "0x", "@")) else '"' + a + '"'
    raise RevaError(f"argumento no soportado: {a!r}")


def emulate(ea, *args, max_steps=2_000_000, follow_calls=True):
    """Ejecuta la función en el emulador ARM64.

    Argumentos (x0..x7): enteros, ``bytes`` (se copian a memoria y se pasa el puntero),
    texto (C-string), ``"buf:256"`` (búfer a cero). Devuelve un dict con ``x0``,
    ``x0_string``, ``strings`` (texto nuevo en memoria escrita), ``writes``, ``calls``,
    ``trace`` y ``stop``::

        r = reva.emulate("_xor_decrypt", "buf:64", reva.resolve("_kHiddenUrl"), 26, 0x5a)
        r["strings"]   # [['0x6000…', 'https://secret.example.com']]
    """
    return call("emulate", ea=_ea(ea), args=[_emu_arg(a) for a in args], max_steps=max_steps, follow_calls=follow_calls)


def emulate_call(site, max_steps=2_000_000):
    """Emula la llamada de la instrucción ``site`` con los argumentos reales que prepara su función."""
    return call("emulate_call", ea=_ea(site), max_steps=max_steps)


def audit():
    """Ejecuta ANALIZAR TODO y devuelve el informe como dict."""
    return call("audit")


def jump(ea):
    """Mueve la interfaz a ``ea`` (en el CLI no hace nada)."""
    return call("jump", ea=_ea(ea))


def here():
    """Dirección seleccionada en la interfaz (en el CLI, el entry point)."""
    return call("here")


def help():  # noqa: A001
    print(__doc__)
    print("Funciones:", ", ".join(n for n in __all__ if n[0].islower()))
