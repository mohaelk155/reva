#!/usr/bin/env python3
"""Genera fixtures/artifacts/classes.dex: un DEX v035 válido (con map_list,
checksum y firma) con clases de prueba para reva-android.

Ejecutar antes que gen_artifacts.py (que lo mete en demo.apk)."""
import hashlib, os, struct, zlib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "artifacts", "classes.dex")


def uleb(v):
    o = b""
    while True:
        b = v & 0x7f
        v >>= 7
        if v:
            o += bytes([b | 0x80])
        else:
            return o + bytes([b])


def mutf8(s):
    return s.encode("utf-8")  # ASCII en este fixture


# --------------------------------------------------------------- modelo simbólico
# Métodos: (clase, nombre, ret, [params])
CLASSES = [
    {
        "name": "Lcom/reva/demo/MainActivity;", "super": "Landroid/app/Activity;", "access": 0x1, "source": "MainActivity.java",
        "fields": [],
        "direct": [
            ("<init>", "V", [], 0x10001, ("init",)),
            ("<clinit>", "V", [], 0x10008, ("clinit",)),
        ],
        "virtual": [
            ("onCreate", "V", ["Landroid/os/Bundle;"], 0x4, ("oncreate",)),
            ("nativeCheck", "Z", [], 0x101, None),  # public native
        ],
    },
    {
        "name": "Lcom/reva/demo/Net;", "super": "Ljava/lang/Object;", "access": 0x11, "source": "Net.java",
        "fields": [("TAG", "Ljava/lang/String;", 0x19)],
        "direct": [
            ("post", "V", ["Ljava/lang/String;"], 0x9, ("post",)),
            ("pick", "I", ["I"], 0x9, ("pick",)),
        ],
        "virtual": [],
    },
]

EXTERNAL_METHODS = [
    ("Landroid/app/Activity;", "<init>", "V", []),
    ("Landroid/app/Activity;", "onCreate", "V", ["Landroid/os/Bundle;"]),
    ("Ljava/lang/System;", "loadLibrary", "V", ["Ljava/lang/String;"]),
    ("Ljavax/crypto/Cipher;", "getInstance", "Ljavax/crypto/Cipher;", ["Ljava/lang/String;"]),
    ("Ljava/net/URL;", "<init>", "V", ["Ljava/lang/String;"]),
    ("Ljava/net/URL;", "openConnection", "Ljava/net/URLConnection;", []),
    ("Landroid/os/Debug;", "isDebuggerConnected", "Z", []),
]

STRINGS_IN_CODE = ["native-lib", "AES/ECB/PKCS5Padding", "https://api.reva.demo/v1/login", "AIzaSyD-FAKEKEYFORTESTS0000000000000000", "su"]


def shorty(ret, params):
    def s(t):
        return "L" if t[0] in "L[" else t
    return s(ret) + "".join(s(p) for p in params)


strings, types, protos, fields, methods = set(STRINGS_IN_CODE), set(), set(), set(), set()
for c in CLASSES:
    types |= {c["name"], c["super"]}
    strings.add(c["source"])
    for n, t, _ in c["fields"]:
        fields.add((c["name"], n, t))
    for kind in ("direct", "virtual"):
        for n, r, ps, _, _ in c[kind]:
            methods.add((c["name"], n, r, tuple(ps)))
for cl, n, r, ps in EXTERNAL_METHODS:
    methods.add((cl, n, r, tuple(ps)))
for cl, n, r, ps in methods:
    types |= {cl, r, *ps}
    protos.add((r, ps))
    strings.add(n)
for cl, n, t in fields:
    types |= {cl, t}
    strings.add(n)
for r, ps in protos:
    strings.add(shorty(r, ps))
strings |= types

S = sorted(strings, key=lambda s: s.encode("utf-16-be"))
si = {s: k for k, s in enumerate(S)}
T = sorted(types, key=lambda t: si[t])
ti = {t: k for k, t in enumerate(T)}
P = sorted(protos, key=lambda p: (ti[p[0]], [ti[x] for x in p[1]]))
pi = {p: k for k, p in enumerate(P)}
F = sorted(fields, key=lambda f: (ti[f[0]], si[f[1]], ti[f[2]]))
fi = {f: k for k, f in enumerate(F)}
M = sorted(methods, key=lambda m: (ti[m[0]], si[m[1]], pi[(m[2], m[3])]))
mi = {m: k for k, m in enumerate(M)}


def m_(cl, n, r, ps=()):
    return mi[(cl, n, r, tuple(ps))]


def code(kind):
    u = []
    if kind == "init":  # regs=1 ins=1 outs=1
        u += [0x1070, m_("Landroid/app/Activity;", "<init>", "V"), 0x0000, 0x000e]
        return 1, 1, 1, u
    if kind == "clinit":
        u += [0x001a, si["native-lib"], 0x1071, m_("Ljava/lang/System;", "loadLibrary", "V", ["Ljava/lang/String;"]), 0x0000, 0x000e]
        return 1, 0, 1, u
    if kind == "oncreate":  # v0, p0=v1, p1=v2
        u += [0x206f, m_("Landroid/app/Activity;", "onCreate", "V", ["Landroid/os/Bundle;"]), 0x0021]  # invoke-super {v1, v2}
        u += [0x001a, si["AES/ECB/PKCS5Padding"], 0x1071, m_("Ljavax/crypto/Cipher;", "getInstance", "Ljavax/crypto/Cipher;", ["Ljava/lang/String;"]), 0x0000, 0x000c]
        u += [0x106e, m_("Lcom/reva/demo/MainActivity;", "nativeCheck", "Z"), 0x0001, 0x000a]
        u += [0x001a, si["https://api.reva.demo/v1/login"], 0x1071, m_("Lcom/reva/demo/Net;", "post", "V", ["Ljava/lang/String;"]), 0x0000, 0x000e]
        return 3, 2, 2, u
    if kind == "post":  # v0, v1, p0=v2
        u += [0x0022, ti["Ljava/net/URL;"]]
        u += [0x2070, m_("Ljava/net/URL;", "<init>", "V", ["Ljava/lang/String;"]), 0x0020]
        u += [0x106e, m_("Ljava/net/URL;", "openConnection", "Ljava/net/URLConnection;"), 0x0000]
        u += [0x011a, si["AIzaSyD-FAKEKEYFORTESTS0000000000000000"], 0x011a, si["su"]]
        u += [0x0071, m_("Landroid/os/Debug;", "isDebuggerConnected", "Z"), 0x0000, 0x000e]
        return 3, 1, 2, u
    if kind == "pick":  # v0, p0=v1 ; packed-switch con payload
        # 0: packed-switch v1, +6 (3u) | 3: const/4 v0,0 | 4: return v0 | 5: const/4 v0,1 | 6: return v0 | 7: nop (alin.) | 8: payload
        u += [0x012b, 8, 0]
        u += [0x0012, 0x000f, 0x1012, 0x000f, 0x0000]
        u += [0x0100, 1, 0, 0, 5 - 0, 0]  # ident, size, first_key(i32), target(i32 relativo a la instrucción switch)
        return 2, 1, 0, u
    raise ValueError(kind)


# --------------------------------------------------------------- serialización
HDR = 0x70
off = HDR
str_ids_off = off; off += 4 * len(S)
type_ids_off = off; off += 4 * len(T)
proto_ids_off = off; off += 12 * len(P)
field_ids_off = off; off += 8 * len(F)
method_ids_off = off; off += 8 * len(M)
class_defs_off = off; off += 32 * len(CLASSES)
data_off = off

data = bytearray()
def here(): return data_off + len(data)
def align(n):
    while here() % n: data.append(0)

# type_lists
align(4)
tl_off = {}
for r, ps in P:
    if ps and ps not in tl_off:
        align(4)
        tl_off[ps] = here()
        data.extend(struct.pack("<I", len(ps)) + b"".join(struct.pack("<H", ti[p]) for p in ps))
n_tl = len(tl_off)
# code_items
align(4)
code_first = here()
code_off = {}
n_code = 0
for c in CLASSES:
    for kind in ("direct", "virtual"):
        for n, r, ps, acc, body in c[kind]:
            if not body: continue
            align(4)
            regs, ins, outs, u = code(body[0])
            code_off[(c["name"], n)] = here()
            data.extend(struct.pack("<HHHHII", regs, ins, outs, 0, 0, len(u)) + b"".join(struct.pack("<H", x) for x in u))
            n_code += 1
# class_data
cd_first = here()
cd_off = {}
for c in CLASSES:
    cd_off[c["name"]] = here()
    sf = [f for f in c["fields"] if f[2] & 0x8]
    inf = [f for f in c["fields"] if not f[2] & 0x8]
    def mlist(lst):
        items = sorted(lst, key=lambda m: mi[(c["name"], m[0], m[1], tuple(m[2]))])
        o, prev = b"", 0
        for n, r, ps, acc, body in items:
            idx = mi[(c["name"], n, r, tuple(ps))]
            o += uleb(idx - prev) + uleb(acc) + uleb(code_off.get((c["name"], n), 0))
            prev = idx
        return o
    def flist(lst):
        items = sorted(lst, key=lambda f: fi[(c["name"], f[0], f[1])])
        o, prev = b"", 0
        for n, t, acc in items:
            idx = fi[(c["name"], n, t)]
            o += uleb(idx - prev) + uleb(acc)
            prev = idx
        return o
    data.extend(uleb(len(sf)) + uleb(len(inf)) + uleb(len(c["direct"])) + uleb(len(c["virtual"])) + flist(sf) + flist(inf) + mlist(c["direct"]) + mlist(c["virtual"]))
# string_data
sd_first = here()
sd_off = []
for s in S:
    sd_off.append(here())
    data.extend(uleb(len(s)) + mutf8(s) + b"\0")
# map_list
align(4)
map_off = here()
items = [(0x0000, 1, 0), (0x0001, len(S), str_ids_off), (0x0002, len(T), type_ids_off), (0x0003, len(P), proto_ids_off),
         (0x0004, len(F), field_ids_off), (0x0005, len(M), method_ids_off), (0x0006, len(CLASSES), class_defs_off),
         (0x1001, n_tl, data_off), (0x2001, n_code, code_first), (0x2000, len(CLASSES), cd_first), (0x2002, len(S), sd_first), (0x1000, 1, map_off)]
items = [i for i in items if i[1]]
data.extend(struct.pack("<I", len(items)) + b"".join(struct.pack("<HHII", t, 0, n, o) for t, n, o in items))

ids = bytearray()
ids += b"".join(struct.pack("<I", o) for o in sd_off)
ids += b"".join(struct.pack("<I", si[t]) for t in T)
ids += b"".join(struct.pack("<III", si[shorty(r, ps)], ti[r], tl_off.get(ps, 0)) for r, ps in P)
ids += b"".join(struct.pack("<HHI", ti[cl], ti[t], si[n]) for cl, n, t in F)
ids += b"".join(struct.pack("<HHI", ti[cl], pi[(r, ps)], si[n]) for cl, n, r, ps in M)
for c in CLASSES:
    ids += struct.pack("<IIIIIIII", ti[c["name"]], c["access"], ti[c["super"]], 0, si[c["source"]], 0, cd_off[c["name"]], 0)
assert HDR + len(ids) == data_off

file_size = data_off + len(data)
hdr = bytearray(b"dex\n035\0" + b"\0" * 24)
hdr += struct.pack("<IIIIII", file_size, HDR, 0x12345678, 0, 0, map_off)
hdr += struct.pack("<II", len(S), str_ids_off) + struct.pack("<II", len(T), type_ids_off) + struct.pack("<II", len(P), proto_ids_off)
hdr += struct.pack("<II", len(F), field_ids_off) + struct.pack("<II", len(M), method_ids_off) + struct.pack("<II", len(CLASSES), class_defs_off)
hdr += struct.pack("<II", len(data), data_off)
assert len(hdr) == HDR
dex = bytearray(hdr + ids + data)
dex[12:32] = hashlib.sha1(bytes(dex[32:])).digest()
struct.pack_into("<I", dex, 8, zlib.adler32(bytes(dex[12:])) & 0xffffffff)
open(OUT, "wb").write(dex)
print("classes.dex", len(dex), "bytes;", len(S), "strings", len(T), "types", len(M), "methods")
