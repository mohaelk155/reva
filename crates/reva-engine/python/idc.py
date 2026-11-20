"""Compatibilidad con ``idc`` de IDAPython (API 7.x/8.x/9.x más nombres antiguos habituales)."""
import re as _re

import reva as _r

BADADDR = _r.BADADDR
BADSEL = BADADDR
SN_CHECK = SN_NOCHECK = SN_PUBLIC = SN_NON_PUBLIC = SN_WEAK = SN_NON_WEAK = SN_AUTO = SN_NON_AUTO = SN_NOLIST = SN_NOWARN = SN_LOCAL = SN_FORCE = 0
FUNCATTR_START, FUNCATTR_END, FUNCATTR_FLAGS, FUNCATTR_FRAME = 0, 4, 8, 16
INF_MIN_EA, INF_MAX_EA = 19, 20
FF_UNK, FF_TAIL, FF_DATA, FF_CODE, MS_CLS = 0, 0x200, 0x400, 0x600, 0x600
FF_REF = 0x1000
GENDSM_FORCE_CODE = 1
SEARCH_DOWN, SEARCH_UP, SEARCH_NEXT, SEARCH_CASE = 1, 0, 2, 4
ARGV = []


def _ea(x):
    return _r._ea(x)


def _fn(ea):
    try:
        return _r.function(ea)
    except _r.RevaError:
        return None


# --- navegación / interfaz -------------------------------------------------
def here():
    return _r.here()


get_screen_ea = ScreenEA = here


def jumpto(ea, *_a):
    _r.jump(ea)
    return True


Jump = jumpto


def msg(fmt, *args):
    print(fmt % args if args else fmt, end="")


Message = msg


def warning(fmt, *args):
    print("AVISO:", fmt % args if args else fmt)


def auto_wait():
    return True


Wait = auto_wait


def qexit(code=0):
    raise SystemExit(code)


def get_input_file_path():
    return _r.info()["path"]


def get_root_filename():
    return _r.info()["file"]


GetInputFile = get_root_filename
GetInputFilePath = get_input_file_path


def get_inf_attr(attr):
    i = _r.info()
    return {INF_MIN_EA: i["min_ea"], INF_MAX_EA: i["max_ea"]}.get(attr, 0)


def get_imagebase():
    return _r.info()["min_ea"]


# --- nombres -----------------------------------------------------------------
def get_name(ea, flags=0):
    return _r.name(ea) or ""


Name = get_name


def get_func_name(ea):
    f = _fn(ea)
    return f.name if f else ""


GetFunctionName = get_func_name


def set_name(ea, name, flags=0):
    try:
        return bool(_r.set_name(ea, name))
    except _r.RevaError as e:
        print("set_name:", e)
        return False


MakeName = MakeNameEx = set_name


def get_name_ea_simple(name):
    r = _r.resolve(name)
    return BADADDR if r is None else r


LocByName = get_name_ea_simple


def get_name_ea(_from, name):
    return get_name_ea_simple(name)


# --- funciones -----------------------------------------------------------------
def get_func_attr(ea, attr):
    f = _fn(ea)
    if not f:
        return BADADDR
    return {FUNCATTR_START: f.start, FUNCATTR_END: f.end}.get(attr, 0)


GetFunctionAttr = get_func_attr


def get_next_func(ea):
    for f in _r.functions():
        if f.start > ea:
            return f.start
    return BADADDR


NextFunction = get_next_func


def get_prev_func(ea):
    prev = BADADDR
    for f in _r.functions():
        if f.start >= ea:
            break
        prev = f.start
    return prev


PrevFunction = get_prev_func


def get_fchunk_attr(ea, attr):
    return get_func_attr(ea, attr)


# --- bytes ---------------------------------------------------------------------
def get_wide_byte(ea):
    v = _r.u8(ea)
    return 0xFF if v is None else v


def get_wide_word(ea):
    v = _r.u16(ea)
    return 0xFFFF if v is None else v


def get_wide_dword(ea):
    v = _r.u32(ea)
    return 0xFFFFFFFF if v is None else v


def get_qword(ea):
    v = _r.u64(ea)
    return 0xFFFFFFFFFFFFFFFF if v is None else v


Byte, Word, Dword, Qword = get_wide_byte, get_wide_word, get_wide_dword, get_qword
get_db_byte = get_wide_byte


def get_bytes(ea, size, use_dbg=False):
    return _r.read(ea, size)


GetManyBytes = get_bytes


def get_strlit_contents(ea, length=-1, strtype=0):
    if length is not None and length >= 0:
        b = _r.read(ea, length)
        return b.split(b"\0")[0] if b else None
    s = _r.string_at(ea)
    return s.encode("utf-8") if s is not None else None


GetString = get_strlit_contents


def get_full_flags(ea):
    seg = _r.segment(ea)
    if not seg:
        return 0
    f = FF_CODE if seg.code else FF_DATA
    if _r.xrefs_to(ea):
        f |= FF_REF
    return f


GetFlags = get_full_flags


def is_code(flags):
    return flags & MS_CLS == FF_CODE


def is_data(flags):
    return flags & MS_CLS == FF_DATA


isCode, isData = is_code, is_data


def find_binary(ea, flag, pattern, radix=16):
    """Busca un patrón ("de ad ? be") desde ``ea`` hacia abajo (o hacia arriba sin SEARCH_DOWN)."""
    hits = _r.find_bytes(_normalize_pattern(pattern), limit=100000)
    if flag & SEARCH_DOWN:
        lo = ea + 1 if flag & SEARCH_NEXT else ea
        return next((h for h in hits if h >= lo), BADADDR)
    before = [h for h in hits if h < ea]
    return before[-1] if before else BADADDR


FindBinary = find_binary


def _normalize_pattern(p):
    toks = p.replace(",", " ").split()
    return " ".join("??" if t in ("?", "??") else t.lower().removeprefix("0x").zfill(2) for t in toks)


# --- instrucciones -------------------------------------------------------------
def print_insn_mnem(ea):
    i = _r.insn(ea)
    return i.mnem if i else ""


GetMnem = print_insn_mnem


def print_operand(ea, n):
    i = _r.insn(ea)
    return i.ops[n] if i and 0 <= n < len(i.ops) else ""


GetOpnd = print_operand


def get_operand_value(ea, n):
    i = _r.insn(ea)
    if not i or not 0 <= n < len(i.ops):
        return -1
    op = i.ops[n]
    if i.target is not None and n == len(i.ops) - 1 and not op.startswith(("x", "w", "#", "[")):
        return i.target
    m = _re.search(r"#?(-?0x[0-9a-fA-F]+|-?\d+)", op)
    if not m:
        return -1
    return int(m.group(1), 0)


GetOperandValue = get_operand_value


def generate_disasm_line(ea, flags=0):
    i = _r.insn(ea)
    return i.text if i else ""


GetDisasm = generate_disasm_line


def next_head(ea, maxea=BADADDR):
    seg = _r.segment(ea)
    if seg and seg.code:
        n = (ea & ~3) + 4
        return n if n < maxea and n < seg.end else _next_seg_head(seg.end, maxea)
    for s in _r.strings():
        if ea < s.ea < maxea:
            return s.ea
    return BADADDR


def _next_seg_head(ea, maxea):
    for s in _r.segments():
        if s.start >= ea and s.code and s.start < maxea:
            return s.start
    return BADADDR


NextHead = next_head


def prev_head(ea, minea=0):
    seg = _r.segment(ea)
    if seg and seg.code and (ea & ~3) - 4 >= max(minea, seg.start):
        return (ea & ~3) - 4
    return BADADDR


PrevHead = prev_head


def next_addr(ea):
    return ea + 1


def prev_addr(ea):
    return ea - 1


# --- comentarios ---------------------------------------------------------------
def set_cmt(ea, comment, rptble=0):
    return bool(_r.set_comment(ea, comment))


MakeComm = set_cmt


def get_cmt(ea, rptble=0):
    return _r.comment(ea)


Comment = get_cmt


# --- segmentos -----------------------------------------------------------------
def get_segm_name(ea):
    s = _r.segment(ea)
    return s.name if s else ""


SegName = get_segm_name


def get_segm_start(ea):
    s = _r.segment(ea)
    return s.start if s else BADADDR


SegStart = get_segm_start


def get_segm_end(ea):
    s = _r.segment(ea)
    return s.end if s else BADADDR


SegEnd = get_segm_end


def get_first_seg():
    segs = _r.segments()
    return segs[0].start if segs else BADADDR


FirstSeg = get_first_seg


def get_next_seg(ea):
    for s in _r.segments():
        if s.start > ea:
            return s.start
    return BADADDR


NextSeg = get_next_seg


def get_segm_by_sel(sel):
    return sel


def demangle_name(name, disable_mask=0):
    """Nombre desenmarañado (Swift/C++/MSVC/Rust) o ``None``."""
    return _r.demangle(name, short=bool(disable_mask))
