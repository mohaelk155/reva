# Script estilo IDAPython "de toda la vida": funciona igual en IDA y en Reva.
import idaapi
import idautils
import idc

print("Fichero:", idc.get_root_filename(), "· base", hex(idaapi.get_imagebase()))
n = 0
for ea in idautils.Functions():
    name = idc.get_func_name(ea)
    end = idc.get_func_attr(ea, idc.FUNCATTR_END)
    callers = list(idautils.CodeRefsTo(ea, 0))
    if callers:
        print(f"{ea:#x} {name:<45} {end - ea:5d} B  {len(callers)} llamantes")
    n += 1
print("total funciones:", n)

for s in idautils.Strings():
    if "http" in str(s):
        users = [idc.get_func_name(x.frm) for x in idautils.XrefsTo(s.ea)]
        print(f"URL {s.ea:#x} {str(s)!r} usada en {users}")

ea = idc.get_name_ea_simple("_main")
f = idaapi.get_func(ea)
print("main:", f, "primera instrucción:", idc.GetDisasm(f.start_ea))
for head in list(idautils.FuncItems(ea))[:6]:
    print(f"  {head:#x}  {idc.print_insn_mnem(head):<6} {idc.print_operand(head, 0)}, {idc.print_operand(head, 1)}")
print("bytes:", idc.get_bytes(ea, 8).hex(), "dword:", hex(idc.get_wide_dword(ea)))
print("segmento:", idc.get_segm_name(ea), hex(idc.get_segm_start(ea)), "-", hex(idc.get_segm_end(ea)))
