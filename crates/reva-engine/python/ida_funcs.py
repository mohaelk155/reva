"""Compatibilidad con ``ida_funcs``."""
import reva as _r


class func_t:
    def __init__(self, f):
        self.start_ea, self.end_ea, self.name = f.start, f.end, f.name
        self.flags = 0

    def size(self):
        return self.end_ea - self.start_ea

    def __contains__(self, ea):
        return self.start_ea <= ea < self.end_ea

    def __repr__(self):
        return f"func_t({self.start_ea:#x}-{self.end_ea:#x} {self.name})"


def get_func(ea):
    try:
        f = _r.function(ea)
    except _r.RevaError:
        return None
    return func_t(f) if f else None


def get_func_name(ea):
    f = get_func(ea)
    return f.name if f else ""


def get_func_qty():
    return len(_r.functions())


def getn_func(n):
    fs = _r.functions()
    return func_t(fs[n]) if 0 <= n < len(fs) else None


def get_next_func(ea):
    for f in _r.functions():
        if f.start > ea:
            return func_t(f)
    return None


def get_prev_func(ea):
    prev = None
    for f in _r.functions():
        if f.start >= ea:
            break
        prev = f
    return func_t(prev) if prev else None


def get_fchunk(ea):
    return get_func(ea)


def set_func_cmt(f, cmt, repeatable=False):
    ea = f.start_ea if hasattr(f, "start_ea") else int(f)
    return bool(_r.set_comment(ea, cmt))


def get_func_cmt(f, repeatable=False):
    ea = f.start_ea if hasattr(f, "start_ea") else int(f)
    return _r.comment(ea)
