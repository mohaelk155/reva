"""Compatibilidad con ``ida_segment``."""
import reva as _r


class segment_t:
    def __init__(self, s):
        self.start_ea, self.end_ea, self.name, self.segment = s.start, s.end, s.name, s.segment
        self.perm = (4 if "r" in (s.perm or "") else 0) | (2 if "w" in (s.perm or "") else 0) | (1 if "x" in (s.perm or "") else 0)

    def size(self):
        return self.end_ea - self.start_ea

    def __repr__(self):
        return f"segment_t({self.segment},{self.name} {self.start_ea:#x}-{self.end_ea:#x})"


def getseg(ea):
    s = _r.segment(ea)
    return segment_t(s) if s else None


def get_segm_name(seg, flags=0):
    return seg.name if seg else ""


def get_segm_qty():
    return len(_r.segments())


def getnseg(n):
    ss = _r.segments()
    return segment_t(ss[n]) if 0 <= n < len(ss) else None


def get_segm_by_name(name):
    for s in _r.segments():
        if s.name == name or f"{s.segment},{s.name}" == name:
            return segment_t(s)
    return None


def get_first_seg():
    return getnseg(0)


def get_next_seg(ea):
    for s in _r.segments():
        if s.start > ea:
            return segment_t(s)
    return None
