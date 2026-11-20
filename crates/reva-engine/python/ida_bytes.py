"""Compatibilidad con ``ida_bytes``."""
import idc as _idc
import reva as _r
from idc import FF_CODE, FF_DATA, FF_TAIL, FF_UNK, MS_CLS, get_full_flags, get_strlit_contents, is_code, is_data  # noqa: F401

get_byte = _idc.get_wide_byte
get_word = _idc.get_wide_word
get_dword = _idc.get_wide_dword
get_qword = _idc.get_qword
get_flags = get_full_flags


def get_bytes(ea, size, gmb_flags=0):
    return _r.read(ea, size)


def is_unknown(flags):
    return flags & MS_CLS == FF_UNK


def is_loaded(ea):
    return _r.read(ea, 1) is not None


def find_bytes(bs, range_start, range_end=None, mask=None, flags=0, radix=16):
    """IDA 9: ``bs`` puede ser bytes o texto ("de ad ? be")."""
    if isinstance(bs, (bytes, bytearray)):
        pat = " ".join(f"{b:02x}" for b in bs)
    else:
        pat = _idc._normalize_pattern(bs)
    for hit in _r.find_bytes(pat, limit=100000):
        if hit >= range_start and (range_end is None or hit < range_end):
            return hit
    return _r.BADADDR


def get_cmt(ea, rptble=False):
    return _r.comment(ea)


def set_cmt(ea, cmt, rptble=False):
    return bool(_r.set_comment(ea, cmt))
