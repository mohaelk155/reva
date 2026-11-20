"""Arranque del proceso Python de Reva (no se importa desde scripts).

Protocolo por líneas JSON:
  Python -> Reva (stdout real): hello · call(id, m, p) · out(s) · err(s) · done(ok|err)
  Reva -> Python (stdin real):  exec(code, name, mode, path?, args?) · respuesta {id, ok|err}
"""
import ast
import builtins
import io
import json
import os
import sys
import traceback

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import reva  # noqa: E402
from reva import _chan  # noqa: E402


class _Writer(io.TextIOBase):
    def __init__(self, kind):
        super().__init__()
        self.kind = kind

    @property
    def encoding(self):
        return "utf-8"

    def writable(self):
        return True

    def write(self, text):
        if text:
            _chan.send({"t": self.kind, "s": str(text)})
        return len(text)

    def flush(self):
        pass

    def isatty(self):
        return False


def _no_input(*_a, **_k):
    raise RuntimeError("input() no está disponible dentro de Reva: pasa los datos como argumentos del script o variables")


sys.stdout = _Writer("out")
sys.stderr = _Writer("err")
builtins.input = _no_input

import idaapi  # noqa: E402,F401  (precarga los módulos compatibles)
import idautils  # noqa: E402
import idc  # noqa: E402

REPL = {"__name__": "__main__", "__builtins__": builtins}
# Como la consola de IDA: idaapi, idautils e idc también importados con *.
exec("from idaapi import *\nfrom idautils import *\nfrom idc import *", REPL)
REPL.update({"reva": reva, "idc": idc, "idaapi": idaapi, "idautils": idautils})


def _clean_tb(exc):
    tb = traceback.TracebackException.from_exception(exc)
    tb.stack = traceback.StackSummary.from_list([f for f in tb.stack if not f.filename.endswith("reva_boot.py")])
    return "".join(tb.format())


def _run(msg):
    code = msg.get("code", "")
    if msg.get("mode") == "file":
        path = msg.get("path") or "<script>"
        g = {"__name__": "__main__", "__file__": path, "__builtins__": builtins}
        sys.argv = [path] + list(msg.get("args") or [])
        d = os.path.dirname(os.path.abspath(path))
        sys.path.insert(0, d)
        try:
            exec(compile(code, path, "exec"), g)
        finally:
            if d in sys.path:
                sys.path.remove(d)
        return None
    name = msg.get("name") or "<consola>"
    tree = ast.parse(code, name, "exec")
    last = None
    if tree.body and isinstance(tree.body[-1], ast.Expr):
        last = ast.Expression(tree.body.pop().value)
    exec(compile(tree, name, "exec"), REPL)
    if last is not None:
        v = eval(compile(last, name, "eval"), REPL)
        if v is not None:
            REPL["_"] = v
            r = reva._fmt(v)
            print(r)
            return r
    return None


def main():
    _chan.send({"t": "hello", "version": sys.version.split()[0], "executable": sys.executable})
    while True:
        line = _chan.recv()
        if line is None:
            return
        msg = json.loads(line)
        if msg.get("t") != "exec":
            continue
        reva._invalidate()
        try:
            _run(msg)
            _chan.send({"t": "done", "ok": True})
        except SystemExit as e:
            if e.code not in (None, 0):
                print(f"SystemExit({e.code})", file=sys.stderr)
            _chan.send({"t": "done", "ok": True})
        except KeyboardInterrupt:
            _chan.send({"t": "done", "err": "Interrumpido"})
        except BaseException as e:  # noqa: BLE001
            _chan.send({"t": "done", "err": _clean_tb(e)})


main()
