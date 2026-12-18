#!/usr/bin/env bash
# Regressão do classificador de bloqueio ambiental usado por tools/ws_clippy.sh
# e tools/ws_test.sh.
#
# Bug original: `echo "$out" | grep -qE "$ENV_RE"` sob `set -o pipefail`.
# Com saída grande e marcador ambiental no INÍCIO, o `grep -q` sai no primeiro
# match, o `echo` leva SIGPIPE e o pipeline retorna não-zero — então o gate
# classificava bloqueio de ambiente (aws-lc-sys/NASM, disco cheio, linker
# ausente) como FALHA de código.
#
# A correção usa herestring (`grep -qE "$ENV_RE" <<<"$out"`), que não cria
# pipeline e portanto não sofre SIGPIPE sob `pipefail`.
#
# Uso: bash tools/test_gate_env_classifier.sh
set -uo pipefail

# Mesmo regex de tools/ws_clippy.sh e tools/ws_test.sh.
ENV_RE='aws-lc-sys|NASM command not found|failed to create directory|failed to run custom build command|linker .* not found|No space left on device|os error 28'

classify() { # $1 = saída capturada do cargo
  if grep -qE "$ENV_RE" <<<"$1"; then echo ambiente; else echo falha; fi
}

# Padrão antigo, mantido apenas para documentar o defeito (não é asserção).
classify_legacy() { # $1 = saída capturada do cargo
  if echo "$1" | grep -qE "$ENV_RE"; then echo ambiente; else echo falha; fi
}

big_with_env_marker() {
  echo "   Compiling aws-lc-sys v0.45.0"
  printf 'linha de compilacao\n%.0s' $(seq 1 60000)
  echo "warning: build failed, waiting for other jobs to finish..."
}

big_with_code_error() {
  printf 'linha de compilacao\n%.0s' $(seq 1 60000)
  echo "error[E0308]: mismatched types"
}

fail=0

got="$(classify "$(big_with_env_marker)")"
[ "$got" = ambiente ] || { echo "FALHOU: marcador ambiental no inicio de saida grande classificado como '$got' (esperado: ambiente)"; fail=1; }

got="$(classify "$(big_with_code_error)")"
[ "$got" = falha ] || { echo "FALHOU: erro de codigo classificado como '$got' (esperado: falha)"; fail=1; }

got="$(classify "")"
[ "$got" = falha ] || { echo "FALHOU: saida vazia classificada como '$got' (esperado: falha)"; fail=1; }

# Informativo: mostra que o padrão antigo realmente classificaria errado.
legacy="$(classify_legacy "$(big_with_env_marker)")"
echo "classificador antigo (com pipefail) classificaria o mesmo caso como: $legacy"

if [ "$fail" -eq 0 ]; then
  echo "gate_env_classifier: PASS"
  exit 0
fi
echo "gate_env_classifier: FAIL"
exit 1
