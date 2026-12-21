# Acompanhamento da fase 914

Última etapa comprovada e próximo comando, atualizados a cada etapa longa. Se o contexto for renovado, continuar
deste arquivo. Os ajudantes estão descritos em `scripts/README.md`; os originais ficam na máquina do autor, em um
diretório de trabalho fora do repositório (cópias versionadas em `scripts/`). Toda execução nas VMs passa pelo
coordenador:

```
VM_HOSTS=… VM_USER=… VM_PW=… python lan_coord.py status
VM_HOSTS=… VM_USER=… VM_PW=… python lan_coord.py run --vm 62 --label <rótulo> --timeout 1800 --dds --wait -- <script> <args>
```

## Estado (2026-12-21, UTC)

- Repos: workspace abriu a campanha em `993c269` e a lib em `edf3751` (ambos iguais ao `origin`). **Marco 1 enviado:**
  `05a7c2c` está em `origin/fix/review-2026-12-18`. Commits depois dele: `8373a12` (T-914-08), `c199b38` e `896610e`
  (T-914-08b), `e734e99` (T-914-08c) e o fechamento destas três tarefas (evidência e relatório) — **Marco 2**.
- VMs `.61`–`.64` ligadas; campanha em `~/dds-e2-2026-12-21/`. `ws` = `993c269` (referência); `ws-dev` = commit em
  desenvolvimento (hoje `e734e99`) nas quatro. Na `.62`, além de `ws-dev`: `ws-b56` (`56bf9a4`, só para a comparação
  do §2.10), `ws-cap4096` e `ws-c199b38` (descartáveis), alvos `dbg-ctrl`, `dbg-instr`, `dbg-cap4096`, `dbg-t02` e
  `bench`; disco apertado (≈ 5 GB livres) — apagar `ws-cap4096`, `ws-c199b38` e o alvo `dbg-cap4096` quando não
  servirem mais. Na `.63`: alvo `chk`; é lá que rodam check, suíte sem DDS e suíte com DDS da crate (as execuções
  ficam em `runs/` da `.63`; E2 e bench ficam na `.62`).
- `studio-noded`: parado e **desabilitado** na `.61`, `.62` (unidade de sistema e de usuário) e `.64` (unidade de
  usuário), por decisão do autor. Reabilitar: `sudo systemctl enable --now studio-noded.service` e
  `XDG_RUNTIME_DIR=/run/user/1000 systemctl --user enable --now studio-noded.service`.
- Coordenador da fila: a segunda execução `--dds` fica no lock até a primeira acabar; depois de 60 s é recusada. Ele
  também recusa enquanto houver qualquer processo da campanha vivo em qualquer VM, inclusive `rustc` de build.
- Domínios: 231 para os experimentos; 232 e 210 para os testes de `cache_admission_dds`, 211 para o de fluxo de
  saídas, um por teste (os testes de um mesmo binário rodam em paralelo e se veem no mesmo domínio). O maior domínio
  válido é o 232; o 233 não cria participante.

## Última etapa comprovada

- **T01 fechada — hipótese confirmada** (`REPORT.md` §1).
- **T02 T-914-06 e T-914-07 fechadas** (`REPORT.md` §2.1–2.7): barreira de 2 048 removida sob pressão, recusa tipada,
  orçamento de bytes atômico; E2 de debug sem timeouts; `push_output` −15%.
- **T-914-08 fechada** (§2.8): limpeza dos caches de LLM por família de chave e teto do mapa de telemetria do
  `CloudEngine`; crate `agent` sobre `8373a12`: 95 sem DDS, 102 com DDS em série.
- **T-914-08b fechada** (§2.9): o cache de `TaskOutput` abre vaga sob pressão (resíduo de tarefa ausente primeiro,
  depois a terminal mais antiga; bloco de tarefa ativa nunca sai). Vermelho `red_outflow1` (1 552 de 5 000 blocos),
  verde `grn_outflow1` (5 000 de 5 000); sobre `896610e`: 72 sem DDS, 108 com DDS em série; E2 `t08b_fix` sem recusa.
- **T-914-08c fechada** (§2.10): a correção de 08b deixou o `contains_key` do DashMap fora de linha em `upsert_task`
  (+85 instruções por amostra, microbenchmark 4–5% acima do controle); o caminho passou a fazer um `get_mut` primeiro.
  Sobre `e734e99`: fmt + clippy 0/0 com e sem `dds`; 72 sem DDS, 108 com DDS em série; Criterion 246 ns contra 274 ns
  do controle; E2 `t08c_fix` sem recusa (4 030/4 030 a 128 workers em shared).
- **Achado aberto (dono T03):** a republicação do terminal recria chave de tarefa que já saiu do cache — `tasks_evicted`
  passa do número de tarefas (11 055 no cliente para 4 030; 20 295 em per-worker).

## Próximos comandos

1. Marco 2: commit de fechamento da T02 inteira (evidência, relatório e scripts) e push da branch.
2. T04 (T-914-09 e T-914-10, escrita final): tíquete com CAS cancelar × iniciar, resposta tipada, dreno dos blocos com
   prazo próprio; testes com `write_fn` injetado e barreiras (`tests/writer_pool.rs`, que só compila com
   `--features dds`) e observador DDS (`crates/agent/tests/output_ghost_final.rs`, domínio 117). O módulo
   `writer_pool` só existe com a feature `dds`.
3. T03 (expiração, recuperação e ownership, incluindo o achado da republicação), T05 (WaitSet), T06 (instrumento),
   T07, T08, T09, T10, testes finais, matriz em release e relatório — nesta ordem, cada tarefa com o teste falhando
   antes e passando depois. Na T10: caminho de pressão de `upsert_task` fora da função (`#[cold]`) com medição, e busca
   única nos demais upserts.
