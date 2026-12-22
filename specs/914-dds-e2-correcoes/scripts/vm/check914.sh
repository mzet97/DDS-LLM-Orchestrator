#!/usr/bin/env bash
# Confere o patch em scripts/wip.patch (dev914.py push) sobre o HEAD do
# ws-dev: aplica, roda `cargo fmt --all -- --check` e o clippy pedido. Deixa em
# runs/<label>/fmt/ os arquivos alterados, ja no formato do rustfmt quando o
# check reprova (dev914.py fmt-pull traz esses arquivos de volta).
# SemDDS: pode rodar em paralelo com qualquer execucao.
#   check914.sh [args do cargo clippy...]
# Default: -p dds-dataspace -p agent -p benchmarks --features dds --all-targets
source "${R914:-$HOME/dds-e2-2026-12-21}/scripts/lib914.sh"
tree="$R/ws-dev"
export CARGO_TARGET_DIR="$R/target/chk" CARGO_PROFILE_DEV_DEBUG=0
manifest_begin - "fmt e clippy do wip.patch em ws-dev"
manifest_src "$tree"
cd "$tree" || { manifest_end 3 "ws-dev ausente"; exit 3; }
echo "rustc_na_arvore=$(rustc -vV | sed -n 1p)" >> "$RUN/manifest.txt"
git reset -q --hard && git clean -fdq
if [ -s "$R/scripts/wip.patch" ]; then
  if ! git apply --check "$R/scripts/wip.patch" > "$RUN/apply.log" 2>&1; then
    cat "$RUN/apply.log"; manifest_end 4 "wip.patch nao aplica"; exit 4
  fi
  git apply "$R/scripts/wip.patch"
  echo "wip.patch aplicado" > "$RUN/apply.log"
else
  echo "sem wip.patch: conferindo o commit HEAD" > "$RUN/apply.log"
fi
echo "diff_sha256=$(git diff HEAD | sha256sum | cut -d' ' -f1) diff_linhas=$(git diff HEAD | wc -l)" >> "$RUN/manifest.txt"
s=$(date +%s)
cargo fmt --all -- --check > "$RUN/fmt.log" 2>&1
frc=$?
[ "$frc" -ne 0 ] && cargo fmt --all >> "$RUN/fmt.log" 2>&1   # versao formatada para buscar
[ "$#" -eq 0 ] && set -- -p dds-dataspace -p agent -p benchmarks --features dds --all-targets
cargo clippy --locked "$@" -- -D warnings > "$RUN/clippy.log" 2>&1
crc=$?
rm -rf "$RUN/fmt"
# Rastreados alterados e também os novos (o wip.patch cria arquivo novo sem
# rastreio; `git diff --name-only HEAD` não os lista e o fmt-pull os perdia).
{ git diff --name-only HEAD; git ls-files --others --exclude-standard; } > "$RUN/changed.txt"
while IFS= read -r f; do
  [ -f "$f" ] || continue
  mkdir -p "$RUN/fmt/$(dirname "$f")"
  cp "$f" "$RUN/fmt/$f"
done < "$RUN/changed.txt"
echo "FMT rc=$frc; CLIPPY rc=$crc; $(( $(date +%s) - s )) s" | tee -a "$RUN/fmt.log"
manifest_end $(( (frc > 0 ? 1 : 0) + (crc > 0 ? 2 : 0) )) "fmt_rc=$frc clippy_rc=$crc"
