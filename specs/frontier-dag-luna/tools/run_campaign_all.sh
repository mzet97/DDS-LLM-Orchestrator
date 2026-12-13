#!/usr/bin/env bash
# Roda a campanha real em grade: casos x modos DDS, uma celula por processo
# (cada celula sobe seus proprios policy-engine/gateway/agente).
#
# Os bracos Python NAO dependem do modo DDS: rodam uma vez por caso (na
# celula legada) e a celula ativa roda so o braco DDS (planner luna).
#
# Variaveis: CASES, MODES, RUNS, WARMUP, SCENARIO, SYSTEMS_LEGACY,
#            SYSTEMS_ACTIVE, BASE
set -uo pipefail

CASES=${CASES:-real-01,real-02,real-03,real-04,real-05}
MODES=${MODES:-legacy,active}
RUNS=${RUNS:-3}
WARMUP=${WARMUP:-1}
SCENARIO=${SCENARIO:-seq}
SYSTEMS_LEGACY=${SYSTEMS_LEGACY:-langgraph,maf,dds}
SYSTEMS_ACTIVE=${SYSTEMS_ACTIVE:-dds}
BASE=${BASE:-$HOME/.cache/tese-campanha}
HERE=$(cd "$(dirname "$0")" && pwd)

IFS=',' read -ra CASE_ARR <<< "$CASES"
IFS=',' read -ra MODE_ARR <<< "$MODES"

for c in "${CASE_ARR[@]}"; do
  for m in "${MODE_ARR[@]}"; do
    out="$BASE/$c-$m"
    if [ "$m" = "active" ]; then
      systems="$SYSTEMS_ACTIVE"
    else
      systems="$SYSTEMS_LEGACY"
    fi
    echo "=== celula: $c / $m ($systems) -> $out"
    CASE=$c DDS_MODE=$m RUNS=$RUNS WARMUP=$WARMUP SCENARIO=$SCENARIO \
      SYSTEMS=$systems OUT=$out bash "$HERE/run_campaign.sh" \
      || echo "!!! celula falhou: $c / $m"
  done
done
echo "=== grade concluida"
