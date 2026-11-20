"""Compatibilidad con ``ida_entry``."""
import reva as _r


def get_entry_qty():
    return len(_r.entries())


def get_entry_ordinal(i):
    return _r.entries()[i]["ordinal"]


def get_entry(ordinal):
    for e in _r.entries():
        if e["ordinal"] == ordinal:
            return e["ea"]
    return _r.BADADDR


def get_entry_name(ordinal):
    for e in _r.entries():
        if e["ordinal"] == ordinal:
            return e["name"]
    return ""
