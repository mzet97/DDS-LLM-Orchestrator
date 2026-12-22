#!/usr/bin/env bash
# Roda `cargo test` em ws-dev com o wip.patch aplicado (dev914.py push) e deixa
# o log em runs/<label>/test.log.
#   test914.sh <args do cargo test...>
# Ex.: test914.sh -p dds-dataspace --features dds --test cache_admission
# Alvo que NÃO abre DDS pode rodar fora da fila (dev914.py run); alvo que abre
# passa pelo coordenador (lan_coord.py run ... --dds) chamando este script.
source "${R914:-$HOME/dds-e2-2026-12-21}/scripts/lib914.sh"
tree="$R/ws-dev"
export CARGO_TARGET_DIR="$R/target/chk" CARGO_PROFILE_DEV_DEBUG=0 CYCLONEDDS_STATIC="${CYCLONEDDS_STATIC:-1}"
manifest_begin - "cargo test em ws-dev (+wip.patch se houver): $*"
manifest_src "$tree"
cd "$tree" || { manifest_end 3 "ws-dev ausente"; exit 3; }
git reset -q --hard && git clean -fdq
if [ -s "$R/scripts/wip.patch" ]; then
  if ! git apply --check "$R/scripts/wip.patch" > "$RUN/apply.log" 2>&1; then
    cat "$RUN/apply.log"; manifest_end 4 "wip.patch nao aplica"; exit 4
  fi
  git apply "$R/scripts/wip.patch"
fi
echo "diff_sha256=$(git diff HEAD | sha256sum | cut -d' ' -f1) diff_linhas=$(git diff HEAD | wc -l)" >> "$RUN/manifest.txt"
echo "rustc_na_arvore=$(rustc -vV | sed -n 1p)" >> "$RUN/manifest.txt"
s=$(date +%s)
cargo test --locked "$@" > "$RUN/test.log" 2>&1
rc=$?
echo "TEST rc=$rc em $(( $(date +%s) - s )) s" | tee -a "$RUN/test.log"
grep -E "^test result:|FAILED|panicked|^error" "$RUN/test.log" | head -n 40
manifest_end "$rc" "TEST rc=$rc"
