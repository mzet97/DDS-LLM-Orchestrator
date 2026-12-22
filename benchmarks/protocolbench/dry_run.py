#!/usr/bin/env python3
"""Dry-run OFFLINE do adaptador ProtocolBench.

Nao executa inferencia, nao abre rede e nao toca em provedor pago. Verifica:

1. provenance.json com os 13 campos exigidos (REQ-BENCH-001);
2. workload/manifest.json coerente com o commit congelado;
3. o validador vendorizado e BYTE-IDENTICO ao upstream (git blob sha1);
4. os artefatos baixados em cache (se existirem) batem com o manifesto;
5. o validador preservado calcula, offline, as metricas originais do
   Streaming Queue (mediana, minimo, maximo, desvio) sobre uma fixture sintetica.

Uso:  python benchmarks/protocolbench/dry_run.py [--cache DIR]
Saida: relatorio JSON em stdout; exit 0 quando tudo passa.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import statistics
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
PROVENANCE = HERE / "provenance.json"
MANIFEST = HERE / "workload" / "manifest.json"
VENDORED = HERE / "validators" / "upstream"

REQUIRED_PROVENANCE_FIELDS = (
    "benchmark_name",
    "paper_title",
    "publication_venue",
    "publication_year",
    "doi",
    "repository_url",
    "repository_commit",
    "dataset_revision",
    "license",
    "original_scenario",
    "original_metrics",
    "modified_components",
    "adaptation_rationale",
)

# Fixture sintetica deterministica: latencias simuladas (s), sem relogio real.
SYNTHETIC_LATENCIES = (0.120, 0.200, 0.150, 0.310, 0.180, 0.240, 0.160, 0.220)


def git_blob_sha1(data: bytes) -> str:
    header = b"blob %d\0" % len(data)
    return hashlib.sha1(header + data).hexdigest()


def check_provenance(problems: list[str]) -> dict:
    prov = json.loads(PROVENANCE.read_text(encoding="utf-8"))
    for field in REQUIRED_PROVENANCE_FIELDS:
        if field not in prov or prov[field] in (None, ""):
            problems.append(f"provenance: campo ausente ou vazio: {field}")
    return prov


def check_manifest(problems: list[str], prov: dict) -> dict:
    manifest = json.loads(MANIFEST.read_text(encoding="utf-8"))
    if manifest.get("repository_commit") != prov.get("repository_commit"):
        problems.append("manifest: repository_commit difere do provenance")
    seen: set[str] = set()
    base = (
        "https://raw.githubusercontent.com/ulab-uiuc/AgentProtocols/"
        f"{manifest.get('repository_commit')}/"
    )
    for art in manifest.get("artifacts", []):
        path = art.get("path", "?")
        if path in seen:
            problems.append(f"manifest: path duplicado: {path}")
        seen.add(path)
        for field in ("git_blob_sha1", "size", "role", "url"):
            if field not in art:
                problems.append(f"manifest: {path} sem {field}")
        if not str(art.get("url", "")).startswith(base):
            problems.append(f"manifest: {path} com url fora do commit congelado")
    if not seen:
        problems.append("manifest: nenhum artefato declarado")
    return manifest


def check_vendored(problems: list[str], manifest: dict) -> dict:
    by_path = {a["path"]: a for a in manifest.get("artifacts", [])}
    report = {}
    for rel, upstream_path in (
        ("performance_metrics.py", "scenarios/streaming_queue/core/performance_metrics.py"),
        ("LICENSE", "LICENSE"),
    ):
        local = VENDORED / rel
        if not local.exists():
            problems.append(f"vendored: ausente: {local}")
            continue
        data = local.read_bytes()
        expected = by_path.get(upstream_path, {})
        digest = git_blob_sha1(data)
        report[rel] = {
            "git_blob_sha1": digest,
            "esperado": expected.get("git_blob_sha1"),
            "bytes": len(data),
        }
        if digest != expected.get("git_blob_sha1"):
            problems.append(
                f"vendored: {rel} difere do upstream congelado "
                f"({digest} != {expected.get('git_blob_sha1')})"
            )
    return report


def check_cache(problems: list[str], manifest: dict, cache: Path) -> dict:
    if not cache.exists():
        return {"presente": False, "verificados": 0, "ausentes": len(manifest["artifacts"])}
    ok = 0
    missing = 0
    for art in manifest["artifacts"]:
        local = cache / art["path"]
        if not local.exists():
            missing += 1
            continue
        data = local.read_bytes()
        if git_blob_sha1(data) != art["git_blob_sha1"] or len(data) != art["size"]:
            problems.append(f"cache: {art['path']} nao bate com o manifesto")
        else:
            ok += 1
    return {"presente": True, "verificados": ok, "ausentes": missing}


def exercise_validator(problems: list[str]) -> dict:
    """Exercita o validador preservado com latencias simuladas (sem inferencia)."""
    sys.path.insert(0, str(VENDORED))
    import performance_metrics as pm  # noqa: E402  (vendorizado, MIT)

    collector = pm.PerformanceMetricsCollector()
    collector.register_worker("worker-1", "dds")
    collector.register_worker("worker-2", "dds")
    collector.start_test()
    for index, latency in enumerate(SYNTHETIC_LATENCIES):
        worker = "worker-1" if index % 2 == 0 else "worker-2"
        collector.record_task_start(worker)
        # start_time no passado: a latencia medida e a simulada, sem sleep real
        collector.record_task_completion(worker, time.time() - latency, True)
    collector.end_test()
    stats = collector.get_protocol_statistics("dds")

    expected_median = statistics.median(SYNTHETIC_LATENCIES)
    expected_min = min(SYNTHETIC_LATENCIES)
    expected_max = max(SYNTHETIC_LATENCIES)
    expected_std = statistics.stdev(SYNTHETIC_LATENCIES)
    tolerance = 0.02

    for key, expected in (
        ("median_response_time", expected_median),
        ("min_response_time", expected_min),
        ("max_response_time", expected_max),
        ("response_time_std", expected_std),
    ):
        got = stats.get(key)
        if got is None or abs(got - expected) > tolerance:
            problems.append(
                f"validador: {key}={got} difere do esperado {expected:.4f}"
            )
    if stats.get("total_completed") != len(SYNTHETIC_LATENCIES):
        problems.append(
            f"validador: total_completed={stats.get('total_completed')} "
            f"esperado {len(SYNTHETIC_LATENCIES)}"
        )
    return {
        "metricas_originais": ["median_response_time", "min_response_time",
                              "max_response_time", "response_time_std",
                              "success_rate"],
        "observado": {k: stats.get(k) for k in
                      ("median_response_time", "min_response_time",
                       "max_response_time", "response_time_std",
                       "total_completed", "success_rate")},
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="dry-run offline do adaptador ProtocolBench")
    parser.add_argument("--cache", default=str(HERE / ".cache" / "artifacts"))
    args = parser.parse_args(argv)

    problems: list[str] = []
    prov = check_provenance(problems)
    manifest = check_manifest(problems, prov)
    vendored = check_vendored(problems, manifest)
    cache = check_cache(problems, manifest, Path(args.cache))
    validator = exercise_validator(problems)

    report = {
        "benchmark": prov.get("benchmark_name"),
        "repository_commit": prov.get("repository_commit"),
        "artefatos_congelados": len(manifest.get("artifacts", [])),
        "vendored": vendored,
        "cache": cache,
        "validador_offline": validator,
        "chamadas_pagas": "nenhuma",
        "rede": "nenhuma",
        "problemas": problems,
    }
    print(json.dumps(report, indent=2, ensure_ascii=False))
    if problems:
        print(f"dry-run: {len(problems)} problema(s)", file=sys.stderr)
        return 1
    print("dry-run: OK", file=sys.stderr)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
