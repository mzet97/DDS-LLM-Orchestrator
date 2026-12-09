#!/usr/bin/env bash
# Gate de clippy do workspace Rust (M9/G03), POR CRATE.
#
# Por que por crate: `cargo clippy --workspace` unifica features entre pacotes
# (um crate que liga `dds-contract/dds` força o tipo gerado nos demais) e
# quebra os testes escritos para o mock. Por crate, cada um é avaliado no seu
# próprio conjunto de features — e as crates com feature `dds` são avaliadas
# nas DUAS configurações.
#
# Uso: bash src/rust/tools/ws_clippy.sh
set -uo pipefail

export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cache/tese-rust-target}"
cd "$(dirname "$0")/.."

# Classificacao: falha de LINT/COMPILACAO (codigo) x bloqueio de AMBIENTE
# (aws-lc-sys/NASM, disco cheio, linker ausente). Saida: 1 = falha real,
# 2 = bloqueio de ambiente, 0 = tudo verde.
ENV_RE='aws-lc-sys|NASM command not found|failed to create directory|failed to run custom build command|linker .* not found|No space left on device|os error 28'
fail=0
env_blocked=0
for dir in crates/*/; do
  c="$(basename "$dir")"
  [ -f "$dir/Cargo.toml" ] || continue

  echo "=== $c (default) ==="
  out="$(cargo clippy -p "$c" --all-targets -- -D warnings 2>&1)"
  rc=$?
  echo "$out" | tail -n 12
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
    out="$(cargo clippy -p "$c" --all-targets --features dds -- -D warnings 2>&1)"
    rc=$?
    echo "$out" | tail -n 12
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

  # Crates com caminho research-only (ex.: luna-planner/research-openai):
  # o build padrao NAO os constroi, entao o gate precisa covers a feature.
  if grep -q '^research-openai = ' "$dir/Cargo.toml"; then
    echo "=== $c (research-openai) ==="
    out="$(cargo clippy -p "$c" --all-targets --features research-openai -- -D warnings 2>&1)"
    rc=$?
    echo "$out" | tail -n 12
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

echo "WS_CLIPPY_FAIL=$fail"
echo "WS_CLIPPY_ENV_BLOCKED=$env_blocked"
if [ "$fail" -gt 0 ]; then exit 1; fi
if [ "$env_blocked" -gt 0 ]; then exit 2; fi
exit 0
