#!/usr/bin/env bash
# T07 (T-914-17): A/B em release de AGENT_CONFIRM_DELAY_MS = 50, 25 e 10 ms.
#   t07_ab.sh <arvore> <alvo>
# Executa:
#   A) 1 agente x 64 slots (5 triplas alternadas, 6 s, shared) -> decomposicao das 6 fases
#   B) 3 agentes x 22 slots + AGENT_CLAIM_JITTER_MS=15 (5 triplas alternadas, 6 s, shared)
#      -> disputa simultanea, backlog, atraso variavel controlado, contagem bruta de inicios
#   C) queda do dono (kill -9 no agente 1) com 3 agentes + orchestrator em 50, 25 e 10 ms
source "${R914:-$HOME/dds-e2-2026-12-21}/scripts/lib914.sh"
tree="${1:?arvore}"; tgt="${2:?alvo}"
BIN="$R/target/$tgt/release"
DOM=231
ABIN="$BIN/agent"
BBIN="$BIN/dds-bench"
OBIN="$BIN/orchestrator"
manifest_begin "$DOM" "T07 A/B AGENT_CONFIRM_DELAY_MS 50/25/10 em release ($tree)"
manifest_src "$R/$tree"
manifest_bin "$ABIN" "$BBIN" "$OBIN"
unset AGENT_FINAL_WRITE_ACK_TIMEOUT_MS AGENT_CONFIRM_DELAY_MS AGENT_CLAIM_JITTER_MS WRITER_POOL_SKIP_CLOSED_ACK
S="$RUN/summary.txt"; : > "$S"
echo "HEAD=$(git -C "$R/$tree" rev-parse --short HEAD) difflinhas=$(git -C "$R/$tree" diff HEAD | wc -l) prof=release dominio=$DOM" | tee -a "$S"

wait_agent() {
  local log="$1" pid="$2"
  for _ in $(seq 1 60); do
    grep -q "claim loop iniciado" "$log" 2>/dev/null && return 0
    kill -0 "$pid" 2>/dev/null || return 1
    sleep 0.25
  done
  return 1
}

run_single() {
  local name="$1" delay="$2" seed="$3"
  local D="$RUN/$name"; mkdir -p "$D"
  AGENT_CONFIRM_DELAY_MS="$delay" AGENT_CLAIM_PHASES_LOG=1 RUST_LOG=info \
    "$ABIN" --agent-id "t07-a1" --engine mock --dds-domain "$DOM" --slots 64 > "$D/agent1.log" 2>&1 &
  local apid=$!
  if ! wait_agent "$D/agent1.log" "$apid"; then
    echo "RUN $name: agente falhou" | tee -a "$S"
    kill -TERM "$apid" 2>/dev/null; wait "$apid" 2>/dev/null; return
  fi
  sleep 0.8
  RUST_LOG=info timeout -k 10 60 "$BBIN" --scenario E2 --domain "$DOM" \
    --workers 64 --tasks-reader shared --duration 6 --timeout-ms 15000 --seed "$seed" \
    --out "$D" > "$D/bench.log" 2>&1
  local brc=$?
  kill -TERM "$apid" 2>/dev/null; wait "$apid" 2>/dev/null; local arc=$?
  local line; line=$(grep "submetidas=" "$D/bench.log" | tail -n 1 | cut -c1-200)
  echo "RUN $name: delay=$delay bench_rc=$brc agent_rc=$arc | $line" | tee -a "$S"
}

run_triple() {
  local name="$1" delay="$2" seed="$3" jitter="$4"
  local D="$RUN/$name"; mkdir -p "$D"
  local pids=()
  for i in 1 2 3; do
    AGENT_CONFIRM_DELAY_MS="$delay" AGENT_CLAIM_PHASES_LOG=1 AGENT_CLAIM_JITTER_MS="$jitter" RUST_LOG=info \
      "$ABIN" --agent-id "t07-a$i" --engine mock --dds-domain "$DOM" --slots 22 > "$D/agent${i}.log" 2>&1 &
    pids+=($!)
  done
  for i in 1 2 3; do
    if ! wait_agent "$D/agent${i}.log" "${pids[$((i-1))]}"; then
      echo "RUN $name: agent$i falhou" | tee -a "$S"
      for p in "${pids[@]}"; do kill -TERM "$p" 2>/dev/null; done
      wait 2>/dev/null; return
    fi
  done
  sleep 1.0
  RUST_LOG=info timeout -k 10 60 "$BBIN" --scenario E2 --domain "$DOM" \
    --workers 64 --tasks-reader shared --duration 6 --timeout-ms 15000 --seed "$seed" \
    --out "$D" > "$D/bench.log" 2>&1
  local brc=$?
  for p in "${pids[@]}"; do kill -TERM "$p" 2>/dev/null; done
  for p in "${pids[@]}"; do wait "$p" 2>/dev/null; done
  local line; line=$(grep "submetidas=" "$D/bench.log" | tail -n 1 | cut -c1-200)
  echo "RUN $name: delay=$delay jitter=$jitter bench_rc=$brc | $line" | tee -a "$S"
}

run_kill9() {
  local name="$1" delay="$2"
  local D="$RUN/$name"; mkdir -p "$D"
  RUST_LOG=info "$OBIN" --dds-domain "$DOM" --port 0 --agents-stale-after-ms 4000 --registry-interval-ms 1000 > "$D/orch.log" 2>&1 &
  local opid=$!
  sleep 1.0
  local pids=()
  for i in 1 2 3; do
    AGENT_CONFIRM_DELAY_MS="$delay" AGENT_CLAIM_PHASES_LOG=1 AGENT_CLAIM_JITTER_MS=10 RUST_LOG=info \
      "$ABIN" --agent-id "t07-k$i" --engine mock --dds-domain "$DOM" --slots 8 > "$D/agent${i}.log" 2>&1 &
    pids+=($!)
  done
  for i in 1 2 3; do
    wait_agent "$D/agent${i}.log" "${pids[$((i-1))]}" || true
  done
  sleep 1.0
  RUST_LOG=info timeout -k 10 75 "$BBIN" --scenario E2 --domain "$DOM" \
    --workers 12 --tasks-reader shared --duration 10 --timeout-ms 30000 --seed 17 \
    --out "$D" > "$D/bench.log" 2>&1 &
  local bpid=$!
  sleep 3.0
  kill -9 "${pids[0]}" 2>/dev/null || true
  wait "$bpid"; local brc=$?
  kill -TERM "${pids[1]}" "${pids[2]}" "$opid" 2>/dev/null || true
  wait "${pids[0]}" "${pids[1]}" "${pids[2]}" "$opid" 2>/dev/null || true
  local line; line=$(grep "submetidas=" "$D/bench.log" | tail -n 1 | cut -c1-200)
  echo "RUN $name: delay=$delay kill9=a1 bench_rc=$brc | $line" | tee -a "$S"
}

# 5 triplas alternadas — Parte A (1 agente x 64 slots)
orders=("50 25 10" "25 10 50" "10 50 25" "50 10 25" "25 50 10")
for r in 1 2 3 4 5; do
  for d in ${orders[$((r-1))]}; do
    run_single "a1_r${r}_d${d}" "$d" $((100 + r))
  done
done

# 5 triplas alternadas — Parte B (3 agentes x 22 slots + jitter 15 ms)
for r in 1 2 3 4 5; do
  for d in ${orders[$((r-1))]}; do
    run_triple "a3_r${r}_d${d}" "$d" $((200 + r)) 15
  done
done

# Parte C — queda do dono (kill -9) em 50, 25 e 10 ms
for d in 50 25 10; do
  run_kill9 "k9_d${d}" "$d"
done

python3 "$R/scripts/analyze_t07.py" "$RUN" | tee "$RUN/ANALISE_T07.txt"
manifest_end 0 "$(grep -c '^RUN' "$S") execucoes"
