#!/usr/bin/env bash
# Pares agent --engine mock x dds-bench (E2, closed-loop), um de cada vez, no
# dominio 231. Cada par abre participantes DDS: so pelo coordenador da LAN.
#   t01_run.sh <arvore> <alvo> "<casos>" [VAR=VALOR ...]
# casos = "workers:duracao_s:modo" separados por espaco; modo = shared|per-worker.
# O agente usa --slots igual ao numero de workers. Os VAR=VALOR vao para os dois
# processos (instrumentacao opt-in); as variaves de prazo do review ficam limpas.
source "${R914:-$HOME/dds-e2-2026-12-21}/scripts/lib914.sh"
tree="${1:?arvore}"; tgt="${2:?alvo}"; cases="${3:?casos}"; shift 3
BIN="$R/target/$tgt/debug"
DOM=231
# As variantes de capacidade misturam binarios de arvores diferentes:
# AGENT_BIN=, BENCH_BIN= (caminhos) e AGENT_SRC=, BENCH_SRC= (arvores, para o
# manifest) entram como argumentos VAR=VALOR e valem so para o executor.
for kv in "$@"; do
  case "$kv" in
    AGENT_BIN=*|BENCH_BIN=*|AGENT_SRC=*|BENCH_SRC=*) export "$kv" ;;
  esac
done
ABIN="${AGENT_BIN:-$BIN/agent}"
BBIN="${BENCH_BIN:-$BIN/dds-bench}"
manifest_begin "$DOM" "pares E2 em $tree casos=[$cases] env=[$*] agent=$ABIN bench=$BBIN"
manifest_src "$R/$tree"
[ -n "${AGENT_SRC:-}" ] && manifest_src "$AGENT_SRC"
[ -n "${BENCH_SRC:-}" ] && manifest_src "$BENCH_SRC"
manifest_bin "$ABIN" "$BBIN"
unset AGENT_FINAL_WRITE_ACK_TIMEOUT_MS AGENT_CONFIRM_DELAY_MS WRITER_POOL_SKIP_CLOSED_ACK
S="$RUN/summary.txt"; : > "$S"
echo "HEAD=$(git -C "$R/$tree" rev-parse --short HEAD) difflinhas=$(git -C "$R/$tree" diff HEAD | wc -l) env='$*' dominio=$DOM" | tee -a "$S"
clk=$(getconf CLK_TCK)
cpu_s() { awk '{print ($14+$15)/'"$clk"'}' "/proc/$1/stat" 2>/dev/null || echo 0; }
rss_kb() { awk '/VmRSS/{print $2}' "/proc/$1/status" 2>/dev/null || echo 0; }

for c in $cases; do
  IFS=: read -r w d mode <<< "$c"
  w="${w#w}"; d="${d#d}"   # aceita "64:12:shared", "w64:d12:shared"
  [[ "$w" =~ ^[0-9]+$ && "$d" =~ ^[0-9]+$ && ( "$mode" = shared || "$mode" = per-worker ) ]] \
    || { echo "RUN $c: caso invalido" | tee -a "$S"; continue; }
  sub="w${w}_d${d}_${mode}"; D="$RUN/$sub"; mkdir -p "$D"
  env "$@" RUST_LOG=info "$ABIN" --engine mock --dds-domain "$DOM" --slots "$w" > "$D/agent.log" 2>&1 &
  apid=$!
  for _ in $(seq 1 60); do
    grep -q "claim loop iniciado" "$D/agent.log" 2>/dev/null && break
    kill -0 "$apid" 2>/dev/null || break
    sleep 0.5
  done
  if ! grep -q "claim loop iniciado" "$D/agent.log"; then
    echo "RUN $sub: agente nao ficou pronto (rc=$(wait "$apid"; echo $?))" | tee -a "$S"
    continue
  fi
  sleep 1
  t0=$(date +%s.%N)
  env "$@" RUST_LOG=info timeout -k 10 $((d + 75)) "$BBIN" --scenario E2 --domain "$DOM" \
    --workers "$w" --tasks-reader "$mode" --duration "$d" --timeout-ms 30000 --seed 7 \
    --out "$D" > "$D/bench.log" 2>&1 &
  bpid=$!
  cbpid=""
  echo "t_s,agent_cpu_s,agent_rss_kb,bench_cpu_s,bench_rss_kb" > "$D/res.csv"
  while kill -0 "$bpid" 2>/dev/null; do
    [ -z "$cbpid" ] && cbpid=$(pgrep -P "$bpid" | head -1)
    echo "$(echo "$(date +%s.%N) - $t0" | bc),$(cpu_s "$apid"),$(rss_kb "$apid"),$(cpu_s "${cbpid:-0}"),$(rss_kb "${cbpid:-0}")" >> "$D/res.csv"
    sleep 0.5
  done
  wait "$bpid"; brc=$?
  wall=$(echo "$(date +%s.%N) - $t0" | bc)
  kill -TERM "$apid" 2>/dev/null; wait "$apid" 2>/dev/null; arc=$?
  line=$(grep "submetidas=" "$D/bench.log" | tail -n 1 | cut -c1-230)
  fin=$(grep -o "agente encerrado.*" "$D/agent.log" | tail -n 1 | sed 's/\x1b\[[0-9;]*m//g' | cut -c1-130)
  echo "RUN $sub: bench_rc=$brc agent_rc=$arc parede=${wall}s | $line | $fin" | tee -a "$S"
done
manifest_end 0 "$(grep -c '^RUN' "$S") pares"
