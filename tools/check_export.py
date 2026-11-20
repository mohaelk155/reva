#!/usr/bin/env python3
"""Valida exportaciones de Reva:
  * Markdown: todo enlace interno (#f-…) apunta a un ancla existente.
  * HTML: etiquetas equilibradas, ids únicos y todo href="#…" resuelve.
  * JSON: parsea; cada raíz está en `functions`; cada línea cae en su función.
Uso: tools/check_export.py fichero [fichero...]
"""
import html.parser, json, re, sys

VOID = {"meta", "br", "input", "img", "hr", "link"}

class Checker(html.parser.HTMLParser):
    def __init__(self):
        super().__init__()
        self.stack, self.ids, self.hrefs, self.errors = [], [], [], []
    def handle_starttag(self, tag, attrs):
        a = dict(attrs)
        if "id" in a: self.ids.append(a["id"])
        if tag == "a" and a.get("href", "").startswith("#"): self.hrefs.append(a["href"][1:])
        if tag not in VOID: self.stack.append(tag)
    def handle_endtag(self, tag):
        if tag in VOID: return
        if not self.stack or self.stack[-1] != tag:
            self.errors.append(f"cierre </{tag}> inesperado (abierto: {self.stack[-1] if self.stack else None})")
        else:
            self.stack.pop()

def check_md(text):
    anchors = set(re.findall(r'<a id="([^"]+)"></a>', text))
    links = re.findall(r"\]\(#([^)]+)\)", text)
    bad = [l for l in links if l not in anchors]
    return len(links), [f"enlace roto #{b}" for b in bad[:10]]

def check_html(text):
    c = Checker(); c.feed(text); c.close()
    errs = list(c.errors)
    if c.stack: errs.append(f"sin cerrar: {c.stack}")
    dup = {i for i in c.ids if c.ids.count(i) > 1}
    if dup: errs.append(f"ids duplicados: {sorted(dup)[:5]}")
    ids = set(c.ids)
    errs += [f"href roto #{h}" for h in c.hrefs if h not in ids][:10]
    return len(c.hrefs), errs

def check_json(text):
    d = json.loads(text)
    errs = []
    addrs = {f["address"] for f in d["functions"]}
    for r in d["roots"]:
        if r not in addrs: errs.append(f"raíz {r:#x} ausente")
    for f in d["functions"]:
        for l in f["lines"]:
            if l.get("mnemonic") and not (f["address"] <= l["addr"] < f["end"]):
                errs.append(f"línea {l['addr']:#x} fuera de {f['name']}")
    return len(d["functions"]), errs

bad = 0
for p in sys.argv[1:]:
    t = open(p, encoding="utf-8").read()
    kind = p.rsplit(".", 1)[-1]
    n, errs = {"md": check_md, "html": check_html, "json": check_json}.get(kind, lambda _: (0, []))(t)
    print(f"[{'OK ' if not errs else 'ERR'}] {p}: {n} {'enlaces' if kind != 'json' else 'funciones'} verificados")
    for e in errs: print("   ", e)
    bad += bool(errs)
sys.exit(1 if bad else 0)
