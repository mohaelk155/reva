"""Compatibilidad con ``ida_name``."""
from idc import (SN_AUTO, SN_CHECK, SN_FORCE, SN_LOCAL, SN_NOCHECK, SN_NOLIST, SN_NON_AUTO, SN_NON_PUBLIC,  # noqa: F401
                 SN_NON_WEAK, SN_NOWARN, SN_PUBLIC, SN_WEAK, get_name, get_name_ea, set_name)
GN_VISIBLE = GN_DEMANGLED = GN_SHORT = GN_LONG = GN_LOCAL = 0


def get_ea_name(ea, gtn_flags=0):
    return get_name(ea)


def demangle_name(name, disable_mask=0):
    import reva
    return reva.demangle(name, short=bool(disable_mask))
