#!/usr/bin/env bash
# T-914-21 (VM .64, sem DDS): tools/ws_tsan.sh + Miri nos caminhos Rust puros modificados na fase 914.
#   t11_final_64_nodds.sh
source "${R914:-$HOME/dds-e2-2026-12-21}/scripts/lib914.sh"
tree="$R/ws-dev"
manifest_begin - "T-914-21 TSan do workspace (sem DDS) + Miri caminhos Rust puros (VM .64)"
cd "$tree" || { manifest_end 3 "ws-dev ausente"; exit 3; }
git reset -q --hard && git clean -fdq
manifest_src "$tree"
echo "rustc_na_arvore=$(rustc -vV | sed -n 1p) rustc_nightly=$(rustc +nightly -vV | sed -n 1p)" | tee -a "$RUN/manifest.txt"

S="$RUN/summary.txt"; : > "$S"
overall_rc=0

# 1. TSan do workspace (usa target proprio em ~/.cache e limpa ao terminar para preservar disco)
export CARGO_TARGET_DIR="$HOME/.cache/tese-tsan-final64"
s=$(date +%s)
bash tools/ws_tsan.sh > "$RUN/01_ws_tsan_log.txt" 2>&1
rc=$?
echo "STEP 01_ws_tsan: rc=$rc em $(( $(date +%s) - s ))s" | tee -a "$S"
grep -E '^===|^WS_TSAN_|^CORRIDA|^FALHOU' "$RUN/01_ws_tsan_log.txt" >> "$S" || true
[ "$rc" -ne 0 ] && overall_rc=1
rm -rf "$CARGO_TARGET_DIR"

# 2. Miri nos caminhos Rust puros modificados pela fase 914
export CARGO_TARGET_DIR="$R/target/final64-miri"
export MIRIFLAGS="-Zmiri-disable-isolation"

run_miri() {
  local name="$1"; shift
  local s rc
  s=$(date +%s)
  cargo +nightly miri test --locked "$@" > "$RUN/${name}_log.txt" 2>&1
  rc=$?
  echo "STEP $name: rc=$rc em $(( $(date +%s) - s ))s" | tee -a "$S"
  [ "$rc" -ne 0 ] && overall_rc=1
  return 0
}

run_miri 02_miri_instr_t06      -p benchmarks    --test instrument_t06
run_miri 03_miri_state_machine  -p orchestrator  --lib -- state_machine
run_miri 04_miri_claim          -p agent         --lib -- claim::tests
run_miri 05_miri_output_budget  -p dds-dataspace --lib -- budget_tests

manifest_end "$overall_rc" "T-914-21 final_64_nodds rc=$overall_rc"
exit "$overall_rc"
