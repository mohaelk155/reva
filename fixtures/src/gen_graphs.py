#!/usr/bin/env python3
"""Genera Graphs.c: una función con CFG grande (intérprete con ~250 bloques) y un
"módulo" de 60 funciones con llamadas entre sí (para el grafo de llamadas)."""
import random

random.seed(7)
out = ["typedef unsigned int u32;", "extern int sink(int);", "extern int printf(const char *, ...);"]
# Módulo net_*: capas request → parse → validate → helpers, con alguna recursión.
layers = [[f"net_api_{i}" for i in range(4)], [f"net_req_{i}" for i in range(10)], [f"net_parse_{i}" for i in range(18)], [f"net_util_{i}" for i in range(28)]]
calls = {}
for li, layer in enumerate(layers):
    for fn in layer:
        if li + 1 < len(layers):
            calls[fn] = random.sample(layers[li + 1], k=random.randint(2, 4))
        else:
            calls[fn] = random.sample(layer, k=random.randint(0, 1))
calls["net_util_3"] = ["net_util_3"]           # recursión directa
calls["net_parse_5"].append("net_req_2")      # ciclo entre capas
for layer in layers:
    for fn in layer:
        out.append(f"int {fn}(int x);")
for layer in layers:
    for fn in layer:
        body = " ".join(f"x = {c}(x ^ {random.randint(1, 99)}) + 1;" for c in calls[fn])
        out.append(f"__attribute__((noinline)) int {fn}(int x) {{ if (x < 0) return sink(x); {body} return x * {random.randint(2, 9)}; }}")

# Intérprete: switch grande con bucles e ifs anidados.
cases = []
for i in range(160):
    k = random.randint(1, 4)
    stmts = []
    for _ in range(k):
        stmts.append(f"if ((acc ^ {random.randint(1, 255)}) & {1 << random.randint(0, 7)}) acc = sink(acc + {i}); else acc += {random.randint(3, 50)};")
    if i % 7 == 0:
        stmts.append(f"for (int j = 0; j < (acc & 7); j++) acc = sink(acc ^ j);")
    if i % 11 == 0:
        stmts.append(f"acc = net_api_{i % 4}(acc);")
    cases.append(f"case {i}: {' '.join(stmts)} break;")
out.append("__attribute__((noinline)) int big_interpreter(const unsigned char *code, int n) {")
out.append("  int acc = 0;")
out.append("  for (int pc = 0; pc < n; pc++) {")
out.append("    switch (code[pc] % 160) {")
out.extend("      " + c for c in cases)
out.append("      default: acc = sink(-1);")
out.append("    }")
out.append("    if (acc == 0x1337) return -1;")
out.append("  }")
out.append("  return acc;")
out.append("}")
out.append('int main(int argc, char **argv) { printf("%d\\n", big_interpreter((const unsigned char *)argv[0], argc) + net_api_0(argc) + net_api_1(argc) + net_api_2(argc) + net_api_3(argc)); return 0; }')
out.append("int sink(int x) { return x * 3 + 1; }")
open("Graphs.c", "w").write("\n".join(out) + "\n")
print("Graphs.c:", sum(len(l) for l in layers), "funciones de red + big_interpreter")
