#!/usr/bin/env bash
# Gate de TESTES do workspace Rust, POR CRATE (espelho de tools/ws_clippy.sh).
#
# Por que por crate: `cargo test --workspace` unifica features entre pacotes
# (um crate que liga `dds-contract/dds` forca o tipo gerado nos demais) e
# quebra os testes escritos para o mock. Por crate, cada um roda no seu
# proprio conjunto de features — e as crates com feature `dds` rodam nas
# DUAS configuracoes.
#
# Uso: bash src/rust/tools/ws_test.sh
set -uo pipefail

export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cache/tese-rust-target}"
cd "$(dirname "$0")/.."

# Classificacao: falha de TESTE/COMPILACAO (codigo) x bloqueio de AMBIENTE
# (aws-lc-sys/NASM, disco cheio, linker ausente). O gate sai com 1 para
# falha real, 2 para bloqueio de ambiente e 0 quando tudo esta verde.
ENV_RE='aws-lc-sys|NASM command not found|failed to create directory|failed to run custom build command|linker .* not found|No space left on device|os error 28'
fail=0
env_blocked=0

# Testes de PROCESSO (o4b_observer, o4b_process) sobem o orquestrador REAL em
# processo separado; `cargo test -p agent` NAO constroi esse binario. Sem isto
# um checkout limpo falha com "binario do orquestrador ausente".
if [ -f crates/orchestrator/Cargo.toml ]; then
  echo "=== build: orchestrator (dds) ==="
  if ! CYCLONEDDS_STATIC=1 cargo build -p orchestrator --features dds; then
    echo "FALHOU: build orchestrator (dds)"
    fail=$((fail + 1))
  fi
fi

for dir in crates/*/; do
  c="$(basename "$dir")"
  [ -f "$dir/Cargo.toml" ] || continue

  echo "=== $c (default) ==="
  out="$(cargo test -p "$c" -- --test-threads=1 2>&1)"
  rc=$?
  echo "$out" | grep -E '^test result|FAILED|^error' | tail -n 12
  if [ "$rc" -ne 0 ]; then
    if echo "$out" | grep -qE "$ENV_RE"; then
      echo "BLOQUEADO (ambiente): $c (default)"
      env_blocked=$((env_blocked + 1))
    else
      echo "FALHOU: $c (default)"
      fail=$((fail + 1))
    fi
  fi

  if grep -q '^\[features\]' "$dir/Cargo.toml" && grep -q '^dds = ' "$dir/Cargo.toml"; then
    echo "=== $c (dds) ==="
    out="$(CYCLONEDDS_STATIC=1 cargo test -p "$c" --features dds -- --test-threads=1 2>&1)"
    rc=$?
    echo "$out" | grep -E '^test result|FAILED|^error' | tail -n 12
    if [ "$rc" -ne 0 ]; then
      if echo "$out" | grep -qE "$ENV_RE"; then
        echo "BLOQUEADO (ambiente): $c (dds)"
        env_blocked=$((env_blocked + 1))
      else
        echo "FALHOU: $c (dds)"
        fail=$((fail + 1))
      fi
    fi
  fi

  if grep -q '^research-openai = ' "$dir/Cargo.toml"; then
    echo "=== $c (research-openai) ==="
    out="$(cargo test -p "$c" --features research-openai -- --test-threads=1 2>&1)"
    rc=$?
    echo "$out" | grep -E '^test result|FAILED|^error' | tail -n 12
    if [ "$rc" -ne 0 ]; then
      if echo "$out" | grep -qE "$ENV_RE"; then
        echo "BLOQUEADO (ambiente): $c (research-openai)"
        env_blocked=$((env_blocked + 1))
      else
        echo "FALHOU: $c (research-openai)"
        fail=$((fail + 1))
      fi
    fi
  fi
done

echo "WS_TEST_FAIL=$fail"
echo "WS_TEST_ENV_BLOCKED=$env_blocked"
if [ "$fail" -gt 0 ]; then exit 1; fi
if [ "$env_blocked" -gt 0 ]; then exit 2; fi
exit 0
