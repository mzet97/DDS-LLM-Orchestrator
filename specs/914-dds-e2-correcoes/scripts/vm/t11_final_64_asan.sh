#!/usr/bin/env bash
# T-914-21 (VM .64, com DDS): ASan estatico (sem novas supressoes) nos cenarios FFI/estresse afetados.
#   t11_final_64_asan.sh
source "${R914:-$HOME/dds-e2-2026-12-21}/scripts/lib914.sh"
export CARGO_TARGET_DIR="$R/target/final64-asan"
export CARGO_PROFILE_DEV_DEBUG=0
tree="$R/ws-dev"
manifest_begin 231 "T-914-21 ASan estatico nos cenarios DDS/FFI afetados (VM .64)"
cd "$tree" || { manifest_end 3 "ws-dev ausente"; exit 3; }
git reset -q --hard && git clean -fdq
manifest_src "$tree"
echo "rustc_na_arvore=$(rustc -vV | sed -n 1p) rustc_nightly=$(rustc +nightly -vV | sed -n 1p)" | tee -a "$RUN/manifest.txt"

S="$RUN/summary.txt"; : > "$S"
overall_rc=0

run_asan() {
  local name="$1"; shift
  local s rc
  s=$(date +%s)
  RUSTFLAGS="-Zsanitizer=address" ASAN_OPTIONS="detect_leaks=0" \
    cargo +nightly test --locked --target x86_64-unknown-linux-gnu "$@" -- --test-threads=1 \
    > "$RUN/${name}_log.txt" 2>&1
  rc=$?
  echo "STEP $name: rc=$rc em $(( $(date +%s) - s ))s" | tee -a "$S"
  [ "$rc" -ne 0 ] && overall_rc=1
  return 0
}

run_asan 01_asan_writer_pool   -p dds-dataspace --features dds --test writer_pool
run_asan 02_asan_waitset       -p dds-dataspace --features dds --test shared_waitset
run_asan 03_asan_cache_adm     -p dds-dataspace --features dds --test cache_admission_dds
run_asan 04_asan_ghost_final   -p agent         --features dds --test output_ghost_final

manifest_end "$overall_rc" "T-914-21 final_64_asan rc=$overall_rc"
exit "$overall_rc"
