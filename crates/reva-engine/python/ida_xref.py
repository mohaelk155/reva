"""Constantes de ``ida_xref``."""
fl_U, fl_CF, fl_CN, fl_JF, fl_JN, fl_USobsolete, fl_F = 0, 16, 17, 18, 19, 20, 21
dr_U, dr_O, dr_W, dr_R, dr_T, dr_I, dr_S = 0, 1, 2, 3, 4, 5, 6
XREF_USER, XREF_TAIL, XREF_BASE, XREF_MASK, XREF_PASTEND = 32, 64, 128, 31, 256
XREF_ALL, XREF_FAR, XREF_DATA, XREF_FLOW, XREF_NOFLOW, XREF_CODE = 0, 1, 2, 0, 1, 4


def get_first_cref_to(ea):
    import idautils
    r = idautils.CodeRefsTo(ea, 0)
    return r[0] if r else 0xFFFFFFFFFFFFFFFF


def get_first_dref_to(ea):
    import idautils
    r = idautils.DataRefsTo(ea)
    return r[0] if r else 0xFFFFFFFFFFFFFFFF
