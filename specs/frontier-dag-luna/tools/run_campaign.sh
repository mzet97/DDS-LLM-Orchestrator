#!/usr/bin/env bash
# Orquestra UMA celula da campanha real na VM: policy-engine + mcp-gateway
# (cliente MCP) + agente (tool calling) + driver (tres bracos).
#
# Variaveis (todas com default):
#   CASE, SYSTEMS, SCENARIO, DDS_MODE, DDS_PLANNER, RUNS, WARMUP, DOMAIN,
#   OUT, LEDGER, CAMPAIGN, PROFILE, BUDGET_MICRO, MAX_TOKENS, MODEL, TIER,
#   REPO, TARGET, PY, MCP_PY, SANDBOX, BIN_PROFILE, TOOL_CONCURRENCY, AGENT_ENGINE
#
# Nada de credencial em linha de comando: a chave vem do .env do repo e a
# DSN do banco de ~/.cache/tese-mcp/db.env (ambiente, modo 600).
set -uo pipefail

REPO=${REPO:-/home/agent/frontier-verify/src/rust}
TARGET=${TARGET:-$HOME/.cache/tese-rust-target}
PY=${PY:-$HOME/.cache/tese-venv-harness/bin/python}
MCP_PY=${MCP_PY:-$HOME/.cache/tese-venv-mcp/bin/python}
SANDBOX=${SANDBOX:-$HOME/.cache/tese-sandbox}
DOMAIN=${DOMAIN:-79}
CASE=${CASE:-real-01}
SYSTEMS=${SYSTEMS:-langgraph,maf,dds}
SCENARIO=${SCENARIO:-seq}
DDS_MODE=${DDS_MODE:-legacy}
DDS_PLANNER=${DDS_PLANNER:-luna}
RUNS=${RUNS:-1}
WARMUP=${WARMUP:-0}
OUT=${OUT:-$HOME/.cache/tese-campanha/$CASE-$DDS_MODE}
LEDGER=${LEDGER:-$HOME/.cache/tese-campanha/ledger.db}
CAMPAIGN=${CAMPAIGN:-campanha-2026-12-13}
PROFILE=${PROFILE:-confirmatory}
BUDGET_MICRO=${BUDGET_MICRO:-200000000}
MAX_TOKENS=${MAX_TOKENS:-8192}
TOOL_MAX_TURNS=${TOOL_MAX_TURNS:-12}
DDS_TIMEOUT_S=${DDS_TIMEOUT_S:-900}
MODEL=${MODEL:-z-ai/glm-5.3}
TIER=${TIER:-medium}
BIN_PROFILE=${BIN_PROFILE:-release}
TOOL_CONCURRENCY=${TOOL_CONCURRENCY:-1}
AGENT_ENGINE=${AGENT_ENGINE:-cloud}
CLOUD_TIMEOUT_MS=${CLOUD_TIMEOUT_MS:-180000}
BIN_DIR="$TARGET/$BIN_PROFILE"

for bin in policy-engine mcp-gateway agent submit-one luna-run; do
  if [ ! -x "$BIN_DIR/$bin" ]; then
    echo "ERRO: binario ausente em $BIN_DIR/$bin (compile com --$BIN_PROFILE --features dds)"
    exit 1
  fi
done
if [ "$AGENT_ENGINE" = "dds-gateway" ] && [ ! -x "$BIN_DIR/llm-gateway" ]; then
  echo "ERRO: binario ausente em $BIN_DIR/llm-gateway (compile com --$BIN_PROFILE --features dds)"
  exit 1
fi

mkdir -p "$OUT" "$(dirname "$LEDGER")"

# Catalogo da CAMPANHA: copia do catalogo do repo com o opt-in explicito de
# chamadas reais (o default do repositorio continua fail-closed).
CATALOG=${CATALOG:-$REPO/config/models.openrouter.toml}
CAMPAIGN_CATALOG="$OUT/catalog.campaign.toml"
sed 's/^live_requests_enabled = false/live_requests_enabled = true/' "$CATALOG" > "$CAMPAIGN_CATALOG"
if ! grep -q 'live_requests_enabled = true' "$CAMPAIGN_CATALOG"; then
  echo "ERRO: nao foi possivel habilitar live_requests_enabled no catalogo da campanha"
  exit 1
fi

cd "$REPO"
. "$HOME/.cargo/env" 2>/dev/null || true
export CARGO_TARGET_DIR="$TARGET"
export CYCLONEDDS_STATIC=1
export PYTHONPATH="$REPO/baselines/py"
export TESE_REQUIRE_LEDGER=1
set -a
. "$REPO/.env"
. "$HOME/.cache/tese-mcp/db.env"
set +a
export OPENROUTER_API_KEY MCP_DATABASE_URL

echo "== ledger: autorizando campanha $CAMPAIGN ($PROFILE)"
"$PY" -m baselines.ledger authorize --path "$LEDGER" --campaign-id "$CAMPAIGN" \
  --budget-micro-usd "$BUDGET_MICRO" --profile "$PROFILE" --granted-by autor | tail -3

echo "== tools-file do agente (tools/list do servidor MCP real)"
cd "$REPO/baselines/py"
"$PY" -m baselines.tools.make_tools_file \
  --server "$MCP_PY -m baselines.mcp.server --root $SANDBOX" \
  --out "$SANDBOX/tools.json" | tail -2
cd "$REPO"

PIDS=()
cleanup() {
  for p in "${PIDS[@]:-}"; do
    kill "$p" 2>/dev/null || true
  done
}
trap cleanup EXIT

CYCLONE_VER=$(awk '/^name = "cyclonedds"$/{getline; gsub(/"/, "", $3); print $3; exit}' "$REPO/Cargo.lock" 2>/dev/null || echo "unknown")
echo "== config: profile=$BIN_PROFILE engine=$AGENT_ENGINE tool_concurrency=$TOOL_CONCURRENCY cyclonedds=$CYCLONE_VER domain=$DOMAIN"

echo "== policy-engine (dominio $DOMAIN)"
"$BIN_DIR/policy-engine" --dds-domain "$DOMAIN" \
  --policy-file "$REPO/crates/policy-engine/policies.json" \
  --republish-interval-secs 30 > "$OUT/policy-engine.log" 2>&1 &
PIDS+=($!)
sleep 6

echo "== mcp-gateway (cliente MCP real)"
"$BIN_DIR/mcp-gateway" --dds-domain "$DOMAIN" \
  --mcp-server "$MCP_PY" --mcp-server-arg -m \
  --mcp-server-arg baselines.mcp.server \
  --mcp-server-arg --root --mcp-server-arg "$SANDBOX" \
  --mcp-call-timeout-ms 60000 > "$OUT/mcp-gateway.log" 2>&1 &
PIDS+=($!)
sleep 6

if [ "$AGENT_ENGINE" = "dds-gateway" ]; then
  echo "== llm-gateway (Cloud Inference Plane DDS-First)"
  "$BIN_DIR/llm-gateway" --gateway-id llm-gw-camp --dds-domain "$DOMAIN" \
    --catalog "$CAMPAIGN_CATALOG" --env-file "$REPO/.env" \
    --allow-paid-api --budget-micro-usd 5000000 \
    --timeout-ms "$CLOUD_TIMEOUT_MS" \
    --ledger "$LEDGER" --campaign-id "$CAMPAIGN" --ledger-profile "$PROFILE" \
    > "$OUT/llm-gateway.log" 2>&1 &
  PIDS+=($!)
  sleep 6
fi

echo "== agente camp-a1 (engine=$AGENT_ENGINE tool_concurrency=$TOOL_CONCURRENCY timeout_ms=$CLOUD_TIMEOUT_MS + ledger)"
AGENT_ARGS=(
  --agent-id camp-a1 --dds-domain "$DOMAIN" --engine "$AGENT_ENGINE"
  --slots 4
  --cloud-timeout-ms "$CLOUD_TIMEOUT_MS"
  --tools-file "$SANDBOX/tools.json" --tool-max-turns "$TOOL_MAX_TURNS"
  --tool-call-timeout-ms 60000 --tool-concurrency "$TOOL_CONCURRENCY"
  --telemetry-jsonl "$OUT/agent-telemetry.jsonl"
  --tool-telemetry-jsonl "$OUT/agent-tools.jsonl"
)
if [ "$AGENT_ENGINE" = "cloud" ]; then
  AGENT_ARGS+=(
    --allow-paid-api --cloud-budget-microusd 5000000
    --env-file "$REPO/.env"
    --ledger "$LEDGER" --campaign-id "$CAMPAIGN" --ledger-profile "$PROFILE"
  )
fi
"$BIN_DIR/agent" "${AGENT_ARGS[@]}" > "$OUT/agent.log" 2>&1 &
PIDS+=($!)
sleep 10

echo "== driver ($SYSTEMS / $SCENARIO / $DDS_MODE)"
cd "$REPO/baselines/py"
"$PY" -m baselines.driver --systems "$SYSTEMS" --scenario "$SCENARIO" \
  --runs "$RUNS" --warmup "$WARMUP" --case "$CASE" \
  --cases "$REPO/baselines/py/baselines/fixtures/cases_real.jsonl" \
  --prompts-dir "$REPO/baselines/py/baselines/prompts/real" \
  --provider openrouter --tier "$TIER" --model "$MODEL" \
  --allow-paid-api --budget-microusd 5000000 --max-tokens "$MAX_TOKENS" \
  --catalog "$CAMPAIGN_CATALOG" \
  --mcp-server-python "$MCP_PY" --mcp-root "$SANDBOX" \
  --tool-max-turns "$TOOL_MAX_TURNS" \
  --ledger "$LEDGER" --campaign-id "$CAMPAIGN" --ledger-profile "$PROFILE" \
  --dds-mode "$DDS_MODE" --dds-planner "$DDS_PLANNER" \
  --dds-bin "$BIN_DIR/submit-one" --luna-run-bin "$BIN_DIR/luna-run" \
  --dds-domain "$DOMAIN" --dds-timeout-s "$DDS_TIMEOUT_S" \
  --dds-tools-file "$SANDBOX/tools.json" \
  --dds-agent-telemetry "$OUT/agent-telemetry.jsonl" \
  --out "$OUT" 2>&1 | tail -40

echo "== ledger: saldo"
"$PY" -m baselines.ledger status --path "$LEDGER" --campaign-id "$CAMPAIGN"
echo "== fim: $OUT"
