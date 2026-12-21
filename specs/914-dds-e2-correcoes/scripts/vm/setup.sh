#!/usr/bin/env bash
# Prepara o diretorio da campanha 914 numa VM: clona o workspace do GitHub
# (branch de revisao) e, se pedido, a lib. Nao toca em ~/tese-review-*.
#   setup.sh [lib]
set -euo pipefail
R="$HOME/dds-e2-2026-12-21"
OLD="$HOME/tese-review-2026-12-20"
mkdir -p "$R/scripts" "$R/logs" "$R/runs"

clone() {  # clone <url> <destino> <referencia antiga, se existir> <branch>
  local url="$1" dst="$2" ref="$3" br="$4" old
  old=$(ls -d $ref 2>/dev/null | head -1 || true)
  if [ ! -d "$dst/.git" ]; then
    if [ -n "${old:-}" ] && [ -d "$old/.git" ]; then
      git clone -q --reference "$old" --dissociate "$url" "$dst"
    else
      git clone -q "$url" "$dst"
    fi
  fi
  git -C "$dst" checkout -q "$br"
  echo "$(basename "$dst"): $(git -C "$dst" log -1 --format='%H %s' | cut -c1-110) sujas=$(git -C "$dst" status --porcelain | wc -l)"
}

clone https://github.com/mzet97/DDS-LLM-Orchestrator.git "$R/ws" "$OLD/ws" fix/review-2026-12-18
# ws-dev: worktree do commit em desenvolvimento (bundle do autor); ws fica na referencia.
if [ ! -e "$R/ws-dev/.git" ]; then
  git -C "$R/ws" worktree add -q --detach "$R/ws-dev" HEAD
fi
if [ "${1:-}" = lib ]; then
  clone https://github.com/mzet97/cyclonedds-rust.git "$R/lib" "$OLD/lib*" fix/review-2026-12-18
fi
{
  echo "vm=$(hostname) kernel=$(uname -sr) utc=$(date -u +%FT%TZ)"
  echo "cpu=$(lscpu | grep -m1 'Model name' | cut -d: -f2-) nproc=$(nproc)"
  free -m | sed -n 2p
  df -h "$R" | tail -1
  export PATH="$HOME/.cargo/bin:$PATH"
  echo "rustc_default=$(rustc -vV | sed -n 1p)"
  echo "no clone ws: $(cd "$R/ws" && rustc -vV | sed -n 1p)"
  echo "toolchains=$(rustup toolchain list | tr '\n' ';')"
  echo "cargo=$(cargo -V) cmake=$(cmake --version | sed -n 1p)"
} | tee "$R/logs/env.txt"
