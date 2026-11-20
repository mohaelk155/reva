#!/usr/bin/env python3
"""Verificación cruzada de Reva contra las herramientas de LLVM.

Compara, para cada fichero:
  1. Cada fixup (ubicación, tipo, destino/símbolo) contra `llvm-objdump --dyld-info`
     (chained) o `--bind --lazy-bind --weak-bind` (opcodes clásicos).
  2. Cada IMP de método ObjC contra la dirección del símbolo `-[Clase sel]`
     que da `llvm-nm` (solo en binarios no stripped).

Uso:  tools/crosscheck.py <reva> <fichero> [<fichero>...]
Sale con código 1 si hay cualquier discrepancia.
"""
import json
import re
import shutil
import subprocess
import sys

OBJDUMP = shutil.which("llvm-objdump-20") or shutil.which("llvm-objdump")
NM = shutil.which("llvm-nm-20") or shutil.which("llvm-nm")


def run(*args):
    return subprocess.run(args, capture_output=True, text=True, check=True).stdout


def llvm_fixups(path):
    """{location: ('rebase', target) | ('bind', symbol)}"""
    out = {}
    text = run(OBJDUMP, "--macho", "--dyld-info", path)
    for line in text.splitlines():
        m = re.match(r"\s*\S+\s+\S+\s+0x([0-9A-Fa-f]+)\s+0x[0-9A-Fa-f]+\s+(rebase|bind)\s+(.*)$", line)
        if not m:
            continue
        loc, kind, rest = int(m.group(1), 16), m.group(2), m.group(3).split()
        out[loc] = ("rebase", int(rest[-1], 16)) if kind == "rebase" else ("bind", rest[-1])
    if out:
        return out, "chained"
    text = run(OBJDUMP, "--macho", "--bind", "--lazy-bind", "--weak-bind", path)
    for line in text.splitlines():
        m = re.match(r"\s*\S+\s+\S+\s+0x([0-9A-Fa-f]+)\s+.*\s(\S+)\s*$", line)
        if m and not line.lstrip().startswith("segment"):
            out[int(m.group(1), 16)] = ("bind", m.group(2))
    return out, "opcodes"


def reva_fixups(reva, path):
    rows = json.loads(run(reva, "fixups", path, "--json"))
    out = {}
    for r in rows:
        loc = int(r["location"], 16)
        if r["kind"] == "rebase":
            out[loc] = ("rebase", int(r["target"].split()[0], 16))
        else:
            out[loc] = ("bind", r["target"].split()[0])
    return out


def check_fixups(reva, path):
    ref, style = llvm_fixups(path)
    got = reva_fixups(reva, path)
    errors = []
    for loc, v in sorted(ref.items()):
        if loc not in got:
            errors.append(f"  falta fixup @ {loc:#x}: llvm={v}")
        elif got[loc] != v:
            errors.append(f"  difiere @ {loc:#x}: llvm={v} reva={got[loc]}")
    for loc in sorted(set(got) - set(ref)):
        errors.append(f"  fixup extra @ {loc:#x}: reva={got[loc]}")
    return len(ref), style, errors


def check_imps(reva, path):
    syms = {}
    for line in run(NM, path).splitlines():
        m = re.match(r"([0-9a-f]+)\s+\w\s+([-+]\[.+\])$", line)
        if m:
            syms[m.group(2)] = int(m.group(1), 16)
    info = json.loads(run(reva, "classes", path, "--json"))
    errors, n = [], 0
    def chk(label, imp):
        nonlocal n
        n += 1
        if label not in syms:
            errors.append(f"  {label}: no hay símbolo en llvm-nm")
        elif imp != syms[label]:
            errors.append(f"  {label}: reva={imp:#x} llvm-nm={syms[label]:#x}")
    for c in info["classes"]:
        for kind, key in (("-", "instance_methods"), ("+", "class_methods")):
            for m in c[key]:
                chk(f"{kind}[{c['name']} {m['name']}]", m["imp"] or 0)
    for c in info["categories"]:
        for kind, key in (("-", "instance_methods"), ("+", "class_methods")):
            for m in c[key]:
                chk(f"{kind}[{c['class_name']}({c['name']}) {m['name']}]", m["imp"] or 0)
    missing = set(syms) - {e.split(":")[0].strip() for e in errors}
    return n, len(syms), errors


def main():
    if len(sys.argv) < 3:
        print(__doc__)
        return 2
    reva, files = sys.argv[1], sys.argv[2:]
    bad = 0
    for f in files:
        nfix, style, e1 = check_fixups(reva, f)
        nimp, nsym, e2 = check_imps(reva, f)
        ok = not e1 and not e2 and nimp == nsym
        status = "OK " if ok else "ERR"
        print(f"[{status}] {f}: {nfix} fixups ({style}) · {nimp}/{nsym} IMPs ObjC verificados")
        for e in (e1 + e2)[:30]:
            print(e)
        if nimp != nsym:
            print(f"  métodos ObjC en llvm-nm: {nsym}, encontrados por reva: {nimp}")
        bad += 0 if ok else 1
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
