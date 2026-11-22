# Exporta el análisis de IDA (idat headless) a JSON para Reva.
# Uso: idat -A -S"reva_ida_export.py <salida.json> <objetivo|*|-> <max_decomp> <max_funcs> <max_strings>" <fichero>
import json
import idc
import idaapi
import idautils
import ida_funcs
import ida_nalt
import ida_segment
import ida_auto

def main():
    import os
    cfg = json.loads(os.environ.get("REVA_EXPORT_ARGS", "{}"))
    argv = idc.ARGV[1:] if len(idc.ARGV) > 1 else []
    out = cfg.get("out") or (argv[0] if len(argv) > 0 else "reva_ida.json")
    target = cfg.get("target") or (argv[1] if len(argv) > 1 else "-")
    max_decomp = int(cfg.get("max_decomp", argv[2] if len(argv) > 2 else 1))
    max_funcs = int(cfg.get("max_funcs", argv[3] if len(argv) > 3 else 20000))
    max_strings = int(cfg.get("max_strings", argv[4] if len(argv) > 4 else 5000))
    ida_auto.auto_wait()
    info = idaapi.get_inf_structure() if hasattr(idaapi, "get_inf_structure") else None
    res = {"program": {
        "name": ida_nalt.get_root_filename(),
        "processor": idaapi.get_idp_name(),
        "image_base": hex(idaapi.get_imagebase()),
        "sha256": (ida_nalt.retrieve_input_file_sha256() or b"").hex(),
        "bits": 64 if (idaapi.inf_is_64bit() if hasattr(idaapi, "inf_is_64bit") else (info and info.is_64bit())) else 32,
        "ida_version": idaapi.get_kernel_version(),
    }}
    segs = []
    for s in idautils.Segments():
        seg = ida_segment.getseg(s)
        perm = seg.perm if seg else 0
        segs.append({"name": idc.get_segm_name(s), "start": hex(s), "end": hex(idc.get_segm_end(s)),
                     "perms": ("r" if perm & 4 else "-") + ("w" if perm & 2 else "-") + ("x" if perm & 1 else "-")})
    res["memory"] = segs
    funcs = []
    total = 0
    for ea in idautils.Functions():
        total += 1
        if len(funcs) >= max_funcs:
            continue
        f = ida_funcs.get_func(ea)
        funcs.append({"name": ida_funcs.get_func_name(ea), "entry": hex(ea), "size": (f.end_ea - f.start_ea) if f else 0,
                      "signature": idc.get_type(ea), "thunk": bool(f and (f.flags & ida_funcs.FUNC_THUNK)),
                      "library": bool(f and (f.flags & ida_funcs.FUNC_LIB))})
    res["functions"] = funcs
    res["function_count"] = total
    imports = []
    for i in range(ida_nalt.get_import_module_qty()):
        lib = ida_nalt.get_import_module_name(i) or ""
        def cb(ea, name, ordinal, lib=lib):
            imports.append({"address": hex(ea), "name": name or ("#%d" % ordinal), "library": lib})
            return len(imports) < 20000
        ida_nalt.enum_import_names(i, cb)
    res["imports"] = imports
    res["exports"] = [{"address": hex(ea), "name": name, "ordinal": ordn} for (_, ordn, ea, name) in list(idautils.Entries())[:20000]]
    strs = []
    for s in idautils.Strings():
        if len(strs) >= max_strings:
            break
        strs.append({"address": hex(s.ea), "value": str(s)[:400]})
    res["strings"] = strs
    targets = []
    if target == "*":
        for ea in idautils.Functions():
            f = ida_funcs.get_func(ea)
            if f and not (f.flags & (ida_funcs.FUNC_THUNK | ida_funcs.FUNC_LIB)):
                targets.append(ea)
            if len(targets) >= max_decomp:
                break
    elif target not in ("-", ""):
        ea = idc.BADADDR
        if target.lower().startswith("0x"):
            f = ida_funcs.get_func(int(target, 16))
            ea = f.start_ea if f else idc.BADADDR
        if ea == idc.BADADDR:
            ea = idc.get_name_ea_simple(target)
        if ea == idc.BADADDR:
            for x in idautils.Functions():
                n = ida_funcs.get_func_name(x)
                if n.lower() == target.lower() or n.endswith(target):
                    ea = x
                    break
        if ea != idc.BADADDR:
            targets.append(ea)
        else:
            res["target_error"] = "no existe la función " + target
    dec = []
    hexrays = False
    try:
        import ida_hexrays
        hexrays = ida_hexrays.init_hexrays_plugin()
    except Exception:
        hexrays = False
    for ea in targets:
        d = {"name": ida_funcs.get_func_name(ea), "entry": hex(ea)}
        if hexrays:
            try:
                d["c"] = str(ida_hexrays.decompile(ea))
            except Exception as e:
                d["error"] = str(e)
        else:
            d["error"] = "Hex-Rays no disponible en esta licencia"
            lines = []
            f = ida_funcs.get_func(ea)
            if f:
                for h in idautils.Heads(f.start_ea, f.end_ea):
                    lines.append("%x  %s" % (h, idc.generate_disasm_line(h, 0)))
                    if len(lines) > 4000:
                        break
            d["disassembly"] = "\n".join(lines)
        d["callers"] = [{"from": hex(x.frm), "function": ida_funcs.get_func_name(x.frm)} for x in idautils.XrefsTo(ea) if x.iscode][:500]
        callees = set()
        f = ida_funcs.get_func(ea)
        if f:
            for h in idautils.Heads(f.start_ea, f.end_ea):
                for x in idautils.XrefsFrom(h):
                    if x.iscode and ida_funcs.get_func(x.to) and ida_funcs.get_func(x.to).start_ea == x.to and x.to != ea:
                        callees.add(ida_funcs.get_func_name(x.to))
        d["callees"] = sorted(callees)
        dec.append(d)
    res["decompiled"] = dec
    with open(out, "w", encoding="utf-8") as fh:
        json.dump(res, fh)
    print("REVA_EXPORT_OK " + out)

try:
    main()
finally:
    idc.qexit(0)
