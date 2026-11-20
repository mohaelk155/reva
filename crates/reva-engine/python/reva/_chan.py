"""Canal con el proceso de Reva (stdin/stdout reales del proceso)."""
import json
import os
import sys

_out = sys.__stdout__
_in = sys.__stdin__
_id = 0


class RevaError(Exception):
    """Error devuelto por el motor de Reva."""


def send(obj):
    _out.write(json.dumps(obj, ensure_ascii=False) + "\n")
    _out.flush()


def recv():
    line = _in.readline()
    return line if line else None


def call(method, **params):
    global _id
    _id += 1
    send({"t": "call", "id": _id, "m": method, "p": params})
    line = recv()
    if line is None:
        os._exit(0)
    r = json.loads(line)
    if "err" in r:
        raise RevaError(r["err"])
    return r.get("ok")
