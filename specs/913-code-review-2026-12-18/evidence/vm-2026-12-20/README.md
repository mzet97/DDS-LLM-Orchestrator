# Evidência das VMs — fechamento do review de 2026-12-20

Gates, benchmarks e experimentos do review de 2026-12-18 (seção 10 de
`CODE_REVIEW_RUST_2026-12-18.md`) rodados nas VMs do cluster, por instrução do
autor. Um diretório por VM. O relatório é a leitura; este diretório é o registro.

**O que entra no repositório:** resumos (`*summary*.txt`), tabelas, ambientes
(`env*.txt`), saídas do DHAT e do `cargo bloat`, requisitos e comprovantes.
**O que fica fora** (`.gitignore`): os `.log` inteiros e os registros por task
do bench (`vm62/exp/*/`, cerca de 20 MB). Eles continuam nas VMs, em
`~/tese-review-2026-12-20/logs/`.

| VM | O que rodou | Onde está o resumo |
|---|---|---|
| `.61` | `cargo fmt --check`, `tools/ws_clippy.sh`, `tools/ws_test.sh` (o script do repositório), medição do `studio-noded` de produção | `vm61/summary.txt`, `vm61/ws_test_repo.log`, `vm61/spin_summary.txt` |
| `.62` | antes/depois no Criterion (`c0de629` → `efd9846` → `593e9a4`), DHAT, bench do loop de ferramentas, `luna-planner`, experimentos E2 (P1-13, P1-10, P1-3) | `vm62/bench_summary.txt`, `vm62/crit_summary.txt`, `vm62/bench_two_agent_tool_loop_bench.txt`, `vm62/exp/summary.txt`, `vm62/exp/latency_percentis.txt` |
| `.63` | lib `cyclonedds-rust` em `edf3751` (fases A e B), features `security` do workspace, clippy de desempenho estendido, `cargo bloat`, workspace × lib corrigida (`[patch.crates-io]` em cópia descartável), patch do P1-7 | `vm63/summary.txt`, `vm63/summary_sec.txt`, `vm63/perf_clippy/ext_summary.txt`, `vm63/bloat/`, `vm63/patch/summary.txt`, `vm63/patch/patch_p1_7.txt` |
| `.64` | Miri, ThreadSanitizer, valgrind, sanitizers **com DDS** — passos estreitos e ASan largo, com `CYCLONEDDS_STATIC=1` | `vm64/summary.txt`, `vm64/asan_estatica/summary.txt`, `vm64/asan_estatica/san_dds_wide_summary.txt`; controle positivo do LSan em `vm64/asan_estatica/lsan_probe/`; diagnóstico do teste do `fsync` em `vm64/asan_estatica/mcp_stall/` |

**Convenções.** O relógio das VMs é UTC. Workspace com rustc 1.95.0 (o pino do
`rust-toolchain.toml`); sanitizers com nightly 1.103.0. Cada `GATE …` dos
resumos traz RC, binários de teste com resultado `ok`, binários com falha,
testes passando e quantos relatórios de sanitizer houve.

**Duas pastas guardam corridas descartadas**, e por quê:

- `vm64/asan_dinamica_v1/` — a primeira corrida do ASan com DDS. Os scripts não
  exportavam `CYCLONEDDS_STATIC=1` e os binários ligaram a `libddsc.so`
  compartilhada (`link_dos_binarios.txt`), que não é a configuração de link do
  `tools/ws_test.sh` nem do CI. O Rust instrumentado é o mesmo; a refeição com a
  lib estática é a que vale (`vm64/asan_estatica/`). Nesta pasta ficam também
  as repetições do `agent`, derrubado primeiro por um binário do `orchestrator`
  que faltava e depois por um agente de experimento meu no mesmo domínio DDS.
- `vm63/patch_v1_inutil/` — a primeira validação cruzada workspace × lib. Um
  `sed` do script perdeu as aspas internas, o requisito ficou em `=3.1.2` e o
  cargo manteve a lib **do registry**: seis crates "verdes" contra a lib
  antiga. Refeita com verificação obrigatória (`vm63/patch/`).

**Como repetir.** Os scripts ficam fora do repositório, na máquina do autor, e
em `~/tese-review-2026-12-20/scripts/` nas VMs; são lançados por
`vm_launch.sh <rótulo> <script>`. Só um gate com DDS por vez na LAN — as VMs se
enxergam por multicast. Todo script de gate exporta `CYCLONEDDS_STATIC=1`.
