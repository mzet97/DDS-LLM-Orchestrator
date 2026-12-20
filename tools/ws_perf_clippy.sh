#!/usr/bin/env bash
# Gate estático de performance (Clippy perf + allocs + async locks + large futures), POR CRATE.
#
# Uso: bash src/rust/tools/ws_perf_clippy.sh [crate1 crate2 ...]
set -uo pipefail

export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cache/tese-rust-target}"
export CYCLONEDDS_STATIC=1
cd "$(dirname "$0")/.."

if [ "$#" -gt 0 ]; then
  crates=("$@")
else
  crates=()
  for dir in crates/*/; do
    [ -f "$dir/Cargo.toml" ] && crates+=("$(basename "$dir")")
  done
fi

PERF_FLAGS=(
  -W clippy::perf
  -W clippy::redundant_clone
  -W clippy::large_enum_variant
  -W clippy::await_holding_lock
  -W clippy::large_futures
)

total_warnings=0
failed=0
for c in "${crates[@]}"; do
  echo "=== perf-clippy: $c (default) ==="
  out="$(cargo clippy -p "$c" --lib --bins --message-format=short -- "${PERF_FLAGS[@]}" 2>&1)"
  rc=$?
  warns="$(echo "$out" | grep -E 'warning:|error:' || true)"
  if [ -n "$warns" ]; then
    echo "$warns"
    cnt="$(echo "$warns" | wc -l)"
    total_warnings=$((total_warnings + cnt))
  else
    echo "(clean)"
  fi
  [ "$rc" -ne 0 ] && failed=$((failed + 1))
done

echo "WS_PERF_CLIPPY_WARNINGS=$total_warnings"
echo "WS_PERF_CLIPPY_FAILED=$failed"
[ "$failed" -gt 0 ] && exit 1
exit 0
