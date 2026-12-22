#!/usr/bin/env bash
# Conta instruções e ciclos de UM benchmark Criterion numa árvore (release,
# alvo `bench`): serve para separar diferença de código (mais instruções) de
# diferença de colocação do código (mesmas instruções, outros ciclos).
#   perfstat914.sh <árvore> <filtro do benchmark> [segundos de medição]
# Roda o Criterion em modo normal (aquecimento de 3 s + N s de medição) sob
# `perf stat`, duas rodadas por árvore, e estima o custo por iteração
# (contagem × tempo médio da iteração ÷ tempo total). Deixa em
# runs/<rótulo>/perfstat_<árvore>_r<N>.txt (contagens) e
# perfcrit_<árvore>_r<N>.txt (saída do Criterion). Sem DDS.
source "${R914:-$HOME/dds-e2-2026-12-21}/scripts/lib914.sh"
tree="${1:?árvore}"; filtro="${2:?filtro}"; secs="${3:-8}"
warm=3
export CARGO_TARGET_DIR="$R/target/bench"
manifest_begin - "perf stat de $filtro (release) em $tree"
manifest_src "$R/$tree"
cd "$R/$tree" || { manifest_end 3 "árvore $tree ausente"; exit 3; }
[ -z "$(git status --porcelain)" ] || { manifest_end 5 "árvore com alterações"; exit 5; }
s=$(date +%s)
bin=$(cargo bench --no-run --locked -p dds-dataspace --bench cache_hotpath --message-format=json 2>/dev/null \
  | grep -oE '"executable":"[^"]+cache_hotpath-[0-9a-f]+"' | tail -1 | cut -d'"' -f4)
[ -x "$bin" ] || { manifest_end 6 "binário de bench não achado"; exit 6; }
mkdir -p "$R/bin"
copia="$R/bin/cache_hotpath-$tree-$(git rev-parse --short HEAD)"
cp "$bin" "$copia"
echo "binario=$copia sha256=$(sha256sum "$copia" | cut -d' ' -f1)" | tee -a "$RUN/manifest.txt"
# `perf` do usuário pode ser barrado por perf_event_paranoid; root sempre conta.
# Não muda configuração do sistema: só chama o perf pelo sudo nesta execução.
PERF=perf
if ! $PERF stat -e cycles -o /dev/null true 2>/dev/null; then
  PERF="sudo -n perf"
  $PERF stat -e cycles -o /dev/null true 2>/dev/null \
    || { manifest_end 7 "perf stat sem permissão (usuário nem root)"; exit 7; }
  echo "perf_via=sudo" >> "$RUN/manifest.txt"
fi
# Binário do Criterion chamado direto precisa de `--bench`: sem ele (o cargo
# é quem o passa) roda em modo de teste — uma iteração, "Testing/Success" — e
# as contagens não valem nada. `--warm-up-time` fica explícito só para registro.
for rodada in 1 2; do
  out="$RUN/perfstat_${tree}_r${rodada}.txt"
  crit="$RUN/perfcrit_${tree}_r${rodada}.txt"
  t0=$(date +%s)
  # Diretório próprio para o Criterion: sob `sudo` ele gravaria
  # `target/criterion` da árvore como root (o worktree não saía mais). Aqui os
  # dados ficam em runs/<rótulo>/criterion e a propriedade volta ao usuário.
  ( cd "$RUN" && exec $PERF stat -e task-clock,cycles,instructions,branches,branch-misses -o "$out" -- \
    "$copia" --bench "$filtro" --measurement-time "$secs" --warm-up-time "$warm" --sample-size 20 --noplot ) >"$crit" 2>&1
  rc=$?
  durou=$(( $(date +%s) - t0 ))
  if [ "$rc" -ne 0 ] || [ "$durou" -lt "$secs" ] || ! grep -q "time:" "$crit"; then
    echo "--- criterion (rc=$rc, ${durou}s) ---"; tail -15 "$crit"
    sudo -n chown -R "$(id -u):$(id -g)" "$RUN" 2>/dev/null
    manifest_end 8 "perf stat não rodou o benchmark (rc=$rc, ${durou}s)"; exit 8
  fi
  sudo -n chown -R "$(id -u):$(id -g)" "$RUN" 2>/dev/null
  python3 - "$out" "$crit" "$secs" "$warm" <<'PY'
import re
import sys
stat, crit, secs, warm = sys.argv[1], sys.argv[2], float(sys.argv[3]), float(sys.argv[4])
c = {}
for line in open(stat, encoding="utf-8"):
    m = re.match(r"^\s*([\d,]+)\s+(task-clock|msec)?\s*(cycles|instructions|branches|branch-misses)\b", line)
    if m:
        c[m.group(3)] = float(m.group(1).replace(",", ""))
    m = re.match(r"^\s*([\d,.]+) msec task-clock", line)
    if m:
        c["task-clock"] = float(m.group(1).replace(",", "")) / 1000.0
t = None
for line in open(crit, encoding="utf-8"):
    m = re.search(r"time:\s+\[([\d.]+) (\S+) ([\d.]+) (\S+) ([\d.]+) (\S+)\]", line)
    if m:
        unit = {"ns": 1e-9, "µs": 1e-6, "us": 1e-6, "ms": 1e-3, "s": 1.0}[m.group(4)]
        t = float(m.group(3).replace(",", "")) * unit
iters = (secs + warm) / t
print(f"t_iter={t * 1e9:.1f}ns iteracoes~{iters / 1e6:.1f}M "
      f"instrucoes/iter={c['instructions'] / iters:.1f} ciclos/iter={c['cycles'] / iters:.1f} "
      f"branch-misses/iter={c['branch-misses'] / iters:.3f} "
      f"task-clock={c['task-clock']:.2f}s insn/ciclo={c['instructions'] / c['cycles']:.2f}")
PY
done
manifest_end 0 "perf stat ok em $(( $(date +%s) - s )) s"
