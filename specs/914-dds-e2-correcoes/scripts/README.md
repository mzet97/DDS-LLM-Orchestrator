# Scripts da campanha 914

Cópias versionadas (sem endereços da LAN, sem credenciais, sem caminhos de usuário) dos ajudantes usados na campanha.
Os originais ficam na máquina do autor; quando um deles muda, a cópia é regenerada.

Regras que valem para todos:

- todo tooling roda nas VMs do cluster; na máquina do autor só edição, git e a coordenação;
- credenciais só pelas variáveis de ambiente `VM_USER` e `VM_PW` (transitórias; nada é gravado); os endereços vêm de
  `VM_HOSTS` (ips separados por vírgula);
- uma execução com participante DDS por vez na LAN, sempre lançada pelo coordenador;
- `CYCLONEDDS_STATIC=1` e `CARGO_INCREMENTAL=0` em todo script de VM (`lib914.sh`), alvo de cargo por árvore/perfil.

## `maquina/` — rodam na máquina do autor

| Script | Para quê |
|---|---|
| `lan_coord.py` | coordenador único da fila de DDS: `status`; `run --vm 62 --label X --timeout N --dds --wait -- <script> <args>`; `log --vm 62 --label X`. A segunda execução `--dds` fica no lock até a primeira acabar e é recusada depois de 60 s. Histórico em `lan_queue.json`, ao lado do script |
| `dev914.py` | edição no Windows, fmt/clippy na VM: `scripts` (envia `vm/*.sh` e `vm/*.py`), `push` (`git diff HEAD` → `wip.patch`; arquivo novo precisa de `git add -N`), `bundle` (commits → `ws-dev`; a base default é `origin/<branch>` — depois de um push direto, passe o commit em que as VMs estão: `bundle <commit>`), `unwip` (remove o `wip.patch`, para conferir o commit limpo), `fmt-pull`, `run` (fora da fila, só alvo sem DDS; os argumentos chegam sem expansão de `$`), `sh`. O `fetch` não funciona: use `vm_fetch.py` |
| `vm_fetch.py` | copia arquivos da VM (leitura; pula arquivos > 8 MB): `vm_fetch.py <ip> <dir local> <caminho relativo ao home>...` |
| `analyze_t01.py` | casa o JSONL do cliente com os logs do agente e do bench: desfechos, instante da primeira recusa, contadores finais, série por segundo (`--serie`) |
| `recon_t01.py` | cadeia de eventos dos primeiros IDs com falha (envio, admissão, execução, leitura), IDs anonimizados |
| `pack_evidence.py` | monta a pasta de evidência de uma execução: manifest, resumos, análises e somas SHA-256 de todos os brutos |
| `pack_runs.py` | empacota execuções de gate (teste, clippy, fmt, bench, traço) já baixadas: `INDEX.txt` com commit, estado da árvore e resultado de cada uma, e somas SHA-256 |
| `tabela_e2.py` | tabela por célula a partir das pastas de evidência: registros/ok/falhas, janela, vazão útil, CPU e RSS máximo de agente e cliente (`--md` para Markdown) |

## `vm/` — rodam nas VMs, em `~/dds-e2-2026-12-21/scripts/`

| Script | Para quê |
|---|---|
| `lib914.sh` | biblioteca comum: ambiente, manifest por execução (`manifest_begin/src/bin/end`), `spawn` com limpeza por PID |
| `setup.sh` | cria o diretório da campanha, clona o workspace e a lib, cria o worktree `ws-dev` |
| `launch.sh` | inicia um script em sessão própria (`setsid nohup`), com o rótulo em `LABEL914` |
| `fetch914.sh` | põe `ws-dev` no commit enviado por bundle |
| `bins.sh` | compila `agent`, `dds-bench`, `orchestrator` e `studio-noded` (feature `dds`) numa árvore e num alvo próprios. **Não aplica o `wip.patch`**: compila a árvore como ela está — o `summary.txt`/manifest gravam `difflinhas`; conferir antes de usar o binário como evidência de uma mudança |
| `check914.sh` | aplica o `wip.patch` e roda `cargo fmt --check` + clippy (`-D warnings`, `--all-targets`; default: `dds-dataspace`, `agent` e `benchmarks` com `--features dds`); deixa os arquivos formatados para buscar |
| `test914.sh` | aplica o `wip.patch` e roda `cargo test` com os argumentos dados. A crate inteira com DDS roda como o gate do repositório: `-p <crate> --features dds --no-fail-fast -- --test-threads=1` (os testes de um binário em paralelo se atrapalham no mesmo domínio); para `agent`, construir antes o binário do orchestrator (`bins.sh ws-dev chk debug`) |
| `t01_run.sh` | pares agente × `dds-bench` (E2, domínio 231), com amostragem de CPU/RSS; aceita `AGENT_BIN`, `BENCH_BIN`, `AGENT_SRC`, `BENCH_SRC` para as variantes de capacidade |
| `cap914.sh` | worktree descartável com a capacidade de tasks trocada |
| `hold914.sh` | segura a fila por N segundos sem abrir DDS (teste do coordenador) |
| `bench914.sh` | um benchmark Criterion em release num alvo próprio, só em árvore limpa; os argumentos do Criterion vão direto, sem `--`: `bench914.sh <árvore> <alvo> <bench> --save-baseline <nome>` (controle) ou `--baseline <nome>` (candidato) |
| `perfstat914.sh` | instruções, ciclos e desvios mal previstos de um benchmark Criterion por iteração, sob `perf stat` (pelo `sudo` quando o usuário não conta eventos; não muda configuração do sistema), duas rodadas por árvore: `perfstat914.sh <árvore> <filtro> [segundos]`. Chama o binário com `--bench`: sem essa bandeira o Criterion roda em modo de teste (uma iteração). O Criterion roda dentro de `runs/<rótulo>/` (dados em `criterion/`, propriedade devolvida ao usuário no fim): sob `sudo` ele gravaria `target/criterion` da árvore como root |
| `dis914.sh` | compara o código de máquina das funções que casam um padrão em dois binários: mesmas instruções ou não, alvos de `call` que mudaram, alinhamento de começo e de voltas de laço: `dis914.sh <binário A> <binário B> <padrão>` (caminho relativo = `$R/bin/`) |
| `trace914.sh` | roda outro script da campanha com o rastreamento do CycloneDDS ligado (diagnóstico; o traço vai para `runs/<rótulo>/trace.log`): `trace914.sh <categorias\|-> <script> <args...>` |
| `t05_914.sh` | T05 (`SharedWaitSet` em repouso): `build <antes\|depois>` compila sonda e `studio-noded` da árvore da campanha; `probe <variante> <vazio\|ocioso\|drenado\|backlog> <janela_ms>` e `studio <variante> <sem_dds\|dds_zero> <janelas> <segundos>` medem CPU (`/proc`, todas as threads), trocas de contexto (`/proc/<pid>/task/*/status`), primeira entrega e desligamento |
| `t06_ab.sh` | T06 (instrumento em release): mede E2 (`per-worker`/`shared` × `status`/`stream`), E4 (`static`/`QoS_Critical` × `serialized`/`open`) e E5 na mesma VM, com CPU/RSS e contadores separados |
| `t07_ab.sh` | T07 (`AGENT_CONFIRM_DELAY_MS` 50/25/10 ms em release): 5 triplas alternadas com 1 agente × 64 slots, 5 triplas com 3 agentes × 22 slots + jitter 15 ms, e 3 ensaios `kill -9` com orchestrator; analisa via `analyze_t07.py` |
| `analyze_t07.py` | analisa logs `claim_phases` e JSONL do `t07_ab.sh`: medianas das 6 fases monotônicas, contagem bruta de duplicatas por `(task_id, retry_count)` e p50/p95/p99 |
| `t09_lib.sh` / `t09_apply_exp.py` | T09 na `.63`: ensaio reprodutível (`=3.1.2`), cópia descartável experimental (`=3.1.3` + `[patch.crates-io]` + `Loan::last()` + falha de conversão) e os gates de CI/MSRV/doctests da biblioteca |
| `t09_san.sh` | T09 na `.64`: Miri em `cyclonedds::error::tests` e ASan estático em `cyclonedds --test loan_last` |
| `t10_prof.sh` | T10 na `.62`: Criterion (`cache_hotpath`, `cache_hasher`, `write_loan` com `--save-baseline`/`--baseline`) e DHAT (`dhat_cache_profile`) comparando `ws` (`993c269`) vs `ws-dev` |
| `t11_final_61.sh` | T-914-21 na `.61`: os 7 comandos finais do Prompt Master (`fmt`, `t809`, `writer_pool`, `shared_waitset`, `output_ghost_final`, `tools/ws_clippy.sh`, `tools/ws_test.sh`) no commit entregue |
| `t11_final_63.sh` | T-914-21 na `.63`: 7 suítes novas da fase 914 + 5 checks `--features security` + build `--release` do `studio-noded` e sonda do WaitSet |
| `t11_final_64_nodds.sh` / `t11_final_64_asan.sh` | T-914-21 na `.64`: `tools/ws_tsan.sh` + Miri (caminhos Rust puros modificados) e ASan estático (sem novas supressões) nos 4 cenários DDS/FFI afetados |
| `t12_matrix.sh` / `analyze_t12.py` | T-914-22 na `.62` (`--release`, domínio 231): A/B 5 pares alternados (16/64/128w × 12 s, mesmo instrumento `v2`) + controles ponta-a-ponta `993c269`, sustentado 95 s (64/128w) e 5 cenários de sobrecarga/falha |
| `t12_studio_rel.sh` | T-914-22 na `.63` (`--release`, domínio 231): `studio-noded` sem/com DDS (30 s estabilização + 3×60 s + SIGTERM) e sonda `vazio`/`ocioso` (3×60 s) |

## Como reproduzir a T01 (`REPORT.md` §1)

Na máquina do autor, com `VM_HOSTS`, `VM_USER` e `VM_PW` definidos e o workspace em `fix/review-2026-12-18`:

```
python dev914.py scripts
# pela SSH, uma vez: bash ~/dds-e2-2026-12-21/scripts/setup.sh
python dev914.py bundle                                   # ws-dev no commit desejado
python lan_coord.py run --vm 62 --label b_ctrl --wait -- bins.sh ws-dev dbg-ctrl debug
python lan_coord.py run --vm 62 --label t01_ctrl --timeout 1500 --dds --wait -- t01_run.sh ws-dev dbg-ctrl \
  "w16:d12:shared w64:d12:shared w128:d12:shared w64:d12:per-worker w128:d12:per-worker w64:d6:shared w128:d6:shared"
```

A corrida instrumentada acrescenta `DDS_CACHE_STATS_EVERY_MS=1000 AGENT_STATS_EVERY_MS=1000 BENCH_STATS_EVERY_MS=1000`.
A variante de capacidade: `cap914.sh 4096`, `bins.sh ws-cap4096 dbg-cap4096 debug` e, no `t01_run.sh`,
`AGENT_BIN=…/target/dbg-cap4096/debug/agent AGENT_SRC=…/ws-cap4096` (e o par `BENCH_BIN`/`BENCH_SRC`).

Depois de cada execução: `vm_fetch.py <vm> <dir local> /home/<usuário>/dds-e2-2026-12-21/runs/<rótulo>` e
`pack_evidence.py <dir baixado>/<rótulo> <dir de evidência>`.

Os brutos (logs, JSONL, `res.csv`) ficam na VM; a evidência versionada leva manifest, resumos, análises e as somas
SHA-256 de todos os arquivos da execução. Nas cópias versionadas o usuário da VM sai como `<HOME>` e os endereços da
LAN como `<LAN>` (o mesmo vale para os pacotes do `pack_runs.py`).

## Como reproduzir a T02 (`REPORT.md` §2)

Ciclo de uma mudança (edição no Windows, tooling na VM):

```
python dev914.py push                                             # git diff HEAD -> wip.patch
python dev914.py run --vm 63 --label chk_X -- check914.sh         # fmt + clippy (com --features dds)
python dev914.py fmt-pull --vm 63 --label chk_X                   # traz os arquivos formatados; push de novo se mudou
python dev914.py run --vm 63 --label t_X -- test914.sh -p dds-dataspace --features dds --lib
git commit ...  &&  python dev914.py bundle  &&  python dev914.py unwip   # valida em cima do commit limpo
```

Teste que abre DDS passa pela fila: `lan_coord.py run --vm 63 --label X --timeout N --dds --wait -- test914.sh -p
dds-dataspace --features dds --test cache_admission_dds`. Um domínio por teste do mesmo binário (232 e 210), porque o
`cargo test` os roda em paralelo; o maior domínio válido é o 232.

O E2 antes/depois usa os mesmos comandos da T01 com `bins.sh ws-dev dbg-t02 debug` e os mesmos sete casos. A tabela por
célula sai de `tabela_e2.py antes=<pasta> depois=<pasta> --md`.

Controle de desempenho do caminho medido, em árvore limpa e antes de editá-lo:
`lan_coord.py run --vm 62 --label b_ctrl --wait -- bench914.sh ws-dev bench cache_hotpath --save-baseline ctrl_<sha>`;
o candidato usa `--baseline ctrl_<sha>` (o `--` isolado é só o separador do `lan_coord.py`).

Quando um benchmark muda sem o fonte do caminho ter mudado, separar código de colocação antes de concluir
(`REPORT.md` §2.10): `perfstat914.sh <árvore> topic_caches_upsert_and_read_task 8` alternando as árvores, e
`dis914.sh cache_hotpath-<árvore>-<sha> cache_hotpath-<outra>-<sha> 'TopicCaches::upsert_task$'` sobre as cópias
em `$R/bin/` (o `perfstat914.sh` é quem as cria).

## Como reproduzir a T03 (`REPORT.md` §4)

Os vermelhos e os verdes de orquestrador e agente: `test914.sh -p orchestrator --features dds --test reaper --
--test-threads=1` pela fila (arquivo inteiro, 6 testes, ≈ 3 min; o da tentativa tomada observa 124 s) e
`test914.sh -p orchestrator --features dds --lib state_machine` fora da fila. O ciclo de reaper com 5 000 tasks está no
arquivo `reaper` e imprime a duração.

O E2 antes/depois alternado troca só o binário do agente, com o mesmo `dds-bench`. O controle vem de um worktree limpo
no commit de partida, pela SSH, uma vez:

```
git -C ~/dds-e2-2026-12-21/ws worktree add --detach ../ws-t03c <commit de partida>
python lan_coord.py run --vm 62 --label b_ctrl --wait -- bins.sh ws-t03c dbg-instr debug
# copiar agent e dds-bench desse build para $R/bin/ctrl/ (os dois builds usam o mesmo alvo e se sobrescrevem)
python dev914.py push
# na VM: cd ws-dev && git reset -q --hard && git clean -fdq && git apply ../scripts/wip.patch
python lan_coord.py run --vm 62 --label b_cand --wait -- bins.sh ws-dev dbg-instr debug      # copiar para $R/bin/cand/
```

Cada rodada é um `t01_run.sh` pela fila com `AGENT_BIN=$R/bin/<variante>/agent BENCH_BIN=$R/bin/<variante>/dds-bench
AGENT_SRC=$R/<árvore> BENCH_SRC=$R/<árvore>`, alternando as variantes; a tabela sai de `tabela_e2.py` sobre as pastas
empacotadas.

## Como reproduzir a T05 (`REPORT.md` §5)

Na `.63` (com `ws-dev` no commit alvo):

```
python dev914.py run --vm 63 --label b_t05_depois -- t05_914.sh build depois
python lan_coord.py run --vm 63 --label p_t05_depois_vazio --timeout 300 --dds --wait -- t05_914.sh probe depois vazio 60000
python lan_coord.py run --vm 63 --label s_t05_depois_dds_zero --timeout 400 --dds --wait -- t05_914.sh studio depois dds_zero 3 60
python lan_coord.py run --vm 63 --label c05_dataspace --timeout 1800 --dds --wait -- test914.sh -p dds-dataspace --features dds --no-fail-fast -- --test-threads=1
```

Nunca executar o `studio-noded` de produção instalado fora da campanha (`t05_914.sh studio` usa sempre `$R/bin/t05-<variante>/studio-noded`).
