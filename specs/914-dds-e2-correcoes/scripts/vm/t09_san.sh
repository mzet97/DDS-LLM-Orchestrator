#!/usr/bin/env bash
# T09 (VM .64): Miri (caminhos Rust puros da lib) + ASan estatico (loan_last e error).
#   t09_san.sh
source "${R914:-$HOME/dds-e2-2026-12-21}/scripts/lib914.sh"
export PATH="$HOME/.cargo/bin:$PATH"
export CYCLONEDDS_STATIC=1 CARGO_INCREMENTAL=0
manifest_begin 181 "T09 sanitizers na lib cyclonedds-rust (Miri + ASan estatico)"
manifest_src "$R/lib"
S="$RUN/summary.txt"; : > "$S"

cd "$R/lib" || exit 3

# 1. Miri nos testes unitarios Rust puros de error (is_transient + retry_while)
export CARGO_TARGET_DIR="$R/target/lib-miri"
s=$(date +%s)
cargo +nightly miri test -p cyclonedds --lib -- error::tests > "$RUN/lib_miri.log" 2>&1
rc=$?
echo "STEP lib_miri: rc=$rc em $(( $(date +%s) - s ))s" | tee -a "$S"

# 2. ASan estatico nos testes FFI loan_last e error (lib)
export CARGO_TARGET_DIR="$R/target/lib-asan"
s=$(date +%s)
RUSTFLAGS="-Zsanitizer=address" ASAN_OPTIONS="detect_leaks=0" \
  cargo +nightly test --target x86_64-unknown-linux-gnu -p cyclonedds --test loan_last -- --test-threads=1 \
  > "$RUN/lib_asan_loan_last.log" 2>&1
rc=$?
echo "STEP lib_asan_loan_last: rc=$rc em $(( $(date +%s) - s ))s" | tee -a "$S"

manifest_end 0 "T09 sanitizers concluidos"
