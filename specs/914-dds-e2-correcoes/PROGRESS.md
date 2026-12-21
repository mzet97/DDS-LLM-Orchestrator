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

- Repos: workspace abriu a campanha em `993c269` e a lib em `edf3751` (ambos iguais ao `origin`). **Enviados:**
  `05a7c2c` (Marco 1: T01 e T02 T-914-06/07) e `72505cf` (Marco 2: T-914-08, 08b, 08c e o fechamento da T02), em
  `origin/fix/review-2026-12-18`. **Locais, ainda não enviados:** `8822048` (T-914-09/10, T04) e o fechamento da
  T04 — o próximo push é o marco "instrumento e CPU" (T05 e T06).
- VMs `.61`–`.64` ligadas; campanha em `~/dds-e2-2026-12-21/`. `ws` = `993c269` (referência); `ws-dev` = commit em
  desenvolvimento (hoje `8822048`) nas quatro. Na `.62` restam só `ws` e `ws-dev` (worktrees descartáveis e o alvo
  `dbg-cap4096` foram apagados; ≈ 6,4 GB livres). Na `.63`: alvo `chk`; é lá que rodam check, suíte sem DDS e suíte
  com DDS das crates (as execuções ficam em `runs/` da `.63`; E2 e bench ficam na `.62`).
- `studio-noded`: parado e **desabilitado** na `.61`, `.62` (unidade de sistema e de usuário) e `.64` (unidade de
  usuário), por decisão do autor. Reabilitar: `sudo systemctl enable --now studio-noded.service` e
  `XDG_RUNTIME_DIR=/run/user/1000 systemctl --user enable --now studio-noded.service`.
- Coordenador da fila: a segunda execução `--dds` fica no lock até a primeira acabar; depois de 60 s é recusada. Ele
  também recusa enquanto houver qualquer processo da campanha vivo em qualquer VM, inclusive `rustc` de build.
- Domínios: 231 para os experimentos; 232 e 210 para os testes de `cache_admission_dds`, 211 para o de fluxo de
  saídas, 117 para o observador do terminal (`output_ghost_final`), 84/86 para `writer_pool` — um por teste (os
  testes de um mesmo binário rodam em paralelo e se veem no mesmo domínio). O maior domínio válido é o 232; o 233
  não cria participante.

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
- **Achados abertos (dono T03):** a republicação do terminal recria chave de tarefa que já saiu do cache
  (`tasks_evicted` passa do número de tarefas: 12 055 no cliente para 4 090); a nova tentativa já tomada vira
  `FAILED(REASSIGN_NOT_VISIBLE)` aos 60 s; `PENDING` vencido fica sem desfecho.

## Próximos comandos

1. T03 (T-914-11 e T-914-12): os testes vermelhos já estão na árvore local — dois unitários em
   `state_machine.rs` (`transicao_de_expiracao_pending_para_failed`, `reassign_tomada_nao_vira_terminal`) e um de
   integração em `tests/reaper.rs` (`t914_pending_com_deadline_vencido_expira_com_causa_visivel`, domínio 232).
   `dev914.py push` → vermelho (`test914.sh -p orchestrator --lib state_machine` fora da fila; o de integração pela
   fila) → implementar expiração (`expire`, `decide_expiry`, `decide_expiry_visibility`, `expire_pending_tasks` no
   tick do monitor) e o desfecho `Taken` do republisher → verde → medir um ciclo de reaper com 5 000 tasks → commit.
2. T05 (WaitSet), T06 (instrumento), T07, T08, T09, T10, testes finais, matriz em release e relatório — nesta ordem,
   cada tarefa com o teste falhando antes e passando depois. Push ao fim do marco "instrumento e CPU".
