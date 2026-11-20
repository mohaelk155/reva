# API nativa de Reva: clases ObjC, accesos y el informe de ANALIZAR TODO.
import reva

for c in reva.classes():
    print(f"{c['name']}{'(' + c['category'] + ')' if c['category'] else ''} : {c['superclass']}")
    for m in c["methods"]:
        callers = len(reva.xrefs_to(m["imp"])) if m["imp"] else 0
        print(f"   {m['kind']}{m['name']:<50} imp={m['imp'] and hex(m['imp'])}  xrefs={callers}")

r = reva.audit()
print(f"\nDificultad: {r['score']['value']}/10")
for st in r["stages"]:
    for f in st["findings"]:
        if f["severity"] == "high":
            print(f"[{st['number']:2}] {f['title']}  @ {f.get('address')}")
