# Acompanhamento da fase 914

Última etapa comprovada e próximo comando, atualizados a cada etapa longa. Se o contexto for renovado, continuar
deste arquivo. Os ajudantes estão descritos em `scripts/README.md`; os originais ficam na máquina do autor, em um
diretório de trabalho fora do repositório (cópias versionadas em `scripts/`). Toda execução nas VMs passa pelo
coordenador:

```
VM_HOSTS=… VM_USER=… VM_PW=… python lan_coord.py status
VM_HOSTS=… VM_USER=… VM_PW=… python lan_coord.py run --vm 62 --label <rótulo> --timeout 1800 --dds --wait -- <script> <args>
```

## Estado (2026-12-22, UTC)

- Repos: workspace abriu a campanha em `993c269` e a lib em `edf3751` (ambos iguais ao `origin`). **Enviados:**
  `05a7c2c` (Marco 1: T01 e T02 T-914-06/07) e `72505cf` (Marco 2: T-914-08, 08b, 08c e o fechamento da T02), em
  `origin/fix/review-2026-12-18`. **Locais, ainda não enviados:** `8822048` e `64f1803` (T04), `d637346` e `3940d1c`
  (T03) e `19bad5a` (código da T05) — o próximo push é o marco "instrumento e CPU" (T05 e T06).
- VMs `.61`–`.64` ligadas; campanha em `~/dds-e2-2026-12-21/`. `ws` = `993c269` (referência); `ws-dev` = commit em
  desenvolvimento (hoje `19bad5a`, limpo, sem `wip.patch`) nas quatro. Binários de `19bad5a`: na `.63`,
  `target/chk/debug/` (`b_t05_chk`); na `.62`, `target/dbg-instr/debug/` (`b_t05_e2`). Na `.62` há também o worktree
  `ws-t03c` (`8822048` limpo, usado para o binário de controle da T03) e `bin/t03`, `bin/t03-ctrl` (binários do E2
  alternado; o atalho `bin/t03-t03` aponta para `bin/t03`); ≈ 6 GB livres. Na `.63`: alvo `chk`; é lá que rodam check,
  suíte sem DDS e suíte com DDS das crates (as execuções ficam em `runs/` da `.63`; E2 e bench ficam na `.62`), além de
  `bin/t05-antes/` e `bin/t05-depois/` (sonda e `studio-noded` de cada estado da T05).
- `studio-noded`: parado e **desabilitado** na `.61`, `.62` (unidade de sistema e de usuário) e `.64` (unidade de
  usuário), por decisão do autor. Reabilitar: `sudo systemctl enable --now studio-noded.service` e
  `XDG_RUNTIME_DIR=/run/user/1000 systemctl --user enable --now studio-noded.service`. **Nunca executar
  `~/dds-llm-rust/studio-noded`** (binário de produção de outubro; até `--help` inicia o serviço e trava a sessão): a
  instância de teste da T05 usa o binário da branch, compilado por `bins.sh`.
- Coordenador da fila: a segunda execução `--dds` fica no lock até a primeira acabar; depois de 60 s é recusada. Ele
  também recusa enquanto houver qualquer processo da campanha vivo em qualquer VM, inclusive `rustc` de build.
- Domínios: 231 para os experimentos; 232 para a expiração de `PENDING`, 228 para o ciclo de reaper, 210 para os testes
  de `cache_admission_dds`, 211 para o de fluxo de saídas, 117 para o observador do terminal (`output_ghost_final`),
  84/86 para `writer_pool`, 209/208/207 para os testes novos do WaitSet — um por teste (os testes de um mesmo binário
  rodam em paralelo e se veem no mesmo domínio). O maior domínio válido é o 232; o 233 não cria participante.
- Armadilhas que custaram tempo nesta etapa: `bins.sh` **não aplica** o `wip.patch` (só `check914.sh`/`test914.sh` o
  fazem) — um E2 na `.62` sobre `ws-dev` sujo do build anterior roda a árvore como ela está; conferir
  `difflinhas=…` no `summary.txt` antes de usar. Os ajudantes em Python não recebem `/z/…` do Git Bash com
  `MSYS_NO_PATHCONV=1` (viram `C:\z\…`): passar `Z:/…`. `dev914.py bundle <base>`: a base é o commit em que o
  `ws-dev` das VMs está, não o último commit local. `/proc/<pid>/status` só traz as trocas de contexto da thread
  principal: somar `/proc/<pid>/task/*/status`.

## Última etapa comprovada

- **T01 fechada — hipótese confirmada** (`REPORT.md` §1).
- **T02 fechada** (§2): T-914-06 e T-914-07 (barreira de 2 048 sob pressão, orçamento de bytes atômico), T-914-08
  (caches de LLM por família de chave e teto), T-914-08b (teto de chaves do cache de `TaskOutput`: 1 446 recusas →
  0) e T-914-08c (uma busca a menos em `upsert_task`: 246 ns contra 274 ns do controle).
- **T04 fechada** (§3): T-914-09 (tíquete com CAS entre cancelar e iniciar; resposta tipada; segundo prazo de 2 s) e
  T-914-10 (dreno com prazo próprio de 10 s; estourado, vira causa de FAILED). Vermelho `red_t04_1` (2 falharam);
  verde: `output_terminal` 11, `writer_pool` 19, `agent` 88; sobre `8822048`: `agent` 109 e `dds-dataspace` 114 em
  série, observador DDS com 1 ms (FAILED, nenhum final na malha) e com prazos normais (DONE, um final); E2
  `t04_e2` sem erro nem timeout (2 995, 4 090 e 2 567 tarefas).
- **T03 fechada** (§4): T-914-11 (`PENDING` sem dono com prazo vencido vira `FAILED(DEADLINE_EXCEEDED)`, publicado sem
  ownership e conferido no mesh) e T-914-12 (desfecho `Taken` do republisher; dono vivo não recebe terminal; o agente
  não reescreve terminal cuja chave saiu do cache). Vermelhos `red_t03_1`, `red_t03_2`, `red_t03_3` e o controle
  `red_t03_4`; verde: `state_machine` 21, `reaper` 6 em série (tomada: 124 s sem terminal; ciclo com 5 000 tasks em
  418 ms), `agent` 89 e em série 110/0/1, sobre `d637346` limpo. E2 alternado (3 rodadas, mesmo `dds-bench`): 128 w
  shared 4 034 → 5 933 (+47%), 128 w per-worker 2 577 → 5 697 (+121%), 64 w sem diferença.
- **T05 em fechamento:** sem nenhuma stream o WaitSet fica sem entidades e `dds_waitset_wait` não espera; o driver do
  `SharedWaitSet` girava parado. Correção em `19bad5a` (o próprio WaitSet anexado a si mesmo, cookie 0). Vermelho
  `red_t05_1` (7 passaram, 2 falharam: 228 e 220 wakeups em 500 ms); verde `grn_t05_waitset` 9 e, sobre o commit limpo,
  `c05_waitset` 9; fmt + clippy 0/0 com o patch (`chk_t05_1`, `1b`, `1n`, `2`) e sobre o commit (`c05_chk`, `c05_chkb`,
  `c05_chkn`). Antes × depois (`.63`, debug): sonda sem stream 11,0% → 0,0% de um núcleo, ~1 765 → ~1 troca de
  contexto/s; `studio-node` de teste com DDS e zero streams 11,7% → 0,00–0,02%.
- **Candidatos abertos:** no cliente, a admissão de terminais repetidos (T10); na lib, expor o status de ownership
  perdido do writer (`dds_get_ownership_lost_status`, P1-11) para o agente só republicar o terminal que perdeu a
  arbitragem; um strength entre o do cliente e o do agente para a expiração (§4.5).

## Próximos comandos

1. T05 (T-914-13 e T-914-14), fechamento: a cadeia `chain_t05g.sh` roda em série — checks (`c05_chk`, `c05_chkb`,
   `c05_chkn`: 0/0), `c05_waitset` (9) e as suítes `c05_dataspace`, `c05_agent`, `c05_client` e `c05_studio`
   (`test914.sh -p <crate> --features dds --no-fail-fast -- --test-threads=1`), terminando no E2 `t05_e2` (`.62`,
   `t01_run.sh ws-dev dbg-instr "w64:d12:shared w128:d12:shared w128:d12:per-worker"`, com as três variáveis
   `*_STATS_EVERY_MS=1000`). Se a cadeia for interrompida, conferir `lan_coord.py status` e rodar os passos que faltam.
   Depois: comparar o E2 com `t03_e2b` (3 008, 5 939 e 5 695 tarefas, sem erro nem timeout); fechar a seção 5 do
   `REPORT.md` (minuta fora do repositório, com dois trechos a preencher: validação sobre o commit limpo e E2) e o
   resumo da §0; copiar a evidência para `evidence/t05` (`vm_fetch.py` + `pack_runs.py`, das execuções `*t05*` da `.63`
   e `b_t05_e2`/`t05_e2` da `.62`); `tasks.md` para `[x]`; `pack_scripts.py` (o `t05_914.sh` ainda não está em
   `scripts/vm/`); `sweep914.py`; commit de fechamento.
2. T06 (instrumento), T07, T08, T09, T10, testes finais, matriz em release e relatório — nesta ordem, cada tarefa com
   o teste falhando antes e passando depois. Push ao fim do marco "instrumento e CPU".
