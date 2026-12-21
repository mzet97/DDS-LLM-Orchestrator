#!/usr/bin/env bash
# Compila pacotes de uma arvore da campanha num alvo proprio.
#   build.sh <arvore> <alvo> <debug|release> [args do cargo build...]
# Ex.: build.sh ws dbg-ctrl debug -p agent --bin agent --features dds
# O alvo fica em $R/target/<alvo>; o log em runs/<label>/build.log.
source "${R914:-$HOME/dds-e2-2026-12-21}/scripts/lib914.sh"
tree="${1:?arvore}"; tgt="${2:?alvo}"; prof="${3:?debug|release}"; shift 3
export CARGO_TARGET_DIR="$R/target/$tgt"
[ "$prof" = debug ] && export CARGO_PROFILE_DEV_DEBUG=0
[ "$prof" = release ] && set -- --release "$@"
manifest_begin - "build $prof em $tree: $*"
manifest_src "$R/$tree"
cd "$R/$tree" || { manifest_end 3 "arvore $tree ausente"; exit 3; }
s=$(date +%s)
cargo build --locked "$@" > "$RUN/build.log" 2>&1
rc=$?
echo "BUILD $prof rc=$rc em $(( $(date +%s) - s )) s alvo=$(du -sh "$CARGO_TARGET_DIR" | cut -f1)" | tee -a "$RUN/build.log"
manifest_end "$rc" "BUILD $prof rc=$rc"
