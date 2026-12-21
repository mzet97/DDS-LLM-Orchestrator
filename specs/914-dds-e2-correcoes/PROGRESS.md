# Acompanhamento da fase 914

Última etapa comprovada e próximo comando, atualizados a cada etapa longa. Se o contexto for renovado, continuar
deste arquivo. As execuções nas VMs passam sempre pelo coordenador:

```
VM_USER=… VM_PW=… python C:/Users/mathe/.cache/tese-review/lan_coord.py status
VM_USER=… VM_PW=… python C:/Users/mathe/.cache/tese-review/lan_coord.py run --vm 62 --label <rótulo> --timeout 1800 --dds --wait -- <script> <args>
```

## Estado (2026-12-21, UTC)

- Repos: workspace `993c269` e lib `edf3751`, ambos limpos e iguais ao `origin` na abertura da campanha.
- VMs `.61`–`.64` ligadas; campanha em `~/dds-e2-2026-12-21/` (`setup.sh` rodou nas quatro; lib clonada na `.63` e na `.64`).
- `studio-noded`: parado e **desabilitado** na `.61`, `.62` (unidade de sistema e de usuário) e `.64` (unidade de usuário), por decisão do autor. Reabilitar: `sudo systemctl enable --now studio-noded.service` e `XDG_RUNTIME_DIR=/run/user/1000 systemctl --user enable --now studio-noded.service`.
- Coordenador da fila: `C:\Users\mathe\.cache\tese-review\lan_coord.py` (histórico em `lan_queue.json`).

## Última etapa comprovada

- Pré-registro (`PREREG_T914.md`) escrito antes da primeira execução.
- Build de controle em debug na `.62`: ver a entrada mais recente de `b_ctrl*` em `lan_coord.py status`.

## Próximo comando

T01 controle: `lan_coord.py run --vm 62 --label t01_ctrl --timeout 1200 --dds --wait -- t01_run.sh ws dbg-ctrl "w16:d12:shared w64:d12:shared w128:d12:shared w64:d12:per-worker w128:d12:per-worker w64:d6:shared w128:d6:shared"`
