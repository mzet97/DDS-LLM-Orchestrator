# `control-panel` — painel web (`axum`) e supervisor local

> Crate: `src/rust/crates/control-panel/` · Binário `control-panel` (`control-panel.exe` no Windows) ·
> Substitui o painel legado Python (`src/control_panel/`).

## Propósito

Interface web nativa (`axum`) e supervisor de processos para operar o ecossistema Rust em **Linux e Windows**: iniciar/parar serviços do catálogo, aplicar presets (`minimal`, `cloud-openrouter`, `full-rust`, `mock-bench`), monitorar CPU/RAM/GPU do host, executar testes por crate Cargo ou suítes da dissertação, conversar via chat DDS SSE e inspecionar hosts de cluster.

## Como rodar

### Windows (nativo)
```powershell
cd src\rust
.\scripts\run-control-panel.ps1 -Release -OpenBrowser
# Opcional: com chat DDS real
.\scripts\run-control-panel.ps1 -Release -WithDds -Port 5000 -Domain 170
```

### Linux
```bash
cd src/rust
export CARGO_TARGET_DIR="$HOME/.cache/tese-rust-target"
CYCLONEDDS_STATIC=1 cargo run --release -p control-panel --features dds --bin control-panel
```

Servidor padrão: `http://127.0.0.1:8150` (ou `CP_SUPERVISOR_HOST` / `CP_SUPERVISOR_PORT`; o script Windows usa `5000`).

## Páginas e Rotas HTTP

| Página | Rota | Função |
|---|---|---|
| Dashboard | `GET /` | Presets rápidos, CPU/RAM/GPU reais (Linux `/proc` + Windows CIM), resumo do Catálogo Cloud M1 e processos |
| Serviços | `GET /services` | Catálogo de 9 binários Rust (`orchestrator`, `policy_engine`, `llm_gateway`, `mcp_gateway`, `observability`, `studio_node`, `submit_daemon`, `workflow_engine`, `det_responder`), spawn de agentes (`dds-gateway`/`cloud`/`mock`/`dds`/`http`, 8 slots, modelo M1) e logs com export `.log` |
| Testes | `GET /tests` | Descoberta automática dos 26 crates Rust (`cargo test -p <crate>`) + testes de dissertação (`baselines/py/tests/`), histórico JSONL |
| Chat | `GET /chat` | Envio SSE (`POST /api/chat/send`) com seletor de modelo Cloud M1 e **Perfil QoS definido pelo chamador** |
| Cluster | `GET /vms` | Status TCP dos hosts do inventário Ansible (sem vazar segredos) e stream SSE de playbooks (Linux) |
| Config | `GET /settings` | Visão da arquitetura atual, caminhos, status booleano de `OPENROUTER_API_KEY` e preferências persistidas |

### Novos/principais endpoints JSON

- `GET /api/health`, `GET /api/dashboard`, `GET /api/hardware`
- `GET /api/catalog/models` — retorna o snapshot somente-leitura de `config/models.openrouter.toml`, perfis QoS do chamador e `openrouter.api_key_present` (nunca expõe o segredo)
- `GET /catalog`, `GET /presets`, `POST /presets/:id/apply`, `POST /services/:name/{start,stop,restart}`, `POST /agents/start`
- `GET /api/tests`, `POST /api/tests/run`, `POST /api/tests/run-category`, `GET /api/tests/history`
- `GET /api/settings`, `POST /api/settings` (allowlist: `theme`, `default_preset`, `refresh_interval_ms`)

## Variáveis de Ambiente (`CP_*`)

`CP_PROJECT_ROOT`, `CP_SUPERVISOR_HOST`, `CP_SUPERVISOR_PORT`, `CP_LOG_DIR`, `CP_USER_CONFIG`, `CP_MODEL_CATALOG`, `CP_AGENT_ENGINE`, `CP_ANSIBLE_INVENTORY`, `DDS_DOMAIN`, além de overrides por binário (`CP_ORCHESTRATOR_BIN`, `CP_AGENT_BIN`, `CP_LLM_GATEWAY_BIN`, `CP_POLICY_ENGINE_BIN`, `CP_MCP_GATEWAY_BIN`, `CP_OBSERVABILITY_BIN`, `CP_STUDIO_NODE_BIN`, `CP_SUBMIT_DAEMON_BIN`, `CP_WF_RUN_BIN`, `CP_DET_RESPONDER_BIN`).

## Testes

```bash
cargo test -p control-panel
```

Cobre catálogo, presets, gestão de processos (Unix e Windows), hardware, descoberta de testes, mascaramento de segredos, settings roundtrip e não-bloqueio do runtime (`spawn_blocking`).

## Limites

- Sem `--features dds`, `/api/chat/send` devolve evento SSE de erro explícito (`build sem feature dds`).
- Execução de playbooks Ansible na aba `/vms` depende de `ansible-playbook` instalado no host (Linux/WSL); no Windows exibe status TCP do inventário.
- O painel é voltado a operação local/loopback e não implementa autenticação multi-tenant.
