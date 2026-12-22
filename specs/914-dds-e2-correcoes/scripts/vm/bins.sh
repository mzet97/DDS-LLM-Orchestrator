#!/usr/bin/env bash
# Compila os binarios da campanha (agent, dds-bench, orchestrator, studio-node,
# feature dds) numa arvore e num alvo proprios.
#   bins.sh <arvore> <alvo> <debug|release>
source "${R914:-$HOME/dds-e2-2026-12-21}/scripts/lib914.sh"
tree="${1:?arvore}"; tgt="${2:?alvo}"; prof="${3:?debug|release}"
export CARGO_TARGET_DIR="$R/target/$tgt"
[ "$prof" = debug ] && export CARGO_PROFILE_DEV_DEBUG=0
flag=(); [ "$prof" = release ] && flag=(--release)
manifest_begin - "build $prof dos binarios em $tree"
manifest_src "$R/$tree"
cd "$R/$tree" || { manifest_end 3 "arvore $tree ausente"; exit 3; }
echo "rustc_na_arvore=$(rustc -vV | sed -n 1p) cargo_na_arvore=$(cargo -V)" | tee -a "$RUN/manifest.txt"
s=$(date +%s); rc=0
cargo build --locked "${flag[@]}" -p agent --bin agent -p benchmarks --bin dds-bench \
  -p orchestrator --bin orchestrator -p studio-node --bin studio-noded --features dds \
  > "$RUN/build.log" 2>&1 || rc=$?
echo "BUILD $prof rc=$rc em $(( $(date +%s) - s )) s alvo=$(du -sh "$CARGO_TARGET_DIR" | cut -f1)" | tee -a "$RUN/build.log"
[ "$prof" = debug ] && p=debug || p=release
manifest_bin "$CARGO_TARGET_DIR/$p/agent" "$CARGO_TARGET_DIR/$p/dds-bench" \
  "$CARGO_TARGET_DIR/$p/orchestrator" "$CARGO_TARGET_DIR/$p/studio-noded"
manifest_end "$rc" "BUILD $prof rc=$rc"
