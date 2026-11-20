#!/usr/bin/env python3
"""Verificación cruzada del análisis de código de Reva contra llvm-objdump.

Para cada instrucción del desensamblado de llvm-objdump con anotación:
  * `; symbol stub for: _x`   → Reva debe nombrar el destino igual (`_x`).
  * `; literal pool for: "s"` → Reva debe comentar la misma string.
  * `; Objc selector ref: s`  → Reva debe comentar el mismo selector.
Además comprueba que toda instrucción que llvm-objdump desensambla dentro de
un símbolo de función está cubierta por alguna función de Reva.

Uso: tools/crosscheck_code.py <reva> <binario> [...]
"""
import json, re, shutil, subprocess, sys

OBJDUMP = shutil.which("llvm-objdump-20") or shutil.which("llvm-objdump")

def run(*a):
    return subprocess.run(a, capture_output=True, text=True, check=True).stdout

def objdump(path):
    out = {}
    for line in run(OBJDUMP, "-d", "--macho", "--no-show-raw-insn", path).splitlines():
        m = re.match(r"\s*([0-9a-f]+):\s+(\S+)\s+(.*?)(?:\s*;\s*(.*))?$", line)
        if m:
            out[int(m.group(1), 16)] = (m.group(2), m.group(4) or "")
    return out

def main():
    reva, files = sys.argv[1], sys.argv[2:]
    bad = 0
    for f in files:
        ref = objdump(f)
        funcs = json.loads(run(reva, "disasm", f, "--all", "--json"))
        mine = {}
        for fn in funcs:
            for l in fn["lines"]:
                if l.get("mnemonic"):
                    mine[l["addr"]] = l
        errs, checked = [], {"stub": 0, "literal": 0, "selref": 0}
        for addr, (mn, note) in ref.items():
            if addr not in mine:
                errs.append(f"  {addr:#x} {mn}: no cubierta por ninguna función")
                continue
            l = mine[addr]
            ops, com = l.get("operands", ""), l.get("comment", "") or ""
            m = re.match(r"symbol stub for: (\S+)", note)
            if m:
                checked["stub"] += 1
                if not (ops.endswith(m.group(1)) or m.group(1) in com):
                    errs.append(f"  {addr:#x} stub: llvm={m.group(1)} reva='{ops}' ; {com}")
            m = re.match(r'literal pool for: "(.*)"$', note)
            if m:
                checked["literal"] += 1
                want = m.group(1).replace("\\n", "⏎")
                if want not in com.replace("\\n", "⏎"):
                    errs.append(f"  {addr:#x} literal: llvm=\"{want}\" reva='{com}'")
            m = re.match(r"Objc selector ref: (\S+)", note)
            if m:
                checked["selref"] += 1
                if f'sel "{m.group(1)}"' not in com and m.group(1) not in com:
                    errs.append(f"  {addr:#x} selref: llvm={m.group(1)} reva='{com}'")
        ok = not errs
        bad += 0 if ok else 1
        print(f"[{'OK ' if ok else 'ERR'}] {f}: {len(ref)} insns cubiertas · stubs {checked['stub']} · literales {checked['literal']} · selrefs {checked['selref']}")
        for e in errs[:25]:
            print(e)
        if len(errs) > 25:
            print(f"  … {len(errs) - 25} más")
    return 1 if bad else 0

if __name__ == "__main__":
    sys.exit(main())
