#!/usr/bin/env bash
# T09 (T-914-19): validacao da biblioteca cyclonedds-rust (edf3751, 3.1.3)
# e integracao em dois ensaios separados (reprodutivel vs experimental descartavel),
# mais todos os gates do CI da biblioteca (+ doctests, MSRV 1.85, security).
#   t09_lib.sh
source "${R914:-$HOME/dds-e2-2026-12-21}/scripts/lib914.sh"
export PATH="$HOME/.cargo/bin:$PATH"
export CYCLONEDDS_STATIC=1 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
manifest_begin 88 "T09 ensaio reprodutivel + experimental (patch local 3.1.3 + Loan::last) + CI da lib"
manifest_src "$R/ws-dev"
manifest_src "$R/lib"
S="$RUN/summary.txt"; : > "$S"

run_step() {
  local name="$1"; shift
  local log="$RUN/${name}.log"
  local s rc
  s=$(date +%s)
  "$@" > "$log" 2>&1
  rc=$?
  echo "STEP $name: rc=$rc em $(( $(date +%s) - s ))s" | tee -a "$S"
  return "$rc"
}

# ── 1. Ensaio REPRODUTIVEL (checkout canonico ws-dev, =3.1.2 / =1.2.2) ──
cd "$R/ws-dev" || exit 3
export CARGO_TARGET_DIR="$R/target/chk"
run_step repro_t809 cargo test --locked -p dds-contract --test t809_reproducibility || true
run_step repro_tree bash -c 'cargo tree --locked -i cyclonedds; echo "---"; cargo tree --locked -i cyclonedds-rust-sys' || true

# ── 2. Ensaio EXPERIMENTAL (copia descartavel com [patch.crates-io] -> $R/lib) ──
EXP="$R/ws-t09-exp"
rm -rf "$EXP"
cp -a "$R/ws-dev" "$EXP"
trap 'rm -rf "$EXP"' EXIT
python3 "$R/scripts/t09_apply_exp.py" "$EXP" "$R/lib" > "$RUN/exp_apply.log" 2>&1
echo "STEP exp_apply: rc=$?" | tee -a "$S"

cd "$EXP" || exit 3
export CARGO_TARGET_DIR="$R/target/t09-exp"
run_step exp_tree bash -c '
  for c in cyclonedds cyclonedds-rust-sys cyclonedds-src cyclonedds-build cyclonedds-derive; do
    echo "=== $c ==="
    cargo tree -p dds-dataspace --features dds -i "$c"
  done
' || true
run_step exp_metadata python3 -c '
import json, subprocess, sys
out = subprocess.check_output(["cargo", "metadata", "--format-version", "1", "--features", "dds"], text=True)
meta = json.loads(out)
want = {"cyclonedds", "cyclonedds-rust-sys", "cyclonedds-src", "cyclonedds-build", "cyclonedds-derive"}
for pkg in meta["packages"]:
    if pkg["name"] in want:
        print(f"{pkg[\"name\"]}={pkg[\"version\"]} source={pkg[\"source\"]} manifest={pkg[\"manifest_path\"]}")
' || true
run_step exp_t809_expected_fail cargo test -p dds-contract --test t809_reproducibility || true
run_step exp_mesh_last cargo test -v -p dds-dataspace --features dds --test mesh_last -- --test-threads=1 --nocapture || true
run_step exp_dataspace_lib cargo test -p dds-dataspace --features dds --lib -- --test-threads=1 || true
run_step exp_writer_pool cargo test -p dds-dataspace --features dds --test writer_pool -- --test-threads=1 || true
run_step exp_shared_waitset cargo test -p dds-dataspace --features dds --test shared_waitset -- --test-threads=1 || true

rm -rf "$EXP"
trap - EXIT

# ── 3. Gates do CI da biblioteca ($R/lib, edf3751) ──
cd "$R/lib" || exit 3
export CARGO_TARGET_DIR="$R/target/lib-ci"
run_step lib_fmt cargo fmt --all -- --check || true
run_step lib_unsafe_contracts bash scripts/ci/check-unsafe-contracts.sh || true
run_step lib_clippy cargo clippy --workspace --all-targets --all-features --locked -- -D warnings -A missing_docs || true
run_step lib_test cargo test --workspace --all-features --locked --no-fail-fast -- --test-threads=1 || true
run_step lib_nostd cargo check --locked -p cyclonedds --no-default-features --features no_std || true
run_step lib_doctests cargo test --doc --workspace --all-features --locked || true
run_step lib_security_check cargo check --locked -p cyclonedds --features security || true
run_step lib_async_only cargo check --locked -p cyclonedds --no-default-features --features async || true
run_step lib_msrv_185 cargo +1.85.0 check --workspace --locked || true

manifest_end 0 "T09 concluida"
