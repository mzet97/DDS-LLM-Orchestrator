#!/usr/bin/env bash
# Roda um benchmark Criterion de uma árvore num alvo próprio (release) e deixa
# o log em runs/<label>/bench.log. Baseline nomeada: o Criterion sobrescreve a
# baseline `base` — usar sempre `--save-baseline <nome>` (controle) ou
# `--baseline <nome>` (candidato), nunca as duas juntas.
#   bench914.sh <arvore> <alvo> <bench> [args do Criterion...]
# Ex.: bench914.sh ws-dev bench cache_hotpath --save-baseline ctrl_9a0ffc9
#      bench914.sh ws-dev bench cache_hotpath --baseline ctrl_9a0ffc9
source "${R914:-$HOME/dds-e2-2026-12-21}/scripts/lib914.sh"
tree="${1:?arvore}"; tgt="${2:?alvo}"; bench="${3:?bench}"; shift 3
export CARGO_TARGET_DIR="$R/target/$tgt"
manifest_begin - "cargo bench $bench (release) em $tree: $*"
manifest_src "$R/$tree"
cd "$R/$tree" || { manifest_end 3 "arvore $tree ausente"; exit 3; }
[ -z "$(git status --porcelain)" ] || { git status --porcelain | head -5; manifest_end 5 "arvore com alteracoes; so bench em commit limpo"; exit 5; }
echo "rustc_na_arvore=$(rustc -vV | sed -n 1p)" >> "$RUN/manifest.txt"
s=$(date +%s)
cargo bench --locked -p dds-dataspace --bench "$bench" -- "$@" > "$RUN/bench.log" 2>&1
rc=$?
echo "BENCH rc=$rc em $(( $(date +%s) - s )) s" | tee -a "$RUN/bench.log"
# Uma linha por benchmark: nome, tempo mediano e throughput, sem o ruído do Criterion.
grep -E "^(topic_caches|write_loan|cache|dhat)[^ ]*|time:|thrpt:" "$RUN/bench.log" | paste - - 2>/dev/null | head -n 40
grep -E "time:|thrpt:" "$RUN/bench.log" | head -n 40
manifest_end "$rc" "BENCH $bench rc=$rc"
