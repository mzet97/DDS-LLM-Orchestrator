#!/usr/bin/env bash
# T-914-22 (VM .63, --release, dominio 231): Repouso e retomada do Studio + WaitSet (PREREG_T914.md §2).
#   t12_studio_rel.sh
# Executa (binarios --release em $R/bin/t12-studio-rel/):
#   1. studio-noded sem DDS: 30 s estabilizacao + 3 janelas de 60 s + tempo SIGTERM
#   2. studio-noded com DDS (dom 231, 0 streams): 30 s estabilizacao + 3 janelas de 60 s + tempo SIGTERM
#   3. waitset_backlog_probe modo `vazio` (0 streams, 60 s x 3): CPU, wakeups, 1a entrega, desligamento
#   4. waitset_backlog_probe modo `ocioso` (1 stream ocioso, 60 s x 3): CPU, wakeups, 1a entrega, desligamento
source "${R914:-$HOME/dds-e2-2026-12-21}/scripts/lib914.sh"
DOM=231
SBIN="$R/bin/t12-studio-rel/studio-noded"
PBIN="$R/bin/t12-studio-rel/probe"
[ -x "$SBIN" ] && [ -x "$PBIN" ] || { echo "falta $SBIN ou $PBIN"; exit 3; }

manifest_begin "$DOM" "T-914-22 repouso e retomada em release (Studio sem/com DDS + sonda 0 e 1 stream, 3x60s)"
manifest_src "$R/ws-dev"
manifest_bin "$SBIN" "$PBIN"
S="$RUN/summary.txt"; : > "$S"

cpu_threads() {
  local t
  for t in /proc/"$1"/task/*; do
    [ -r "$t/stat" ] || continue
    sed 's/.*) //' "$t/stat" 2>/dev/null \
      | awk -v tid="${t##*/}" -v nome="$(cat "$t/comm" 2>/dev/null)" '{print tid, nome, $12+$13}'
  done
}
cpu_total() { cpu_threads "$1" | awk '{s+=$3} END{print s+0}'; }
ctxt() {
  local t v s=0
  for t in /proc/"$1"/task/*/status; do
    [ -r "$t" ] || continue
    v=$(awk '/^(voluntary|nonvoluntary)_ctxt_switches/{s+=$2} END{print s+0}' "$t" 2>/dev/null)
    s=$((s + v))
  done
  echo "$s"
}
agora() { date +%s.%N; }
hz=$(getconf CLK_TCK)

run_studio() {
  local cond="$1"
  local D="$RUN/studio_${cond}"; mkdir -p "$D"
  local env_=(STUDIO_NODE_BIND=127.0.0.1 STUDIO_NODE_PORT=14318 STUDIO_NODE_DB="$D/nodo.db")
  [ "$cond" = dds_zero ] && env_+=(STUDIO_NODE_DDS_DOMAIN="$DOM")
  env "${env_[@]}" RUST_LOG=info "$SBIN" > "$D/studio_log.txt" 2>&1 &
  local pid=$!; echo "$pid" >> "$PIDS"
  sleep 30   # 30 s de estabilizacao (PREREG_T914.md §2)
  if ! kill -0 "$pid" 2>/dev/null; then
    echo "STUDIO $cond: processo caiu durante estabilizacao" | tee -a "$S"
    return
  fi
  for i in 1 2 3; do
    local a ca ta b cb tb
    a=$(cpu_total "$pid"); ca=$(ctxt "$pid"); ta=$(agora)
    sleep 60
    b=$(cpu_total "$pid"); cb=$(ctxt "$pid"); tb=$(agora)
    cpu_threads "$pid" > "$D/threads_j${i}.txt"
    echo "STUDIO $cond j=$i cpu=$(awk -v a="$a" -v b="$b" -v t0="$ta" -v t1="$tb" -v hz="$hz" 'BEGIN{d=(b-a)/hz; w=t1-t0; printf "%.3fs/%.2fs(%.3f%%)", d, w, 100*d/w}') ctxt=$(awk -v a="$ca" -v b="$cb" -v t0="$ta" -v t1="$tb" 'BEGIN{w=t1-t0; printf "%d(%.1f/s)", b-a, (b-a)/w}')" | tee -a "$S"
  done
  local t0 t1 rc
  t0=$(agora); kill -TERM "$pid" 2>/dev/null; wait "$pid"; rc=$?; t1=$(agora)
  echo "STUDIO $cond shutdown: rc=$rc em $(awk -v a="$t0" -v b="$t1" 'BEGIN{printf "%.3fs", b-a}') (SIGTERM)" | tee -a "$S"
}

run_probe() {
  local modo="$1" rep="$2"
  local D="$RUN/probe_${modo}_j${rep}"; mkdir -p "$D"
  "$PBIN" "$DOM" 60000 "$modo" > "$D/probe_out.txt" 2> "$D/probe_err.txt" &
  local pid=$!; echo "$pid" >> "$PIDS"
  sleep 2
  local a ca ta b cb tb
  a=$(cpu_total "$pid"); ca=$(ctxt "$pid"); ta=$(agora)
  sleep 57.5
  b=$(cpu_total "$pid"); cb=$(ctxt "$pid"); tb=$(agora)
  cpu_threads "$pid" > "$D/threads.txt"
  wait "$pid"; local rc=$?
  local linha; linha=$(grep "waitset_backlog_probe" "$D/probe_out.txt" | tail -1)
  echo "PROBE $modo j=$rep rc=$rc cpu=$(awk -v a="$a" -v b="$b" -v t0="$ta" -v t1="$tb" -v hz="$hz" 'BEGIN{d=(b-a)/hz; w=t1-t0; printf "%.3fs/%.2fs(%.3f%%)", d, w, 100*d/w}') ctxt=$(awk -v a="$ca" -v b="$cb" -v t0="$ta" -v t1="$tb" 'BEGIN{w=t1-t0; printf "%d(%.1f/s)", b-a, (b-a)/w}') | ${linha#\[waitset_backlog_probe\] }" | tee -a "$S"
}

run_studio sem_dds
run_studio dds_zero
for j in 1 2 3; do run_probe vazio "$j"; done
for j in 1 2 3; do run_probe ocioso "$j"; done

manifest_end 0 "T-914-22 studio_rel concluido"
