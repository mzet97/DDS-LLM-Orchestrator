#!/usr/bin/env python3
"""FD-F1 — gera os vetores golden de digest do contrato WorkflowPlanningV2.

Encoding (idêntico ao de WorkflowPlanning.digest_vectors.json e a
workers/laya-worker/src/laya_worker/digest.py): preimage DOCUMENTAL, não CDR.
Campos na ordem declarada; string = u32 BE len + UTF-8; inteiros na largura IDL
BE; bool = u8; double = IEEE-754 BE com -0 normalizado; seq = u32 count +
elementos; struct = campos recursivos. O campo hash da própria struct é
excluído da preimage (skip_field).

Uso: python3 gen_v2_digest_vectors.py <schema.json> <saida.json>
"""
from __future__ import annotations

import hashlib
import json
import struct
import sys

HASH_FIELDS = {"payload_hash", "plan_hash"}


def enc(tv: dict, schema: dict, out: bytearray) -> None:
    t, v = tv["t"], tv["v"]
    if t == "string":
        b = v.encode("utf-8")
        out += struct.pack(">I", len(b))
        out += b
    elif t == "u16":
        out += struct.pack(">H", v)
    elif t == "u32":
        out += struct.pack(">I", v)
    elif t == "u64":
        out += struct.pack(">Q", v)
    elif t == "i32":
        out += struct.pack(">i", v)
    elif t == "bool":
        out += struct.pack(">B", 1 if v else 0)
    elif t == "f64":
        if v == 0.0:
            v = 0.0
        out += struct.pack(">d", v)
    elif t == "seq":
        out += struct.pack(">I", len(v))
        for item in v:
            enc(item, schema, out)
    elif t == "struct":
        for fld in schema["structs"][tv["struct"]]["fields"]:
            enc(v[fld["name"]], schema, out)
    else:
        raise SystemExit(f"tipo desconhecido: {t}")


def sample(field: dict, schema: dict, depth: int = 0) -> dict:
    t = field["type"]
    if t == "string":
        bound = field.get("bound", 64)
        base = f"v2-{field['name']}"
        return {"t": "string", "v": base[:bound]}
    if t == "u16":
        return {"t": "u16", "v": 1}
    if t == "u32":
        return {"t": "u32", "v": 1000}
    if t == "u64":
        return {"t": "u64", "v": 1760000000000000001}
    if t == "i32":
        return {"t": "i32", "v": 2}
    if t == "bool":
        return {"t": "bool", "v": True}
    if t == "f64":
        return {"t": "f64", "v": 0.5}
    if t == "seq":
        elem = field["elem"]
        n = 1 if elem["type"] == "struct" else 2
        n = min(n, field.get("bound", 1))
        items = []
        for i in range(n):
            sub = dict(elem)
            if sub["type"] == "string":
                sub = {**sub, "name": f"{field['name']}_{i}"}
            items.append(sample(sub, schema, depth + 1))
        return {"t": "seq", "v": items}
    if t == "struct":
        name = field["struct"]
        return {"t": "struct", "struct": name,
                "v": {fld["name"]: sample(fld, schema, depth + 1)
                      for fld in schema["structs"][name]["fields"]}}
    raise SystemExit(f"tipo desconhecido: {t}")


def main() -> None:
    schema = json.load(open(sys.argv[1], encoding="utf-8"))
    vectors = []

    prim = [
        ("string", "luna"), ("u16", 1), ("u32", 8192),
        ("u64", 1760000000000000001), ("i32", -10), ("bool", True),
    ]
    for t, v in prim:
        out = bytearray()
        enc({"t": t, "v": v}, schema, out)
        vectors.append({
            "id": f"prim-{t}",
            "desc": f"primitivo {t}",
            "value": {"t": t, "v": v},
            "skip_field": None,
            "preimage_hex": out.hex(),
            "sha256": hashlib.sha256(bytes(out)).hexdigest(),
        })

    for name, spec in schema["structs"].items():
        fields = spec["fields"]
        value = {"t": "struct", "struct": name,
                 "v": {fld["name"]: sample(fld, schema) for fld in fields}}
        skip = next((fld["name"] for fld in fields if fld["name"] in HASH_FIELDS), None)
        out = bytearray()
        for fld in fields:
            if fld["name"] == skip:
                continue
            enc(value["v"][fld["name"]], schema, out)
        vectors.append({
            "id": f"struct-{name}",
            "desc": f"struct {name} completa" + (f" (sem {skip})" if skip else ""),
            "value": value,
            "skip_field": skip,
            "preimage_hex": out.hex(),
            "sha256": hashlib.sha256(bytes(out)).hexdigest(),
        })

    doc = {
        "fixture_version": 1,
        "task": "FD-F1",
        "encoding": "preimage documental (nao e CDR): campos na ordem declarada "
                    "excluindo o proprio campo hash; string=u32 BE len + UTF-8; "
                    "inteiros na largura IDL BE; bool=u8; double=IEEE-754 BE com "
                    "-0 normalizado; seq=u32 count + elementos; struct recursiva.",
        "vectors": vectors,
    }
    with open(sys.argv[2], "w", encoding="utf-8") as fh:
        json.dump(doc, fh, indent=1, ensure_ascii=False)
        fh.write("\n")
    print(f"WROTE {sys.argv[2]} ({len(vectors)} vetores)")


if __name__ == "__main__":
    main()
