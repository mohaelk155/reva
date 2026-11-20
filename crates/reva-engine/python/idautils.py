"""Compatibilidad con ``idautils`` de IDAPython."""
import ida_xref as _x
import reva as _r

_FLOW = {"call": _x.fl_CN, "tailcall": _x.fl_JN, "jump": _x.fl_JN, "cjump": _x.fl_JN, "switch": _x.fl_JN, "msgsend": _x.fl_CN,
         "read": _x.dr_R, "write": _x.dr_W, "offset": _x.dr_O, "dataptr": _x.dr_O}


class _Xref:
    def __init__(self, x):
        self.frm, self.to, self.iscode = x.frm, x.to, x.code
        self.type = _FLOW.get(x.type, 0)
        self.user = 0
        self.kind = x.type

    def __repr__(self):
        return f"xref(frm={self.frm:#x}, to={self.to:#x}, type={self.kind})"


def Functions(start=None, end=None):
    for f in _r.functions():
        if (start is None or f.start >= start) and (end is None or f.start < end):
            yield f.start


def FuncItems(ea):
    f = _r.function(ea)
    if not f:
        return
    d = f.detail()
    for b in sorted(d["blocks"], key=lambda b: b["start"]):
        yield from range(b["start"], b["end"], 4)


def Chunks(ea):
    f = _r.function(ea)
    if f:
        yield (f.start, f.end)


def Heads(start=None, end=None):
    i = _r.info()
    start = i["min_ea"] if start is None else start
    end = i["max_ea"] if end is None else end
    yield from _r.call("heads", start=start, end=end)


def XrefsTo(ea, flags=0):
    for x in _r.xrefs_to(ea):
        yield _Xref(x)


def XrefsFrom(ea, flags=0):
    for x in _r.xrefs_from(ea):
        yield _Xref(x)


def CodeRefsTo(ea, flow=1):
    return sorted({x.frm for x in _r.xrefs_to(ea) if x.code})


def CodeRefsFrom(ea, flow=1):
    out = {x.to for x in _r.xrefs_from(ea) if x.code}
    if flow:
        i = _r.insn(ea)
        if i and i.mnem not in ("b", "br", "ret", "retaa", "retab", "braa", "brab", "udf"):
            out.add(ea + 4)
    return sorted(out)


def DataRefsTo(ea):
    return sorted({x.frm for x in _r.xrefs_to(ea) if not x.code})


def DataRefsFrom(ea):
    return sorted({x.to for x in _r.xrefs_from(ea) if not x.code})


class Strings:
    """Iterable de strings con ``.ea``, ``.length``, ``.strtype`` y ``str(s)``."""

    class StringItem:
        def __init__(self, s):
            self.ea, self.length, self.strtype, self._s = s.ea, s.length, 0, s.value
            self.category, self.kind = s.category, s.kind

        def __str__(self):
            return self._s

        def __repr__(self):
            return f"{self.ea:#x}: {self._s!r}"

    def __init__(self, default_setup=True):
        self._items = [Strings.StringItem(s) for s in _r.strings()]

    def setup(self, *a, **k):
        pass

    def refresh(self):
        self.__init__()

    def __iter__(self):
        return iter(self._items)

    def __len__(self):
        return len(self._items)

    def __getitem__(self, i):
        return self._items[i]


def Segments():
    for s in _r.segments():
        yield s.start


def Names():
    for ea, n in _r.names():
        yield (ea, n)


def Entries():
    for i, e in enumerate(_r.entries()):
        yield (i, e["ordinal"], e["ea"], e["name"])


def Modules():
    return iter(())


def ProcessUiActions(*a, **k):
    return False
