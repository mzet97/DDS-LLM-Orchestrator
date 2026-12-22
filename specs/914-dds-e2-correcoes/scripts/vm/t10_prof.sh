#!/usr/bin/env bash
# T10 (T-914-20): profiling Criterion (cache_hotpath, cache_hasher, write_loan)
# e DHAT (dhat_cache_profile) comparando ws (993c269) vs ws-dev na VM .62.
#   t10_prof.sh [baseline|cand]
source "${R914:-$HOME/dds-e2-2026-12-21}/scripts/lib914.sh"
mode="${1:-baseline}"
export PATH="$HOME/.cargo/bin:$PATH"
export CYCLONEDDS_STATIC=1 CARGO_INCREMENTAL=0
export CARGO_TARGET_DIR="$R/target/bench"
manifest_begin 63 "T10 profiling ($mode): Criterion cache_hotpath/cache_hasher/write_loan + DHAT"
manifest_src "$R/ws"
manifest_src "$R/ws-dev"
S="$RUN/summary.txt"; : > "$S"

run_b() {
  local name="$1" dir="$2"; shift 2
  local log="$RUN/${name}.log" s rc
  s=$(date +%s)
  (cd "$dir" && "$@") > "$log" 2>&1
  rc=$?
  echo "STEP $name: rc=$rc em $(( $(date +%s) - s ))s" | tee -a "$S"
  grep -E "time:|change:|Total:|At t-gmax:|At t-end:|dhat_cache_profile" "$log" | head -n 25 | tee -a "$S"
}

if [ "$mode" = baseline ]; then
  # 1. Salva baseline em ws (993c269)
  run_b ctrl_hotpath "$R/ws" cargo bench --locked -p dds-dataspace --bench cache_hotpath -- --save-baseline t10_ctrl --warm-up-time 1 --measurement-time 3
  run_b ctrl_hasher  "$R/ws" cargo bench --locked -p dds-dataspace --bench cache_hasher  -- --save-baseline t10_ctrl --warm-up-time 1 --measurement-time 3
  run_b ctrl_loan    "$R/ws" cargo bench --locked -p dds-dataspace --features dds --bench write_loan -- --save-baseline t10_ctrl --warm-up-time 1 --measurement-time 3
  run_b ctrl_dhat    "$R/ws" cargo run --locked --release -p dds-dataspace --features dhat-heap --example dhat_cache_profile

  # 2. Compara ws-dev (atual) contra t10_ctrl
  run_b dev_hotpath "$R/ws-dev" cargo bench --locked -p dds-dataspace --bench cache_hotpath -- --baseline t10_ctrl --warm-up-time 1 --measurement-time 3
  run_b dev_hasher  "$R/ws-dev" cargo bench --locked -p dds-dataspace --bench cache_hasher  -- --baseline t10_ctrl --warm-up-time 1 --measurement-time 3
  run_b dev_loan    "$R/ws-dev" cargo bench --locked -p dds-dataspace --features dds --bench write_loan -- --baseline t10_ctrl --warm-up-time 1 --measurement-time 3
  run_b dev_dhat    "$R/ws-dev" cargo run --locked --release -p dds-dataspace --features dhat-heap --example dhat_cache_profile
else
  # Modo candidato: compara ws-dev (apos candidato) contra t10_ctrl + salva novo
  run_b cand_hotpath "$R/ws-dev" cargo bench --locked -p dds-dataspace --bench cache_hotpath -- --baseline t10_ctrl --warm-up-time 1 --measurement-time 3
  run_b cand_dhat    "$R/ws-dev" cargo run --locked --release -p dds-dataspace --features dhat-heap --example dhat_cache_profile
fi

rm -f "$R/ws/dhat-heap.json" "$R/ws-dev/dhat-heap.json"
manifest_end 0 "T10 $mode concluido"
