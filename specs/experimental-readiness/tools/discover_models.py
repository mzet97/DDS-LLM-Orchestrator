#!/usr/bin/env python3
"""Descoberta de capacidades e congelamento experimental (REQ-MODEL-001/002).

Consulta os endpoints PUBLICOS do OpenRouter (metadados gratuitos):

    GET https://openrouter.ai/api/v1/models
    GET https://openrouter.ai/api/v1/models/{author}/{slug}/endpoints

Nao envia chave, nao faz inferencia e nao gasta nada. Campo ausente fica None
(desconhecido) — nunca e inventado. A API NAO informa URL de endpoint:
`endpoint_url` permanece None. Precos ficam como string bruta da API; a
conversao para micro-USD e responsabilidade do ledger.

Contrato verificado em 2026-12-09: `/models` devolve `{"data": [...]}` e
`/endpoints` devolve `{"data": {"endpoints": [...]}}` — um modelo pode ter
dezenas de provedores com precos e limites distintos.

Uso:
    python discover_models.py <catalogo.toml> <pasta-de-saida>
"""

from __future__ import annotations

import hashlib
import json
import sys
import time
import tomllib
import urllib.error
import urllib.request
from pathlib import Path

BASE = "https://openrouter.ai/api/v1"
UA = "tese-experimental-readiness/1.0"


def get_json(url: str) -> tuple[object | None, str]:
    req = urllib.request.Request(url, headers={"User-Agent": UA})
    try:
        with urllib.request.urlopen(req, timeout=60) as resp:
            return json.loads(resp.read().decode("utf-8")), "ok"
    except urllib.error.HTTPError as exc:
        return None, f"http {exc.code}"
    except Exception as exc:  # noqa: BLE001 — relatorio, nao crash
        return None, f"erro: {type(exc).__name__}: {exc}"


def structured_outputs(params: list[str] | None) -> bool | None:
    if params is None:
        return None
    return "structured_outputs" in params


def caps_from_model(entry: dict, now_ns: int) -> dict:
    pricing = entry.get("pricing") or {}
    params = entry.get("supported_parameters")
    return {
        "requested_id": entry.get("id", ""),
        "resolved_id": entry.get("canonical_slug") or entry.get("id"),
        "context_length": entry.get("context_length"),
        "max_output_tokens": entry.get("max_completion_tokens"),
        "max_input_tokens": entry.get("max_input_tokens"),
        "price_input": pricing.get("prompt"),
        "price_output": pricing.get("completion"),
        "price_reasoning": pricing.get("internal_reasoning"),
        "price_cache_read": pricing.get("input_cache_read"),
        "supported_parameters": params,
        "supports_structured_outputs": structured_outputs(params),
        "supports_strict_json_schema": None,
        "endpoints": [],
        "discovered_at_unix_ns": now_ns,
        "source": "openrouter:/api/v1/models",
    }


def endpoint_from(entry: dict) -> dict:
    pricing = entry.get("pricing") or {}
    return {
        "provider_name": entry.get("provider_name"),
        "tag": entry.get("tag"),
        "name": entry.get("name"),
        "endpoint_url": None,
        "context_length": entry.get("context_length"),
        "max_completion_tokens": entry.get("max_completion_tokens"),
        "max_prompt_tokens": entry.get("max_prompt_tokens"),
        "price_input": pricing.get("prompt"),
        "price_output": pricing.get("completion"),
        "price_cache_read": pricing.get("input_cache_read"),
        "supported_parameters": entry.get("supported_parameters"),
        "status": entry.get("status"),
        "quantization": entry.get("quantization"),
    }


def caps_from_endpoints(body: dict, requested_id: str, now_ns: int) -> dict | None:
    data = body.get("data")
    if not isinstance(data, dict):
        return None
    raw = data.get("endpoints")
    if not isinstance(raw, list) or not raw:
        return None
    endpoints = [endpoint_from(e) for e in raw if isinstance(e, dict)]
    if not endpoints:
        return None
    first = endpoints[0]
    params = first["supported_parameters"]

    def max_of(key: str):
        values = [e[key] for e in endpoints if isinstance(e.get(key), int)]
        return max(values) if values else None

    return {
        "requested_id": requested_id,
        "resolved_id": data.get("id") or requested_id,
        "context_length": max_of("context_length"),
        "max_output_tokens": max_of("max_completion_tokens"),
        "max_input_tokens": max_of("max_prompt_tokens"),
        "price_input": first["price_input"],
        "price_output": first["price_output"],
        "price_reasoning": None,
        "price_cache_read": first["price_cache_read"],
        "supported_parameters": params,
        "supports_structured_outputs": structured_outputs(params),
        "supports_strict_json_schema": None,
        "endpoints": endpoints,
        "discovered_at_unix_ns": now_ns,
        "source": f"openrouter:/api/v1/models/{requested_id}/endpoints",
    }


def catalog_models(catalog: dict) -> list[tuple[str, str, str]]:
    out = [("planner", catalog["planner"]["model"], catalog["planner"]["model"])]
    for tier in ("low", "medium", "advanced", "ultra"):
        entry = catalog["tiers"][tier]
        out.append((f"tier.{tier}", entry["model"], entry.get("resolved_model") or entry["model"]))
    return out


def canonical_hash(lock: dict) -> str:
    """SHA-256 do lockfile com `hash` vazio, em JSON compacto — mesma
    canonicalizacao de `ExperimentalLockfile::compute_hash` (Rust)."""
    canonical = dict(lock)
    canonical["hash"] = ""
    payload = json.dumps(canonical, separators=(",", ":"), ensure_ascii=False)
    return hashlib.sha256(payload.encode("utf-8")).hexdigest()


def main() -> int:
    if len(sys.argv) != 3:
        print(__doc__)
        return 2
    catalog_path, outdir = Path(sys.argv[1]), Path(sys.argv[2])
    outdir.mkdir(parents=True, exist_ok=True)
    catalog = tomllib.loads(catalog_path.read_text(encoding="utf-8"))
    now_ns = time.time_ns()

    models_body, models_status = get_json(f"{BASE}/models")
    index: dict[str, dict] = {}
    if isinstance(models_body, dict):
        for entry in models_body.get("data") or []:
            if isinstance(entry, dict) and entry.get("id"):
                index[entry["id"]] = entry

    entries = []
    unverified = []
    for role, requested, resolved in catalog_models(catalog):
        caps = None
        status = "nao consultado"
        if resolved in index:
            caps = caps_from_model(index[resolved], now_ns)
        else:
            unverified.append({"role": role, "id": resolved, "motivo": "ausente em /models"})

        endpoints_body, status = get_json(f"{BASE}/models/{resolved}/endpoints")
        if isinstance(endpoints_body, dict):
            endpoint_caps = caps_from_endpoints(endpoints_body, requested, now_ns)
            if endpoint_caps is not None:
                caps = endpoint_caps
        if caps is None:
            unverified.append({"role": role, "id": resolved, "motivo": f"endpoints: {status}"})

        entries.append(
            {
                "role": role,
                "requested_id": requested,
                "resolved_id": resolved,
                "pinned_endpoint_tag": None,
                "routing_policy": "no-cross-tier-fallback",
                "capabilities": caps,
            }
        )

    catalog_text = catalog_path.read_text(encoding="utf-8")
    lock = {
        "schema": "experimental-lock.v1",
        "revision": 1,
        "created_at_unix_ns": now_ns,
        "catalog_path": str(catalog_path).replace("\\", "/"),
        "catalog_hash": hashlib.sha256(catalog_text.encode("utf-8")).hexdigest(),
        "allow_model_fallback": bool(catalog["openrouter"]["allow_model_fallback"]),
        "allow_cross_tier_fallback": bool(
            catalog["experiments"]["allow_cross_tier_fallback_in_confirmatory"]
        ),
        "entries": entries,
        "hash": "",
    }
    lock["hash"] = canonical_hash(lock)

    (outdir / "experimental_lock.json").write_text(
        json.dumps(lock, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    (outdir / "model_capabilities.json").write_text(
        json.dumps(
            {
                "fetched_at_unix_ns": now_ns,
                "models_status": models_status,
                "entries": entries,
                "unverified": unverified,
            },
            indent=2,
            ensure_ascii=False,
        )
        + "\n",
        encoding="utf-8",
    )

    endpoints_total = sum(len((e.get("capabilities") or {}).get("endpoints") or []) for e in entries)
    print(f"modelos no indice: {len(index)} | status /models: {models_status}")
    print(f"entradas: {len(entries)} | endpoints descobertos: {endpoints_total} | nao verificados: {len(unverified)}")
    print(f"lockfile: {outdir / 'experimental_lock.json'}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
