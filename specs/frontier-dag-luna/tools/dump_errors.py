#!/usr/bin/env python3
"""Mostra os campos de erro dos registros de uma celula."""
from __future__ import annotations

import glob
import json
import os
import sys


def main() -> int:
    d = sys.argv[1]
    for f in sorted(glob.glob(os.path.join(d, "*-seq.jsonl")) + glob.glob(os.path.join(d, "*-forkjoin.jsonl"))):
        for line in open(f, encoding="utf-8"):
            line = line.strip()
            if not line:
                continue
            r = json.loads(line)
            print("==", os.path.basename(f), r.get("system"), r.get("status"))
            for k in ("error", "failure", "exception", "reason", "status_detail"):
                if r.get(k):
                    print("   ", k, "=", str(r[k])[:400])
            if r.get("status") != "completed":
                print("    chaves:", sorted(r.keys()))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
