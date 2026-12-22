#!/usr/bin/env bash
# T-914-22 (VM .62, --release, dominio 231): Matriz de medicao completa do PREREG_T914.md §2-§3.
#   t12_matrix.sh
# Executa:
#   1. A/B principal: 16/64/128 workers, 12 s, shared, 5 pares alternados (agent 993c269 vs HEAD,
#      mesmo instrumento dds-bench HEAD v2) + 3 controles ponta-a-ponta (agent 993c269 + bench 993c269).
#   2. Sustentado: 64 e 128 workers em shared, 95 s medidos (>= 90 s e >= 10 mil IDs distintos por nivel).
#   3. Sobrecarga e falha: recusa controlada (cap=16), leitor lento (SIGSTOP 10 s), prazo vencido,
#      kill -9 + reinicio do agente do ensaio, e ack final de 1 ms em modo stream.
source "${R914:-$HOME/dds-e2-2026-12-21}/scripts/lib914.sh"
DOM=231
CAND="$R/target/rel/release"
CTRL="$R/target/rel-ctrl/release"

manifest_begin "$DOM" "T-914-22 matriz release: A/B 5 pares (16/64/128), sustentado 95s (64/128), sobrecarga e falha"
manifest_src "$R/ws-dev"
echo "ctrl_head=$(git -C "$R/ws" rev-parse HEAD 2>/dev/null)" >> "$RUN/manifest.txt"
manifest_bin "$CAND/agent" "$CAND/dds-bench" "$CAND/orchestrator" "$CTRL/agent" "$CTRL/dds-bench"
unset AGENT_FINAL_WRITE_ACK_TIMEOUT_MS AGENT_CONFIRM_DELAY_MS AGENT_CLAIM_JITTER_MS WRITER_POOL_SKIP_CLOSED_ACK DDS_MAX_TASKS_IN_CACHE DDS_CACHE_STATS_EVERY_MS

S="$RUN/summary.txt"; : > "$S"
clk=$(getconf CLK_TCK)
cpu_s() { awk '{print ($14+$15)/'"$clk"'}' "/proc/$1/stat" 2>/dev/null || echo 0; }
rss_kb() { awk '/VmRSS/{print $2}' "/proc/$1/status" 2>/dev/null || echo 0; }

wait_agent() {
  local log="$1" pid="$2"
  for _ in $(seq 1 60); do
    grep -q "claim loop iniciado" "$log" 2>/dev/null && return 0
    kill -0 "$pid" 2>/dev/null || return 1
    sleep 0.25
  done
  return 1
}

run_e2() {
  local name="$1" abin="$2" bbin="$3" w="$4" dur="$5" seed="$6" tout_ms="$7" sample_s="$8"; shift 8
  local D="$RUN/$name"; mkdir -p "$D"
  env "$@" RUST_LOG=info "$abin" --engine mock --dds-domain "$DOM" --slots "$w" > "$D/agent.log" 2>&1 &
  local apid=$!
  echo "$apid" >> "$PIDS"
  if ! wait_agent "$D/agent.log" "$apid"; then
    echo "RUN $name: agente falhou" | tee -a "$S"
    kill -TERM "$apid" 2>/dev/null; wait "$apid" 2>/dev/null
    return
  fi
  sleep 1
  local t0; t0=$(date +%s.%N)
  local ext_to=$((dur + 90))
  env "$@" RUST_LOG=info timeout -k 10 "$ext_to" "$bbin" --scenario E2 --domain "$DOM" \
    --workers "$w" --tasks-reader shared --duration "$dur" --timeout-ms "$tout_ms" --seed "$seed" \
    --out "$D" > "$D/bench.log" 2>&1 &
  local bpid=$! cbpid=""
  echo "$bpid" >> "$PIDS"
  echo "t_s,agent_cpu_s,agent_rss_kb,bench_cpu_s,bench_rss_kb" > "$D/res.csv"
  while kill -0 "$bpid" 2>/dev/null; do
    [ -z "$cbpid" ] && cbpid=$(pgrep -P "$bpid" | head -1)
    echo "$(echo "$(date +%s.%N) - $t0" | bc),$(cpu_s "$apid"),$(rss_kb "$apid"),$(cpu_s "${cbpid:-0}"),$(rss_kb "${cbpid:-0}")" >> "$D/res.csv"
    sleep "$sample_s"
  done
  wait "$bpid"; local brc=$?
  local wall; wall=$(echo "$(date +%s.%N) - $t0" | bc)
  kill -TERM "$apid" 2>/dev/null; wait "$apid" 2>/dev/null; local arc=$?
  local line; line=$(grep "submetidas=" "$D/bench.log" | tail -n 1 | cut -c1-240)
  local cpu_a rss_a cpu_b rss_b
  cpu_a=$(awk -F, 'NR>1 && $2+0>m{m=$2+0} END{printf "%.2f", m+0}' "$D/res.csv")
  rss_a=$(awk -F, 'NR>1 && $3+0>m{m=$3+0} END{printf "%.0f", m+0}' "$D/res.csv")
  cpu_b=$(awk -F, 'NR>1 && $4+0>m{m=$4+0} END{printf "%.2f", m+0}' "$D/res.csv")
  rss_b=$(awk -F, 'NR>1 && $5+0>m{m=$5+0} END{printf "%.0f", m+0}' "$D/res.csv")
  echo "RUN $name: bench_rc=$brc agent_rc=$arc wall=${wall}s acpu=${cpu_a}s arss=${rss_a}kB bcpu=${cpu_b}s brss=${rss_b}kB | $line" | tee -a "$S"
}

# ============================================================================
# 1. A/B PRINCIPAL: 16, 64 e 128 workers x 12 s, 5 pares alternados (mesmo dds-bench v2)
# ============================================================================
for w in 16 64 128; do
  for r in 1 2 3 4 5; do
    seed=$((1000 + w + r))
    if [ $((r % 2)) -eq 1 ]; then
      run_e2 "ab_w${w}_r${r}_ctrl" "$CTRL/agent" "$CAND/dds-bench" "$w" 12 "$seed" 30000 0.5
      run_e2 "ab_w${w}_r${r}_cand" "$CAND/agent" "$CAND/dds-bench" "$w" 12 "$seed" 30000 0.5
    else
      run_e2 "ab_w${w}_r${r}_cand" "$CAND/agent" "$CAND/dds-bench" "$w" 12 "$seed" 30000 0.5
      run_e2 "ab_w${w}_r${r}_ctrl" "$CTRL/agent" "$CAND/dds-bench" "$w" 12 "$seed" 30000 0.5
    fi
  done
  # Controle ponta-a-ponta 993c269 (agent + dds-bench de 993c269) em release
  run_e2 "ab_w${w}_ctrl_full" "$CTRL/agent" "$CTRL/dds-bench" "$w" 12 $((2000 + w)) 30000 0.5
done

# ============================================================================
# 2. SUSTENTADO: 64 e 128 workers em shared, 95 s medidos (>= 90 s e >= 10k IDs)
# ============================================================================
run_e2 "sust_w64_d95"  "$CAND/agent" "$CAND/dds-bench" 64  95 77 30000 1.0 DDS_CACHE_STATS_EVERY_MS=10000
run_e2 "sust_w128_d95" "$CAND/agent" "$CAND/dds-bench" 128 95 78 30000 1.0 DDS_CACHE_STATS_EVERY_MS=10000

# ============================================================================
# 3. SOBRECARGA E FALHA
# ============================================================================

# 3a. Recusa controlada (capacidade minima forcada = 16 ativas com 64 workers)
run_e2 "ov_cap_reject" "$CAND/agent" "$CAND/dds-bench" 64 6 81 5000 0.5 \
  DDS_MAX_TASKS_IN_CACHE=16 DDS_CACHE_STATS_EVERY_MS=1000

# 3b. Leitor lento: pausa o processo dds-bench por 10 s (SIGSTOP -> SIGCONT)
{
  D="$RUN/ov_slow_reader"; mkdir -p "$D"
  RUST_LOG=info "$CAND/agent" --engine mock --dds-domain "$DOM" --slots 16 > "$D/agent.log" 2>&1 &
  apid=$!; echo "$apid" >> "$PIDS"
  if wait_agent "$D/agent.log" "$apid"; then
    sleep 1
    t0=$(date +%s.%N)
    RUST_LOG=info timeout -k 10 90 "$CAND/dds-bench" --scenario E2 --domain "$DOM" \
      --workers 16 --tasks-reader shared --duration 18 --timeout-ms 30000 --seed 82 \
      --out "$D" > "$D/bench.log" 2>&1 &
    bpid=$!; echo "$bpid" >> "$PIDS"
    sleep 5
    cbpid=$(pgrep -P "$bpid" | head -1)
    [ -n "$cbpid" ] && kill -STOP "$cbpid" 2>/dev/null && echo "SIGSTOP enviado ao bench pid=$cbpid em t=5s" >> "$D/pause.txt"
    sleep 10
    [ -n "$cbpid" ] && kill -CONT "$cbpid" 2>/dev/null && echo "SIGCONT enviado ao bench pid=$cbpid em t=15s" >> "$D/pause.txt"
    wait "$bpid"; brc=$?
    wall=$(echo "$(date +%s.%N) - $t0" | bc)
    kill -TERM "$apid" 2>/dev/null; wait "$apid" 2>/dev/null; arc=$?
    line=$(grep "submetidas=" "$D/bench.log" | tail -n 1 | cut -c1-240)
    echo "RUN ov_slow_reader: bench_rc=$brc agent_rc=$arc wall=${wall}s | $line" | tee -a "$S"
  else
    echo "RUN ov_slow_reader: agente falhou" | tee -a "$S"
    kill -TERM "$apid" 2>/dev/null; wait "$apid" 2>/dev/null
  fi
}

# 3c. Prazo vencido (PENDING sem agente, orchestrator ativo)
{
  D="$RUN/ov_deadline_expired"; mkdir -p "$D"
  RUST_LOG=info "$CAND/orchestrator" --dds-domain "$DOM" --port 0 \
    --agents-stale-after-ms 4000 --registry-interval-ms 1000 > "$D/orch.log" 2>&1 &
  opid=$!; echo "$opid" >> "$PIDS"
  sleep 1.5
  t0=$(date +%s.%N)
  RUST_LOG=info timeout -k 10 45 "$CAND/dds-bench" --scenario E2 --domain "$DOM" \
    --workers 4 --tasks-reader shared --duration 4 --timeout-ms 3000 --seed 83 \
    --out "$D" > "$D/bench.log" 2>&1
  brc=$?
  sleep 4   # deixa o reaper do orchestrator expirar os ultimos PENDINGs
  wall=$(echo "$(date +%s.%N) - $t0" | bc)
  kill -TERM "$opid" 2>/dev/null; wait "$opid" 2>/dev/null; orc=$?
  exp_cnt=$(grep -c "DEADLINE_EXCEEDED" "$D/orch.log" 2>/dev/null || echo 0)
  line=$(grep "submetidas=" "$D/bench.log" | tail -n 1 | cut -c1-240)
  echo "RUN ov_deadline_expired: bench_rc=$brc orch_rc=$orc wall=${wall}s orch_expired_logs=$exp_cnt | $line" | tee -a "$S"
}

# 3d. Dono interrompido (kill -9 do agente 1 + reinicio do agente 2 com orchestrator)
{
  D="$RUN/ov_kill9_restart"; mkdir -p "$D"
  RUST_LOG=info "$CAND/orchestrator" --dds-domain "$DOM" --port 0 \
    --agents-stale-after-ms 3000 --registry-interval-ms 500 > "$D/orch.log" 2>&1 &
  opid=$!; echo "$opid" >> "$PIDS"
  sleep 1
  AGENT_CLAIM_PHASES_LOG=1 RUST_LOG=info "$CAND/agent" --agent-id ov-k9-a1 \
    --engine mock --dds-domain "$DOM" --slots 16 > "$D/agent1.log" 2>&1 &
  apid1=$!; echo "$apid1" >> "$PIDS"
  if wait_agent "$D/agent1.log" "$apid1"; then
    sleep 1
    t0=$(date +%s.%N)
    RUST_LOG=info timeout -k 10 90 "$CAND/dds-bench" --scenario E2 --domain "$DOM" \
      --workers 16 --tasks-reader shared --duration 12 --timeout-ms 30000 --seed 84 \
      --out "$D" > "$D/bench.log" 2>&1 &
    bpid=$!; echo "$bpid" >> "$PIDS"
    sleep 4
    kill -9 "$apid1" 2>/dev/null || true
    sleep 1
    AGENT_CLAIM_PHASES_LOG=1 RUST_LOG=info "$CAND/agent" --agent-id ov-k9-a2 \
      --engine mock --dds-domain "$DOM" --slots 16 > "$D/agent2.log" 2>&1 &
    apid2=$!; echo "$apid2" >> "$PIDS"
    wait_agent "$D/agent2.log" "$apid2" || true
    wait "$bpid"; brc=$?
    wall=$(echo "$(date +%s.%N) - $t0" | bc)
    kill -TERM "$apid2" "$opid" 2>/dev/null || true
    wait "$apid1" "$apid2" "$opid" 2>/dev/null || true
    line=$(grep "submetidas=" "$D/bench.log" | tail -n 1 | cut -c1-240)
    echo "RUN ov_kill9_restart: bench_rc=$brc wall=${wall}s | $line" | tee -a "$S"
  else
    echo "RUN ov_kill9_restart: agent1 falhou" | tee -a "$S"
    kill -TERM "$apid1" "$opid" 2>/dev/null; wait 2>/dev/null
  fi
}

# 3e. Ack final de 1 ms em modo stream (observacao real de TaskOutput + terminal)
{
  D="$RUN/ov_ack_1ms"; mkdir -p "$D"
  AGENT_FINAL_WRITE_ACK_TIMEOUT_MS=1 RUST_LOG=info "$CAND/agent" --engine mock \
    --dds-domain "$DOM" --slots 16 > "$D/agent.log" 2>&1 &
  apid=$!; echo "$apid" >> "$PIDS"
  if wait_agent "$D/agent.log" "$apid"; then
    sleep 1
    t0=$(date +%s.%N)
    RUST_LOG=info timeout -k 10 60 "$CAND/dds-bench" --scenario E2 --domain "$DOM" \
      --workers 16 --tasks-reader shared --e2-observe stream --duration 6 --timeout-ms 15000 --seed 85 \
      --out "$D" > "$D/bench.log" 2>&1
    brc=$?
    wall=$(echo "$(date +%s.%N) - $t0" | bc)
    kill -TERM "$apid" 2>/dev/null; wait "$apid" 2>/dev/null; arc=$?
    line=$(grep "submetidas=" "$D/bench.log" | tail -n 1 | cut -c1-240)
    echo "RUN ov_ack_1ms: bench_rc=$brc agent_rc=$arc wall=${wall}s | $line" | tee -a "$S"
  else
    echo "RUN ov_ack_1ms: agente falhou" | tee -a "$S"
    kill -TERM "$apid" 2>/dev/null; wait "$apid" 2>/dev/null
  fi
}

python3 "$R/scripts/analyze_t12.py" "$RUN" | tee "$RUN/ANALISE_T12.txt"
manifest_end 0 "T-914-22 matriz concluida ($(grep -c '^RUN' "$S") execucoes)"
