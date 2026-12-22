#!/usr/bin/env bash
# Consolida as celulas da campanha em um unico arquivo de evidencia.
# Uso: bash collect_campaign.sh [BASE] [SAIDA]
set -uo pipefail

BASE=${1:-$HOME/.cache/tese-campanha}
OUT=${2:-$HOME/.cache/tese-campanha/RESUMO_CAMPANHA.txt}
PY=${PY:-$HOME/.cache/tese-venv-harness/bin/python}
TOOLS=/home/agent/frontier-verify/src/rust/specs/frontier-dag-luna/tools

{
  echo "# Resumo da campanha real (gerado em $(date -u +%FT%TZ))"
  echo
  echo "## Ledger"
  for db in "$BASE"/ledger.db; do
    [ -f "$db" ] || continue
    "$PY" -m baselines.ledger status --path "$db" --campaign-id campanha-2026-12-13 || true
  done
  echo
  for d in "$BASE"/*/; do
    [ -d "$d" ] || continue
    name=$(basename "$d")
    echo "## Celula: $name"
    if [ -f "$d/manifest.json" ]; then
      "$PY" - "$d/manifest.json" <<'PYEOF'
import json, sys
m = json.load(open(sys.argv[1], encoding="utf-8"))
keep = ("scenario", "systems", "runs", "warmup", "case", "model", "prompts_dir",
        "cases_file", "provider", "tier", "dds_mode", "dds_planner",
        "dds_timeout_s", "budget_microusd")
print({k: m.get(k) for k in keep if k in m})
PYEOF
    fi
    "$PY" "$TOOLS/summarize_cell.py" "$d" || true
    echo
  done
} > "$OUT" 2>&1

echo "resumo em $OUT ($(wc -l < "$OUT") linhas)"
