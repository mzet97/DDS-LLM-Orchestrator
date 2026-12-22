#!/usr/bin/env bash
# Benchmark offline (custo $0) dos tres bracos (langgraph, maf, dds) contra o
# servidor deterministico local (`baselines.backends.serve` em 127.0.0.1:18080),
# reproduzindo exatamente o protocolo de `exp_offline_*_2026-12-12/` com
# binarios `--release` e `cyclonedds 3.1.2`.
#
# Variaveis (todas com default):
#   SCENARIOS, RUNS, WARMUP, CASE, DOMAIN, PORT, BIN_PROFILE, BASE, REPO, TARGET, PY,
#   INCLUDE_ACTIVE
set -uo pipefail

REPO=${REPO:-/home/agent/frontier-verify/src/rust}
TARGET=${TARGET:-$HOME/.cache/tese-rust-target}
PY=${PY:-$HOME/.cache/tese-venv-harness/bin/python}
BIN_PROFILE=${BIN_PROFILE:-release}
BIN_DIR="$TARGET/$BIN_PROFILE"
SCENARIOS=${SCENARIOS:-seq,forkjoin,concurrency}
RUNS=${RUNS:-30}
WARMUP=${WARMUP:-10}
CASE=${CASE:-caso-04}
DOMAIN=${DOMAIN:-79}
PORT=${PORT:-18080}
BASE=${BASE:-$HOME/.cache/tese-offline-opt-2026-12-18}
INCLUDE_ACTIVE=${INCLUDE_ACTIVE:-1}

for bin in agent submit-one luna-run; do
  if [ ! -x "$BIN_DIR/$bin" ]; then
    echo "ERRO: binario ausente em $BIN_DIR/$bin (compile com --$BIN_PROFILE --features dds)"
    exit 1
  fi
done

mkdir -p "$BASE"
export PYTHONPATH="$REPO/baselines/py"
export CARGO_TARGET_DIR="$TARGET"
export CYCLONEDDS_STATIC=1

PIDS=()
cleanup() {
  for p in "${PIDS[@]:-}"; do
    kill "$p" 2>/dev/null || true
  done
}
trap cleanup EXIT

echo "== servidor deterministico local (127.0.0.1:$PORT)"
cd "$REPO/baselines/py"
"$PY" -m baselines.backends.serve --port "$PORT" > "$BASE/det-server.log" 2>&1 &
PIDS+=($!)
sleep 2

echo "== agente Rust ($BIN_PROFILE) em http://127.0.0.1:$PORT (dominio $DOMAIN)"
"$BIN_DIR/agent" --agent-id offline-a1 --dds-domain "$DOMAIN" \
  --engine http --allow-local-inference \
  --llama-url "http://127.0.0.1:$PORT" --slots 8 \
  > "$BASE/agent.log" 2>&1 &
PIDS+=($!)
sleep 5

IFS=',' read -ra SCEN_ARR <<< "$SCENARIOS"
for scen in "${SCEN_ARR[@]}"; do
  out="$BASE/$scen"
  rm -rf "$out"
  mkdir -p "$out"
  echo "=== offline 3 bracos: $scen ($RUNS runs + $WARMUP warmup, $BIN_PROFILE) ==="
  "$PY" -m baselines.driver --systems langgraph,maf,dds --scenario "$scen" \
    --runs "$RUNS" --warmup "$WARMUP" --case "$CASE" \
    --provider llama --llama-url "http://127.0.0.1:$PORT" --model gemma-4-12b \
    --dds-mode legacy --dds-bin "$BIN_DIR/submit-one" --dds-domain "$DOMAIN" \
    --out "$out" 2>&1 | tail -15

  echo "--- analise TOST/HL ($scen): maf -> dds ---"
  "$PY" -m baselines.analysis \
    --baseline "$out/maf-$scen.jsonl" \
    --comparison "$out/dds-$scen.jsonl" \
    --json-out "$out/analysis_maf_vs_dds.json"
  echo "--- analise TOST/HL ($scen): langgraph -> dds ---"
  "$PY" -m baselines.analysis \
    --baseline "$out/langgraph-$scen.jsonl" \
    --comparison "$out/dds-$scen.jsonl" \
    --json-out "$out/analysis_lg_vs_dds.json"
done

if [ "$INCLUDE_ACTIVE" = "1" ]; then
  out="$BASE/seq-active-mock"
  rm -rf "$out"
  mkdir -p "$out"
  echo "=== offline DDS modo ATIVO (luna-run --planner mock, $BIN_PROFILE) ==="
  "$PY" -m baselines.driver --systems dds --scenario seq \
    --runs "$RUNS" --warmup "$WARMUP" --case "$CASE" \
    --provider llama --llama-url "http://127.0.0.1:$PORT" --model gemma-4-12b \
    --dds-mode active --dds-planner mock \
    --luna-run-bin "$BIN_DIR/luna-run" --dds-domain "$DOMAIN" \
    --dds-timeout-s 120 --out "$out" 2>&1 | tail -15
fi

echo "=== offline concluido em $BASE ==="
