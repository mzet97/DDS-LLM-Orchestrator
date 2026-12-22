#!/usr/bin/env bash
# Traz para as arvores da campanha o commit enviado por bundle (dev914.py
# bundle): `ws` guarda a ref; `ws-dev` (worktree) fica no commit, limpo.
#   fetch914.sh <sha esperado>
set -euo pipefail
R="$HOME/dds-e2-2026-12-21"
git -C "$R/ws" fetch -q "$R/in/head.bundle" fix/review-2026-12-18:refs/heads/dev-local
if [ ! -d "$R/ws-dev/.git" ] && [ ! -f "$R/ws-dev/.git" ]; then
  git -C "$R/ws" worktree add -q --detach "$R/ws-dev" dev-local
fi
# O worktree é descartável: o que ele tinha de rascunho (wip.patch aplicado) sai
# antes do checkout, senão o git recusa a troca.
git -C "$R/ws-dev" reset -q --hard
git -C "$R/ws-dev" clean -fdq
git -C "$R/ws-dev" checkout -q --detach dev-local
git -C "$R/ws-dev" reset -q --hard
git -C "$R/ws-dev" clean -fdq
got=$(git -C "$R/ws-dev" rev-parse HEAD)
[ "$got" = "${1:?sha esperado}" ] && echo "ws-dev em ${got:0:7}" || { echo "ERRO: ws-dev em $got, esperado $1"; exit 4; }
