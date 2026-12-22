#!/usr/bin/env bash
# T05 (T-914-13/14): repouso do `SharedWaitSet` — build das sondas e medida de
# CPU de um processo parado, por janela.
#   t05_914.sh build <antes|depois>            compila a sonda e o studio-noded de
#                                              ws-dev (+wip.patch, aplicado como no
#                                              test914.sh) e copia para $R/bin/t05-<variante>/
#   t05_914.sh probe <antes|depois> <vazio|ocioso|drenado|backlog> <janela_ms>
#   t05_914.sh studio <antes|depois> <sem_dds|dds_zero> <janelas> <segundos>
# `studio` usa SEMPRE o binário de $R/bin/t05-<variante>/studio-noded — o da
# árvore da campanha —, nunca um studio-noded instalado. Condições com DDS abrem
# participante no domínio 231: só pelo coordenador da LAN. A CPU vem de /proc
# (utime+stime de todas as threads do processo); as trocas de contexto, de
# /proc/<pid>/status. A sonda imprime ela mesma os contadores do driver.
source "${R914:-$HOME/dds-e2-2026-12-21}/scripts/lib914.sh"
acao="${1:?build|probe|studio}"

# ticks de CPU (utime+stime) de cada thread do processo: tid, nome, ticks
cpu_threads() {
  local t
  for t in /proc/"$1"/task/*; do
    [ -r "$t/stat" ] || continue
    # o campo 2 (nome) pode ter espaços: corta até o último ')' e renumera
    sed 's/.*) //' "$t/stat" 2>/dev/null \
      | awk -v tid="${t##*/}" -v nome="$(cat "$t/comm" 2>/dev/null)" '{print tid, nome, $12+$13}'
  done
}
# ticks de CPU do processo inteiro
cpu_total() { cpu_threads "$1" | awk '{s+=$3} END{print s+0}'; }
# trocas de contexto voluntárias + involuntárias, de todas as threads (o
# `/proc/<pid>/status` só traz as da thread principal)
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

case "$acao" in
build)
  variante="${2:?antes|depois}"
  tree="$R/ws-dev"
  export CARGO_TARGET_DIR="$R/target/chk" CARGO_PROFILE_DEV_DEBUG=0
  manifest_begin - "build da sonda e do studio-noded ($variante) em ws-dev"
  cd "$tree" || { manifest_end 3 "ws-dev ausente"; exit 3; }
  git reset -q --hard && git clean -fdq
  if [ -s "$R/scripts/wip.patch" ]; then
    git apply --check "$R/scripts/wip.patch" > "$RUN/apply.log" 2>&1 \
      || { cat "$RUN/apply.log"; manifest_end 4 "wip.patch nao aplica"; exit 4; }
    git apply "$R/scripts/wip.patch" && echo "wip.patch aplicado" > "$RUN/apply.log"
  else
    echo "sem wip.patch" > "$RUN/apply.log"
  fi
  manifest_src "$tree"
  echo "rustc_na_arvore=$(rustc -vV | sed -n 1p)" >> "$RUN/manifest.txt"
  s=$(date +%s); rc=0
  cargo build --locked -p dds-dataspace --example waitset_backlog_probe \
    -p studio-node --bin studio-noded --features dds > "$RUN/build.log" 2>&1 || rc=$?
  echo "BUILD debug rc=$rc em $(( $(date +%s) - s )) s" | tee -a "$RUN/build.log"
  [ "$rc" -eq 0 ] || { tail -20 "$RUN/build.log"; manifest_end "$rc" "BUILD debug rc=$rc"; exit "$rc"; }
  destino="$R/bin/t05-$variante"
  mkdir -p "$destino"
  cp "$CARGO_TARGET_DIR/debug/examples/waitset_backlog_probe" "$destino/probe" \
    && cp "$CARGO_TARGET_DIR/debug/studio-noded" "$destino/studio-noded"
  manifest_bin "$destino/probe" "$destino/studio-noded"
  manifest_end 0 "BUILD debug rc=0 binarios em bin/t05-$variante"
  ;;

probe)
  variante="${2:?antes|depois}"; modo="${3:?modo}"; janela="${4:?janela_ms}"
  bin="$R/bin/t05-$variante/probe"
  [ -x "$bin" ] || { echo "falta $bin (t05_914.sh build $variante)"; exit 3; }
  DOM=231
  manifest_begin "$DOM" "sonda do SharedWaitSet ($variante, modo $modo): janela de ${janela} ms"
  manifest_src "$R/ws-dev"; manifest_bin "$bin"
  "$bin" "$DOM" "$janela" "$modo" > "$RUN/probe_out.txt" 2> "$RUN/probe_err.txt" &
  pid=$!; echo "$pid" >> "$PIDS"
  # A janela interna da sonda começa ~0,3 s depois do arranque. Mede por fora
  # de t=2 s até 0,5 s antes do fim dela: tudo dentro da janela interna.
  externo=$(awk -v j="$janela" 'BEGIN{printf "%.3f", (j-2500)/1000}')
  sleep 2
  a=$(cpu_total "$pid"); ca=$(ctxt "$pid"); ta=$(agora)
  sleep "$externo"
  b=$(cpu_total "$pid"); cb=$(ctxt "$pid"); tb=$(agora)
  cpu_threads "$pid" > "$RUN/threads_acumulado.txt"
  wait "$pid"; rc=$?
  hz=$(getconf CLK_TCK)
  linha=$(grep "waitset_backlog_probe" "$RUN/probe_out.txt" | tail -1)
  {
    echo "variante=$variante modo=$modo janela_ms=$janela rc=$rc"
    echo "cpu_processo=$(awk -v a="$a" -v b="$b" -v t0="$ta" -v t1="$tb" -v hz="$hz" 'BEGIN{d=(b-a)/hz; w=t1-t0; printf "%.3fs em %.2fs (%.1f%% de um nucleo)", d, w, 100*d/w}')"
    echo "trocas_contexto=$(awk -v a="$ca" -v b="$cb" -v t0="$ta" -v t1="$tb" 'BEGIN{w=t1-t0; printf "%d em %.2fs (%.0f/s)", b-a, w, (b-a)/w}')"
    echo "threads=$(wc -l < "$RUN/threads_acumulado.txt")"
    echo "sonda: ${linha#\[waitset_backlog_probe\] }"
  } | tee -a "$RUN/summary.txt"
  manifest_end "$rc" "sonda rc=$rc"
  ;;

studio)
  variante="${2:?antes|depois}"; cond="${3:?sem_dds|dds_zero}"; janelas="${4:-3}"; secs="${5:-60}"
  bin="$R/bin/t05-$variante/studio-noded"
  [ -x "$bin" ] || { echo "falta $bin (t05_914.sh build $variante)"; exit 3; }
  dom=-; [ "$cond" = dds_zero ] && dom=231
  manifest_begin "$dom" "studio-node de teste ($variante, $cond): $janelas janelas de $secs s"
  manifest_src "$R/ws-dev"; manifest_bin "$bin"
  env_=(STUDIO_NODE_BIND=127.0.0.1 STUDIO_NODE_PORT=14317 STUDIO_NODE_DB="$RUN/nodo.db")
  [ "$cond" = dds_zero ] && env_+=(STUDIO_NODE_DDS_DOMAIN=231)
  env "${env_[@]}" RUST_LOG=info "$bin" > "$RUN/studio_log.txt" 2>&1 &
  pid=$!; echo "$pid" >> "$PIDS"
  sleep 3   # arranque: participante, discovery, primeiro heartbeat
  kill -0 "$pid" 2>/dev/null || { tail -5 "$RUN/studio_log.txt"; manifest_end 5 "studio-noded nao ficou de pe"; exit 5; }
  hz=$(getconf CLK_TCK)
  : > "$RUN/summary.txt"
  for i in $(seq 1 "$janelas"); do
    a=$(cpu_total "$pid"); ca=$(ctxt "$pid"); ta=$(agora)
    sleep "$secs"
    b=$(cpu_total "$pid"); cb=$(ctxt "$pid"); tb=$(agora)
    cpu_threads "$pid" > "$RUN/threads_j$i.txt"
    {
      echo "janela=$i cpu_processo=$(awk -v a="$a" -v b="$b" -v t0="$ta" -v t1="$tb" -v hz="$hz" 'BEGIN{d=(b-a)/hz; w=t1-t0; printf "%.3fs em %.2fs (%.2f%% de um nucleo)", d, w, 100*d/w}')"
      echo "janela=$i trocas_contexto=$(awk -v a="$ca" -v b="$cb" -v t0="$ta" -v t1="$tb" 'BEGIN{w=t1-t0; printf "%d em %.2fs (%.0f/s)", b-a, w, (b-a)/w}')"
    } | tee -a "$RUN/summary.txt"
  done
  t0=$(agora); kill -TERM "$pid" 2>/dev/null; wait "$pid"; rc=$?; t1=$(agora)
  echo "desligamento: rc=$rc em $(awk -v a="$t0" -v b="$t1" 'BEGIN{printf "%.3fs", b-a}') (SIGTERM)" | tee -a "$RUN/summary.txt"
  manifest_end 0 "$janelas janelas de ${secs}s ($variante, $cond)"
  ;;
*) echo "uso: t05_914.sh build|probe|studio ..."; exit 2 ;;
esac
