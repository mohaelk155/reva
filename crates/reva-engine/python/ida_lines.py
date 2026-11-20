"""Compatibilidad con ``ida_lines``."""
from idc import generate_disasm_line  # noqa: F401


def tag_remove(s):
    return s
