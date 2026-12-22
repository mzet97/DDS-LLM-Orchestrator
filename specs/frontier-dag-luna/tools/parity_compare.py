#!/usr/bin/env python3
"""Comparacao entre bracos da paridade offline (M6/G19).

Le as evidencias dos bracos Python (`PARITY_OFFLINE.json`: LangGraph x MAF) e
do braco DDS (`PARITY_DDS_ARM.json`) e escreve `PARITY_CROSS_ARM.json` com:

* o modelo usado por braco (a paridade exige o MESMO `node_id -> model_id`);
* o conteudo por etapa nos tres bracos e aigualdade byte a byte;
* a montagem de prompt de cada braco (roles + ultimo conteudo user + marcadores
  estruturais), que e a DIFERENCA ESTRUTURAL conhecida entre o engine DDS e os
  baselines;
* a conferencia de que o artefato do braco DDS corresponde ao reply do mock
  (o conteudo NAO pode mais sair truncado).

Nao afirma equivalencia byte a byte entre DDS e Python: a montagem de prompt
diverge por construcao (M6: registrar a diferenca, nao alegar comparacao
identica).

Uso:
  python specs/frontier-dag-luna/tools/parity_compare.py
"""
from __future__ import annotations

import argparse
import hashlib
import json
import re
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]  # src/rust
EVID = ROOT / "specs" / "frontier-dag-luna" / "evidence"

# node_id do DAG congelado -> step_id dos baselines
STAGE_MAP = {"a": "A", "b": "B", "c": "C"}

INPUT_SECTION = re.compile(r"^=== input [a-z0-9_.]+ \(sha256 [0-9a-f]+\) ===$", re.M)
LABEL_LINE = re.compile(r"^([A-Z_]+): ", re.M)


def sha(text: str) -> str:
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def last_user(messages: list) -> str:
    for m in reversed(messages or []):
        if m.get("role") == "user":
            return str(m.get("content", ""))
    return ""


def describe_prompt(messages: list) -> dict:
    roles = [m.get("role") for m in (messages or [])]
    user = last_user(messages)
    return {
        "roles": roles,
        "message_count": len(messages or []),
        "has_system_role": "system" in roles,
        "last_user_sha256": sha(user),
        "last_user_bytes": len(user.encode("utf-8")),
        "input_sections": INPUT_SECTION.findall(user),
        "labels": LABEL_LINE.findall(user),
    }


def by_reply(requests: list) -> dict:
    out = {}
    for r in requests or []:
        out.setdefault(r.get("reply", ""), r)
    return out


def main() -> int:
    p = argparse.ArgumentParser(prog="parity_compare")
    p.add_argument("--offline", default=str(EVID / "PARITY_OFFLINE.json"))
    p.add_argument("--dds", default=str(EVID / "PARITY_DDS_ARM.json"))
    p.add_argument("--out", default=str(EVID / "PARITY_CROSS_ARM.json"))
    args = p.parse_args()

    offline = json.loads(Path(args.offline).read_text(encoding="utf-8"))
    dds = json.loads(Path(args.dds).read_text(encoding="utf-8"))

    py_model = offline.get("model")
    dds_model = dds.get("model_expected")
    same_model = bool(py_model) and py_model == dds_model

    dds_content = {a["node_id"]: a["content"] for a in dds.get("artifacts", [])}
    dds_req = by_reply(dds.get("requests", []))
    py_req = {
        arm: by_reply((offline.get("requests") or {}).get(arm, []))
        for arm in ("langgraph", "maf")
    }

    stages = {}
    for node, step in STAGE_MAP.items():
        dds_c = dds_content.get(node)
        lang_c = (offline.get("comparison", {}).get(step) or {}).get("langgraph")
        maf_c = (offline.get("comparison", {}).get(step) or {}).get("maf")
        dds_r = dds_req.get(dds_c)
        entry = {
            "dds": dds_c,
            "langgraph": lang_c,
            "maf": maf_c,
            "dds_equals_langgraph": dds_c == lang_c,
            "dds_equals_maf": dds_c == maf_c,
            "langgraph_equals_maf": lang_c == maf_c,
            "dds_artifact_matches_mock_reply": dds_r is not None,
        }
        prompts = {}
        if dds_r is not None:
            prompts["dds"] = describe_prompt(dds_r.get("messages"))
        for arm in ("langgraph", "maf"):
            r = py_req[arm].get(lang_c if arm == "langgraph" else maf_c)
            if r is not None:
                prompts[arm] = describe_prompt(r.get("messages"))
        if "dds" in prompts:
            for arm in ("langgraph", "maf"):
                if arm in prompts:
                    prompts[arm]["identical_to_dds"] = (
                        prompts[arm]["last_user_sha256"] == prompts["dds"]["last_user_sha256"]
                    )
        entry["prompt_assembly"] = prompts
        stages[step] = entry

    content_identical = all(
        s["dds_equals_langgraph"] and s["dds_equals_maf"] for s in stages.values()
    )
    prompt_identical = all(
        all(
            v.get("identical_to_dds", False)
            for k, v in s["prompt_assembly"].items()
            if k != "dds"
        )
        for s in stages.values()
        if len(s["prompt_assembly"]) > 1
    )
    artifacts_ok = all(s["dds_artifact_matches_mock_reply"] for s in stages.values())

    report = {
        "generated_at_utc": datetime.now(timezone.utc).isoformat(),
        "purpose": "comparacao entre bracos da paridade offline (LangGraph x MAF x DDS)",
        "provider": "mock_openrouter (loopback, sem rede, sem gasto)",
        "workload": "seq_chain_v1",
        "models": {"python_arms": py_model, "dds_arm": dds_model, "same_model": same_model},
        "stages": stages,
        "verdict": {
            "same_model_per_stage": same_model,
            "python_arms_byte_identical": bool(offline.get("identical")),
            "dds_versus_python_byte_identical": content_identical,
            "prompt_assembly_identical": prompt_identical,
            "dds_artifacts_match_mock_reply": artifacts_ok,
            "structural_difference": (
                "o engine DDS monta UM message user (template do no + secoes "
                "'=== input <produtor>.<saida> (sha256 ...) ===' com os artefatos "
                "resolvidos por input_refs); os baselines usam build_messages: "
                "system(system_prompt) + user('ENTRADA: ...') + user('<ROTULO>: "
                "<conteudo>') por saida anterior. Como o mock responde em funcao "
                "do hash de (modelo, ultimo conteudo user), as respostas divergem "
                "por construcao — a igualdade byte a byte vale para LangGraph x MAF."
            ),
            "claim": (
                "NAO se afirma equivalencia byte a byte entre o braco DDS e os "
                "bracos Python; a diferenca de montagem esta registrada e "
                "reproduzivel nesta evidencia."
            ),
        },
    }

    out = Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(
        json.dumps(
            {
                "same_model": same_model,
                "dds_vs_python_identical": content_identical,
                "prompt_identical": prompt_identical,
                "artifacts_ok": artifacts_ok,
            },
            ensure_ascii=False,
        )
    )
    print(f"escrito: {out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
