# Acompanhamento da fase 914

Última etapa comprovada e próximo comando, atualizados a cada etapa longa. Se o contexto for renovado, continuar
deste arquivo. As execuções nas VMs passam sempre pelo coordenador:

```
VM_USER=… VM_PW=… python C:/Users/mathe/.cache/tese-review/lan_coord.py status
VM_USER=… VM_PW=… python C:/Users/mathe/.cache/tese-review/lan_coord.py run --vm 62 --label <rótulo> --timeout 1800 --dds --wait -- <script> <args>
```

## Estado (2026-12-21, UTC)

- Repos: workspace abriu a campanha em `993c269` (igual ao `origin`) e a lib em `edf3751` (igual ao `origin`).
- VMs `.61`–`.64` ligadas; campanha em `~/dds-e2-2026-12-21/` (`setup.sh` rodou nas quatro; lib clonada na `.63` e na `.64`).
  Na `.62`: `ws` (clone de referência em `993c269`), `ws-dev` (worktree do commit em desenvolvimento), alvos `dbg-ctrl`.
- `studio-noded`: parado e **desabilitado** na `.61`, `.62` (unidade de sistema e de usuário) e `.64` (unidade de usuário), por decisão do autor. Reabilitar: `sudo systemctl enable --now studio-noded.service` e `XDG_RUNTIME_DIR=/run/user/1000 systemctl --user enable --now studio-noded.service`.
- Coordenador da fila: `C:\Users\mathe\.cache\tese-review\lan_coord.py` (histórico em `lan_queue.json`).

## Última etapa comprovada

- T-914-03 (T01 controle, rótulo `t01_ctrl3`, `.62`, debug, domínio 231, seed 7, 7 pares válidos): ver
  `evidence/t01/t01_ctrl3/{summary.txt,ANALISE.txt,manifest.txt,SHA256SUMS.txt}`. Em toda corrida saturada a primeira
  recusa de cache do agente e a do bench ocorrem com ≤ 3,3 ms de diferença, nenhum ID com falha foi enviado antes dela,
  nenhum ID ok foi enviado depois, e o agente concluiu exatamente 2.048.
- T-914-04 em andamento: instrumentação opt-in (`DDS_CACHE_STATS_EVERY_MS`, `AGENT_STATS_EVERY_MS`,
  `BENCH_STATS_EVERY_MS`) com fmt e clippy verdes na `.63` (`chk_instr3`).

## Próximo comando

```
python C:/Users/mathe/.cache/tese-review/dev914.py bundle
python C:/Users/mathe/.cache/tese-review/lan_coord.py run --vm 62 --label b_instr --timeout 1500 --wait -- bins.sh ws-dev dbg-instr debug
python C:/Users/mathe/.cache/tese-review/lan_coord.py run --vm 62 --label t01_instr --timeout 1500 --dds --wait -- t01_run.sh ws-dev dbg-instr "w16:d12:shared w64:d12:shared w128:d12:shared w64:d12:per-worker w128:d12:per-worker w64:d6:shared w128:d6:shared" DDS_CACHE_STATS_EVERY_MS=1000 AGENT_STATS_EVERY_MS=1000 BENCH_STATS_EVERY_MS=1000
```

Depois: `cap914.sh 4096` → `bins.sh ws-cap4096 dbg-cap4096 debug` → três execuções da T-914-05 (só agente, só cliente,
ambos em 4.096), análise com `analyze_t01.py`, classificação no `PREREG_T914.md` §1.3.
