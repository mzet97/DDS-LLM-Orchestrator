#!/usr/bin/env bash
# T-914-21 (VM .63): testes novos da fase 914 + caminhos `security` + build release Studio.
#   t11_final_63.sh
source "${R914:-$HOME/dds-e2-2026-12-21}/scripts/lib914.sh"
export CARGO_TARGET_DIR="$R/target/chk"
export CARGO_PROFILE_DEV_DEBUG=0
tree="$R/ws-dev"
manifest_begin 231 "T-914-21 testes novos da fase 914 e caminhos security (VM .63)"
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

# 1. Testes novos introduzidos na fase 914
run_step 01_cache_adm      cargo test --locked -p dds-dataspace --features dds --test cache_admission_dds -- --test-threads=1
run_step 02_output_flow    cargo test --locked -p dds-dataspace --features dds --test output_cache_flow -- --test-threads=1
run_step 03_reaper         cargo test --locked -p orchestrator --features dds --test reaper -- --test-threads=1
run_step 04_claim_phases   cargo test --locked -p agent --features dds --test claim_phases -- --test-threads=1
run_step 05_instr_t06      cargo test --locked -p benchmarks --test instrument_t06 -- --test-threads=1
run_step 06_dds_loopback   cargo test --locked -p benchmarks --features dds --test dds_loopback -- --test-threads=1
run_step 07_qos_burst      cargo test --locked -p llm-gateway --features dds --test qos_burst_dds -- --test-threads=1

# 2. Caminhos com feature `security` nas crates afetadas
for c in dds-contract dds-dataspace agent orchestrator llm-gateway; do
  run_step "08_sec_${c}" cargo check --locked -p "$c" --all-targets --features security
done

# 3. Build release do studio-noded e da sonda do WaitSet para T-914-22 (em .63)
export CARGO_TARGET_DIR="$R/target/rel-studio"
run_step 09_build_studio_rel cargo build --locked --release \
  -p dds-dataspace --example waitset_backlog_probe \
  -p studio-node --bin studio-noded --features dds

if [ -x "$R/target/rel-studio/release/studio-noded" ] && [ -x "$R/target/rel-studio/release/examples/waitset_backlog_probe" ]; then
  mkdir -p "$R/bin/t12-studio-rel"
  cp "$R/target/rel-studio/release/studio-noded" "$R/bin/t12-studio-rel/studio-noded"
  cp "$R/target/rel-studio/release/examples/waitset_backlog_probe" "$R/bin/t12-studio-rel/probe"
  manifest_bin "$R/bin/t12-studio-rel/studio-noded" "$R/bin/t12-studio-rel/probe"
fi

manifest_end "$overall_rc" "T-914-21 final_63 rc=$overall_rc"
exit "$overall_rc"
