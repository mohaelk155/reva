"""Compatibilidad con ``ida_ua`` (decodificación básica)."""
import reva as _r
from idc import print_insn_mnem, print_operand  # noqa: F401


class op_t:
    def __init__(self, text, value):
        self.text, self.value, self.addr = text, value, value
        self.type = 0 if not text else 1


class insn_t:
    def __init__(self):
        self.ea, self.size, self.itype, self.ops = 0, 0, 0, []
        self.mnem = ""

    @property
    def Op1(self):
        return self.ops[0] if len(self.ops) > 0 else op_t("", 0)

    @property
    def Op2(self):
        return self.ops[1] if len(self.ops) > 1 else op_t("", 0)

    def get_canon_mnem(self):
        return self.mnem


def decode_insn(insn, ea):
    i = _r.insn(ea)
    if not i:
        return 0
    import idc
    insn.ea, insn.size, insn.mnem = i.ea, i.size, i.mnem
    insn.ops = [op_t(t, idc.get_operand_value(ea, n)) for n, t in enumerate(i.ops)]
    return i.size


def can_decode(ea):
    return _r.insn(ea) is not None
