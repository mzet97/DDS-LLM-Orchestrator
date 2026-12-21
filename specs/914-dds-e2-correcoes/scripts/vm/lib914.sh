#!/usr/bin/env bash
# Biblioteca comum da campanha 914 (fase specs/914-dds-e2-correcoes), carregada
# por todos os scripts de VM. O lancador (launch.sh) exporta LABEL914.
#
# Regras que valem para todo script:
#   - CYCLONEDDS_STATIC=1 e CARGO_INCREMENTAL=0 sempre (configuracao do CI);
#   - alvo de cargo proprio por arvore/perfil, fora do SMB (o chamador define);
#   - processo filho nasce por `spawn`, para a limpeza ser por PID;
#   - manifest.txt por execucao com o codigo e os binarios identificaveis.
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_TERM_COLOR=never CARGO_INCREMENTAL=0 CYCLONEDDS_STATIC=1
export RUST_LOG_STYLE=never
R="${R914:-$HOME/dds-e2-2026-12-21}"
LABEL="${LABEL914:?launch.sh define LABEL914}"
RUN="$R/runs/$LABEL"
mkdir -p "$RUN" "$R/logs"
PIDS="$RUN/pids"
: > "$PIDS"
echo $$ > "$RUN/script.pid"   # lider da sessao: o coordenador mata o grupo por este PID

now_utc() { date -u +%FT%T.%3NZ; }

# manifest_begin <dominio|-> <descricao>: ambiente da execucao (sem variaveis de ambiente).
manifest_begin() {
  local dom="$1" desc="$2"
  {
    echo "label=$LABEL"
    echo "inicio_utc=$(now_utc)"
    echo "descricao=$desc"
    echo "dominio_dds=$dom"
    echo "vm_kernel=$(uname -sr)"
    echo "vm_cpu=$(lscpu | grep -m1 'Model name' | cut -d: -f2- | sed 's/^ *//') nproc=$(nproc)"
    echo "vm_mem_mb=$(free -m | awk '/Mem:/{print $2}') disco_livre=$(df -h "$R" | tail -1 | awk '{print $4}')"
    # rustc/cargo fora do clone: é o default da VM — o pino do rust-toolchain.toml
    # só vale dentro da árvore (os scripts gravam rustc_na_arvore após o `cd`).
    echo "rustc_vm_default=$(rustc -vV | sed -n 1p)"
    echo "cargo_vm_default=$(cargo -V)"
    echo "cmake=$(cmake --version | sed -n 1p)"
    echo "cc=$(cc --version | sed -n 1p)"
  } > "$RUN/manifest.txt"
}

# manifest_src <dir git>: SHA, hash do diff e do lockfile do codigo executado.
manifest_src() {
  local d="$1"
  {
    echo "src=$d"
    echo "git_head=$(git -C "$d" rev-parse HEAD 2>/dev/null)"
    echo "git_branch=$(git -C "$d" rev-parse --abbrev-ref HEAD 2>/dev/null)"
    echo "diff_sha256=$(git -C "$d" diff HEAD 2>/dev/null | sha256sum | cut -d' ' -f1)"
    echo "diff_linhas=$(git -C "$d" diff HEAD 2>/dev/null | wc -l)"
    echo "lockfile_sha256=$(sha256sum "$d/Cargo.lock" 2>/dev/null | cut -d' ' -f1)"
  } >> "$RUN/manifest.txt"
}

# manifest_bin <binario>...: SHA-256 e link dinamico contra libddsc (deve ser 0).
manifest_bin() {
  local b
  for b in "$@"; do
    echo "binario=$b sha256=$(sha256sum "$b" | cut -d' ' -f1) NEEDED_ddsc=$(objdump -p "$b" | grep NEEDED | grep -c ddsc)" | tee -a "$RUN/manifest.txt"
  done
}

# spawn <cmd...>: inicia um processo filho registrado (limpeza por PID no fim).
spawn() { "$@" & echo $! >> "$PIDS"; }

# kill_pids: termina os processos registrados que ainda vivem (TERM, depois KILL).
kill_pids() {
  local p
  for p in $(cat "$PIDS" 2>/dev/null); do kill -TERM "$p" 2>/dev/null; done
  sleep 3
  for p in $(cat "$PIDS" 2>/dev/null); do kill -KILL "$p" 2>/dev/null; done
  : > "$PIDS"
}
trap kill_pids EXIT

# manifest_end <rc> <resultado...>: fecha o manifest e imprime a sentinela.
manifest_end() {
  local rc="$1"; shift
  { echo "fim_utc=$(now_utc)"; echo "rc=$rc"; echo "resultado=$*"; } >> "$RUN/manifest.txt"
  echo "${LABEL}_DONE rc=$rc $*"
}
