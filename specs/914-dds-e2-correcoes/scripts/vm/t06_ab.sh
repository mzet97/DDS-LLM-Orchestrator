#!/usr/bin/env bash
# Medicao T06 (instrumento): E2 (per-worker/shared x status/stream),
# E4 (arm static/QoS_Critical x serialized/open) e E5 em uma unica fila DDS.
#   t06_ab.sh <arvore> <alvo> <debug|release>
source "${R914:-$HOME/dds-e2-2026-12-21}/scripts/lib914.sh"
tree="${1:?arvore}"; tgt="${2:?alvo}"; prof="${3:?debug|release}"
BIN="$R/target/$tgt/$prof"
DOM=231
ABIN="$BIN/agent"
BBIN="$BIN/dds-bench"
manifest_begin "$DOM" "T06 A/B modos E2/E4/E5 em $tree ($prof)"
manifest_src "$R/$tree"
manifest_bin "$ABIN" "$BBIN"
unset AGENT_FINAL_WRITE_ACK_TIMEOUT_MS AGENT_CONFIRM_DELAY_MS WRITER_POOL_SKIP_CLOSED_ACK
S="$RUN/summary.txt"; : > "$S"
echo "HEAD=$(git -C "$R/$tree" rev-parse --short HEAD) difflinhas=$(git -C "$R/$tree" diff HEAD | wc -l) prof=$prof dominio=$DOM" | tee -a "$S"
clk=$(getconf CLK_TCK)
cpu_s() { awk '{print ($14+$15)/'"$clk"'}' "/proc/$1/stat" 2>/dev/null || echo 0; }
rss_kb() { awk '/VmRSS/{print $2}' "/proc/$1/status" 2>/dev/null || echo 0; }

run_case() {
  local name="$1" slots="$2"; shift 2
  local D="$RUN/$name"; mkdir -p "$D"
  RUST_LOG=info "$ABIN" --engine mock --dds-domain "$DOM" --slots "$slots" > "$D/agent.log" 2>&1 &
  local apid=$!
  for _ in $(seq 1 60); do
    grep -q "claim loop iniciado" "$D/agent.log" 2>/dev/null && break
    kill -0 "$apid" 2>/dev/null || break
    sleep 0.5
  done
  if ! grep -q "claim loop iniciado" "$D/agent.log"; then
    echo "RUN $name: agente falhou" | tee -a "$S"
    kill -TERM "$apid" 2>/dev/null; wait "$apid" 2>/dev/null
    return
  fi
  sleep 1
  local t0; t0=$(date +%s.%N)
  BENCH_STATS_EVERY_MS=2000 RUST_LOG=info timeout -k 10 90 "$BBIN" --domain "$DOM" --timeout-ms 30000 --seed 7 --out "$D" "$@" > "$D/bench.log" 2>&1 &
  local bpid=$! cbpid=""
  echo "t_s,agent_cpu_s,agent_rss_kb,bench_cpu_s,bench_rss_kb" > "$D/res.csv"
  while kill -0 "$bpid" 2>/dev/null; do
    [ -z "$cbpid" ] && cbpid=$(pgrep -P "$bpid" | head -1)
    echo "$(echo "$(date +%s.%N) - $t0" | bc),$(cpu_s "$apid"),$(rss_kb "$apid"),$(cpu_s "${cbpid:-0}"),$(rss_kb "${cbpid:-0}")" >> "$D/res.csv"
    sleep 0.5
  done
  wait "$bpid"; local brc=$?
  local wall; wall=$(echo "$(date +%s.%N) - $t0" | bc)
  kill -TERM "$apid" 2>/dev/null; wait "$apid" 2>/dev/null; local arc=$?
  local line; line=$(grep "submetidas=" "$D/bench.log" | tail -n 1)
  local cpu_a cpu_b rss_a rss_b
  cpu_a=$(awk -F, 'NR>1 && $2+0>m{m=$2+0} END{printf "%.2f", m+0}' "$D/res.csv")
  rss_a=$(awk -F, 'NR>1 && $3+0>m{m=$3+0} END{printf "%.0f", m+0}' "$D/res.csv")
  cpu_b=$(awk -F, 'NR>1 && $4+0>m{m=$4+0} END{printf "%.2f", m+0}' "$D/res.csv")
  rss_b=$(awk -F, 'NR>1 && $5+0>m{m=$5+0} END{printf "%.0f", m+0}' "$D/res.csv")
  echo "RUN $name: bench_rc=$brc agent_rc=$arc wall=${wall}s agent_cpu=${cpu_a}s bench_cpu=${cpu_b}s agent_rss=${rss_a}kB bench_rss=${rss_b}kB | $line" | tee -a "$S"
}

# 1. E2: 64 workers, 12 s — per-worker vs shared (status) e stream (saida completa)
run_case e2_w64_per_worker_status 64 --scenario E2 --workers 64 --tasks-reader per-worker --e2-observe status --duration 12
run_case e2_w64_shared_status     64 --scenario E2 --workers 64 --tasks-reader shared     --e2-observe status --duration 12
run_case e2_w64_stream            64 --scenario E2 --workers 64 --e2-observe stream --duration 12

# 2. E4: arm static (tprio=1) vs QoS_Critical (tprio=2), serialized vs open
run_case e4_static_serialized     16 --scenario E4 --arm static       --e4-arrival serialized --duration 8
run_case e4_critical_open         16 --scenario E4 --arm QoS_Critical --e4-arrival open --e4-max-inflight 16 --duration 8

# 3. E5: streaming com finished_at_ns no evento terminal
run_case e5_streaming              8 --scenario E5 --duration 8

manifest_end 0 "$(grep -c '^RUN' "$S") casos"
