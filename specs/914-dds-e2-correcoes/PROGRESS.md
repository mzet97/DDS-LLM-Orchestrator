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

- Repos: workspace abriu a campanha em `993c269` (igual ao `origin`) e a lib em `edf3751` (igual ao `origin`).
  Commits da campanha até aqui: `4afd37e` (SDD e pré-registro), `9a0ffc9` (instrumentação opt-in + controle da T01),
  `ba35eba` (diagnóstico só com a feature `dds`), `d58e4e5`, `1b7497b` e `de48ca5` (T-914-06) e `56bf9a4` (T-914-07).
- VMs `.61`–`.64` ligadas; campanha em `~/dds-e2-2026-12-21/` (`setup.sh` rodou nas quatro; lib clonada na `.63` e na
  `.64`). Na `.62`: `ws` (clone de referência em `993c269`), `ws-dev` (worktree do commit em desenvolvimento),
  `ws-cap4096` (worktree descartável da variante de capacidade), alvos `dbg-ctrl`, `dbg-instr`, `dbg-cap4096`,
  `dbg-t02` e `bench`.
- `studio-noded`: parado e **desabilitado** na `.61`, `.62` (unidade de sistema e de usuário) e `.64` (unidade de
  usuário), por decisão do autor. Reabilitar: `sudo systemctl enable --now studio-noded.service` e
  `XDG_RUNTIME_DIR=/run/user/1000 systemctl --user enable --now studio-noded.service`.
- Coordenador da fila: a segunda execução `--dds` fica no lock até a primeira acabar; depois de 60 s é recusada.
- Domínios: 231 para os experimentos; 232 e 210 para os testes novos de `cache_admission_dds`, um por teste (os
  testes de um mesmo binário rodam em paralelo e se veem no mesmo domínio). O maior domínio válido no mapeamento de
  portas do RTPS é o 232 (`7400 + 250 × 232 = 65 400`); o 233 não cria participante.

## Última etapa comprovada

- **T01 fechada — hipótese confirmada** (`REPORT.md` §1): controle (`t01_ctrl3`), instrumentada (`t01_instr`),
  intervenções (`t01_i1_agente`, `t01_i2_cliente`, `t01_i3_ambos`), evidência em `evidence/t01/`.
- **T02 T-914-06 e T-914-07 fechadas** (`REPORT.md` §2): sobre `de48ca5` e `56bf9a4` a crate `dds-dataspace` inteira
  passa sem DDS (61 e 66 testes) e com DDS pela fila (96 e 101). No E2 de debug, nas mesmas células do controle, os
  timeouts somem: 64 workers fazem 2 883/2 883 e 128 workers 4 309/4 309 (`evidence/t02/t02_e2`). Caminho medido:
  sem regressão em T-914-06 e −15% em `push_output` em T-914-07 (`evidence/t02/bench`).
- Achado aberto: no cliente, a 128 workers, o cache de `TaskOutput` recusou 1 209 amostras por estar com 2 048
  chaves (`rejections_by_kind=Outputs=1209`) — T-914-08b.

## Próximos comandos

1. Marco 1: commit de fechamento da T01 e da T02 e push da branch.
2. T-914-08 (caches de LLM por família de chave) e T-914-08b (teto de chaves do cache de `TaskOutput`), cada uma com
   o teste falhando antes e passando depois.
3. T04 (escrita final), T03 (expiração, recuperação e ownership), T05 (WaitSet), T06 (instrumento), T07, T08, T09, T10,
   testes finais, matriz em release e relatório — nesta ordem, cada tarefa com o teste falhando antes e passando depois.
