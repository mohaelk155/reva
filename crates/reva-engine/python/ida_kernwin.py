"""Compatibilidad con ``ida_kernwin`` (sin diálogos: devuelven el valor por defecto)."""
from idc import get_screen_ea, here, jumpto, msg, warning  # noqa: F401

ASKBTN_YES, ASKBTN_NO, ASKBTN_CANCEL = 1, 0, -1


def ask_yn(default, fmt, *a):
    return default


def ask_str(default, hist, prompt):
    return default


def ask_addr(default, prompt):
    return default


def info(fmt, *a):
    print(fmt % a if a else fmt)


def refresh_idaview_anyway():
    pass
