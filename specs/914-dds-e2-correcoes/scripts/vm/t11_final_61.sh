#!/usr/bin/env bash
# T-914-21 (VM .61): 7 comandos finais do Prompt Master no codigo entregue (ws-dev).
#   t11_final_61.sh
source "${R914:-$HOME/dds-e2-2026-12-21}/scripts/lib914.sh"
export CARGO_TARGET_DIR="$R/target/final61"
export CARGO_PROFILE_DEV_DEBUG=0
tree="$R/ws-dev"
manifest_begin 231 "T-914-21 testes finais no codigo entregue (VM .61, 7 comandos)"
cd "$tree" || { manifest_end 3 "ws-dev ausente"; exit 3; }
git reset -q --hard && git clean -fdq
manifest_src "$tree"
echo "rustc_na_arvore=$(rustc -vV | sed -n 1p) cargo_na_arvore=$(cargo -V)" | tee -a "$RUN/manifest.txt"

S="$RUN/summary.txt"; : > "$S"
overall_rc=0

run_step() {
  local name="$1"; shift
  local s rc
  s=$(date +%s)
  "$@" > "$RUN/${name}_log.txt" 2>&1
  rc=$?
  echo "STEP $name: rc=$rc em $(( $(date +%s) - s ))s" | tee -a "$S"
  [ "$rc" -ne 0 ] && overall_rc=1
  return 0
}

run_step 01_fmt        cargo fmt --all -- --check
run_step 02_t809       cargo test --locked -p dds-contract --test t809_reproducibility
run_step 03_wpool      cargo test --locked -p dds-dataspace --features dds --test writer_pool -- --test-threads=1
run_step 04_waitset    cargo test --locked -p dds-dataspace --features dds --test shared_waitset -- --test-threads=1
run_step 05_ghost      cargo test --locked -p agent --features dds --test output_ghost_final -- --test-threads=1
run_step 06_ws_clippy  bash tools/ws_clippy.sh
run_step 07_ws_test    bash tools/ws_test.sh

{
  echo "--- WS_CLIPPY ---"
  grep -E '^WS_CLIPPY_|^FALHOU:|^BLOQUEADO' "$RUN/06_ws_clippy_log.txt" || true
  echo "--- WS_TEST ---"
  grep -E '^WS_TEST_|^FALHOU:|^BLOQUEADO' "$RUN/07_ws_test_log.txt" || true
} | tee -a "$S"

manifest_end "$overall_rc" "T-914-21 final_61 rc=$overall_rc"
exit "$overall_rc"
