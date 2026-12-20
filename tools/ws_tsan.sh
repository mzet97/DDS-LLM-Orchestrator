#!/usr/bin/env bash
# Gate de ThreadSanitizer (TSan) nos testes SEM a feature `dds`, POR CRATE, num
# host Linux (nunca no Windows nem no WSL).
#
# Por que sem `dds`: o TSan não entende a libddsc (C não instrumentado) e
# acusa corridas dentro do CycloneDDS. Por que crate a crate: mesmo motivo do
# ws_test.sh (`--workspace` unifica features). Por que `--tests` e não
# `cargo test` puro: os doctests são compilados pelo rustdoc SEM o
# -Zsanitizer do RUSTFLAGS e o rustc recusa a mistura de ABI, mesmo com todos
# os testes passando.
#
# As corridas conhecidas que não são daqui estão em tools/tsan.supp, cada uma
# com a fonte. O gate sai com 1 se algum crate sair com código diferente de 0;
# o 66 é o código do próprio TSan quando há relatório não suprimido.
#
# Requer nightly com `rust-src` (`rustup component add rust-src --toolchain
# nightly`): o -Zbuild-std recompila a std com o instrumento.
#
# Uso: bash src/rust/tools/ws_tsan.sh
# (~7 GB no CARGO_TARGET_DIR; ~20 min numa VM de 8 núcleos)
set -uo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"

export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cache/tese-rust-target-tsan}"
export CARGO_INCREMENTAL=0
# Sem debuginfo completa: com ela a matriz de testes passa de 73 GB para ~7 GB.
export CARGO_PROFILE_DEV_DEBUG=line-tables-only
cd "$HERE/.."

T=x86_64-unknown-linux-gnu
export RUSTFLAGS="-Zsanitizer=thread"
export TSAN_OPTIONS="halt_on_error=0 history_size=7 suppressions=$HERE/tsan.supp"

ok=0
race=0
fail=0
reports=0

for dir in crates/*/; do
  c="$(basename "$dir")"
  [ -f "$dir/Cargo.toml" ] || continue
  # aws-lc-sys (C/asm não instrumentado): Studio e Studio SSH; pesquisa.
  case "$c" in orchestrator-studio|studio-ssh|frontier-openai) continue ;; esac

  out="$(cargo +nightly test -Zbuild-std --target "$T" -p "$c" --locked --tests -- --test-threads=1 2>&1)"
  rc=$?
  n=$(grep -c 'WARNING: ThreadSanitizer' <<<"$out")
  reports=$((reports + n))
  echo "=== $c: RC=$rc relatorios=$n ==="
  echo "$out" | grep -E '^test result|FAILED|^error|WARNING: ThreadSanitizer|SUMMARY: ThreadSanitizer' | tail -n 8
  if [ "$rc" -eq 0 ]; then
    ok=$((ok + 1))
  elif [ "$rc" -eq 66 ]; then
    echo "CORRIDA (relatorio do TSan): $c"
    race=$((race + 1))
  else
    echo "FALHOU: $c"
    fail=$((fail + 1))
  fi
done

echo "WS_TSAN_OK=$ok"
echo "WS_TSAN_RACE=$race"
echo "WS_TSAN_FAIL=$fail"
echo "WS_TSAN_RELATORIOS=$reports"
if [ "$race" -gt 0 ] || [ "$fail" -gt 0 ]; then exit 1; fi
exit 0
