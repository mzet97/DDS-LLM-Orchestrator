#!/usr/bin/env bash
# Cria a árvore descartável da variante de capacidade da T01: worktree de `ws-dev`
# no HEAD (o commit em desenvolvimento) com `MAX_TASKS_IN_CACHE` (e a constante
# espelhada do teste) trocados. Sem commit — o que vale é o diff, cujo hash vai no
# manifest.
#   cap914.sh <capacidade>
source "${R914:-$HOME/dds-e2-2026-12-21}/scripts/lib914.sh"
cap="${1:?capacidade}"
tree="$R/ws-cap$cap"
manifest_begin - "variante de capacidade $cap (worktree descartavel de ws-dev, sem commit)"
if [ ! -e "$tree/.git" ]; then git -C "$R/ws-dev" worktree add -q --detach "$tree" HEAD; fi
git -C "$tree" checkout -q --detach "$(git -C "$R/ws-dev" rev-parse HEAD)"
git -C "$tree" reset -q --hard
git -C "$tree" clean -fdq
sed -i "s/^pub(crate) const MAX_TASKS_IN_CACHE: usize = 2048;/pub(crate) const MAX_TASKS_IN_CACHE: usize = $cap;/" \
  "$tree/crates/dds-dataspace/src/cache.rs"
sed -i "s/const CACHE_CAP: usize = 2048;/const CACHE_CAP: usize = $cap;/" \
  "$tree/crates/dds-dataspace/tests/writer_pool.rs"
git -C "$tree" diff --stat | tail -n 3
n=$(git -C "$tree" diff | grep -c "^[-+].*\(2048\|$cap\);")
[ "$n" -eq 4 ] || { manifest_end 4 "troca de capacidade nao aconteceu como esperado ($n linhas)"; exit 4; }
manifest_src "$tree"
manifest_end 0 "capacidade=$cap"
