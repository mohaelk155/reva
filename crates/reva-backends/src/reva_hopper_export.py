# Exporta el análisis de Hopper a JSON para Reva.
# Hopper no pasa argumentos a los scripts: se leen de REVA_HOPPER_ARGS (JSON).
import json
import os

def main():
    cfg = json.loads(os.environ.get("REVA_HOPPER_ARGS", "{}"))
    out = cfg.get("out", "reva_hopper.json")
    target = cfg.get("target", "-")
    max_decomp = int(cfg.get("max_decomp", 1))
    max_funcs = int(cfg.get("max_funcs", 20000))
    max_strings = int(cfg.get("max_strings", 5000))
    doc = Document.getCurrentDocument()
    try:
        doc.waitForBackgroundProcessToEnd()
    except Exception:
        pass
    res = {"program": {"name": doc.getDocumentName(), "entry": hex(doc.getEntryPoint()) if hasattr(doc, "getEntryPoint") else None}}
    mem, funcs, strs, procs = [], [], [], []
    total = 0
    for i in range(doc.getSegmentCount()):
        seg = doc.getSegment(i)
        mem.append({"name": seg.getName(), "start": hex(seg.getStartingAddress()), "size": seg.getLength()})
        for j in range(seg.getProcedureCount()):
            p = seg.getProcedureAtIndex(j)
            ea = p.getEntryPoint()
            total += 1
            procs.append((ea, p))
            if len(funcs) < max_funcs:
                funcs.append({"name": doc.getNameAtAddress(ea) or ("sub_%x" % ea), "entry": hex(ea), "size": p.getHeapSize() if hasattr(p, "getHeapSize") else None})
        try:
            for k in range(seg.getStringCount()):
                if len(strs) >= max_strings:
                    break
                strs.append({"address": hex(seg.getStringAddressAtIndex(k)), "value": seg.getStringAtIndex(k)[:400]})
        except Exception:
            pass
    res["memory"], res["functions"], res["function_count"], res["strings"] = mem, funcs, total, strs
    targets = []
    if target == "*":
        targets = procs[:max_decomp]
    elif target not in ("-", ""):
        for ea, p in procs:
            n = doc.getNameAtAddress(ea) or ""
            if (target.lower().startswith("0x") and int(target, 16) == ea) or n == target or n.endswith(target):
                targets = [(ea, p)]
                break
        if not targets:
            res["target_error"] = "no existe la función " + target
    dec = []
    for ea, p in targets:
        d = {"name": doc.getNameAtAddress(ea), "entry": hex(ea)}
        try:
            c = p.decompile()
            if c:
                d["c"] = c
            else:
                d["error"] = "Hopper no pudo descompilar"
        except Exception as e:
            d["error"] = str(e)
        try:
            d["callers"] = [{"from": hex(r.fromAddress()) if hasattr(r, "fromAddress") else str(r)} for r in p.getAllCallers()][:500]
            d["callees"] = [doc.getNameAtAddress(c.toAddress()) if hasattr(c, "toAddress") else str(c) for c in p.getAllCallees()][:500]
        except Exception:
            pass
        dec.append(d)
    res["decompiled"] = dec
    with open(out, "w") as fh:
        json.dump(res, fh)
    print("REVA_EXPORT_OK " + out)

try:
    main()
finally:
    try:
        Document.getCurrentDocument().closeDocument()
    except Exception:
        pass
    os._exit(0)
