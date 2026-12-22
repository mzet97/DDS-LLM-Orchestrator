# M0 — Inventário de inferência local (cloud-only OpenRouter)

Data: 2026-12-08. Escopo: **todos os pontos que iniciam inferência local,
selecionam GPU, forçam `local-only`, instanciam Python Laya ou usam modelos
GGUF**, com destino `desativar | arquivar | substituir | manter histórico`.

Método: inspeção direta da árvore (`grep`/leitura) — nenhuma alteração foi
feita nesta etapa. Nada foi apagado, movido ou regravado.

## 1. Runtime Rust (caminho ativo x arquivado)

| Caminho | Papel | Destino |
|---|---|---|
| `crates/agent/src/engine_cloud.rs` | engine cloud-only (OpenRouter, SSE -> `Chunk`); **default** de `--engine` | **substitui** o caminho local no runtime ativo |
| `crates/agent/src/engine_dds.rs` | publica `LLM.InferenceRequest` e consome `LLM.InferenceResult/Error` (salto DDS até o gateway/llama-server) | **arquivado** — só com `--engine dds --allow-local-inference` |
| `crates/agent/src/engine_http.rs` | inferência HTTP contra `llama-server` (`--llama-url`, default `http://localhost:8082`) | **arquivado** — só com `--engine http --allow-local-inference` |
| `crates/agent/src/main.rs` | CLI do agente; `--engine` default `cloud`; `--provider-constraint` default `local-only` | **manter**; ver achado A2 |
| `crates/agent/src/engine.rs` | `ProviderConstraint` (default do enum = `LocalOnly`) | **manter** (usado apenas pelos engines arquivados) |
| `crates/llm-gateway/` (`lib.rs`, `failover.rs`, `tests/gateway.rs`) | roteamento legado local x cloud; **sem binário** | **manter histórico** — fora do caminho ativo |
| `crates/workflow-engine/src/planner_http.rs` | planner HTTP contra `llama-server` local, usado por `wf-run` | **arquivar** (caminho legado `wf-run`; o ativo é `luna-run`/`frontier-runtime`) |
| `crates/client/src/bin/e2e_bench.rs` | bench E2E que submete tasks contra um `llama-server` | **manter histórico** — não usar na campanha cloud |

## 2. Fora do Rust

| Caminho | Papel | Destino |
|---|---|---|
| `src/llama_cpp/` (llama.cpp + `dds/` bridge; vários `build*`) | servidor de inferência local com ponte DDS | **arquivado** — não sobe no caminho ativo; binários e builds preservados |
| `src/agent/dds_agent/` (`proxy.py`, `__init__.py`) | proxy Python legado | **arquivado** — quebrado (sem entrypoint de CLI; `__init__` importa módulo inexistente) |
| `src/orchestrator/` (Python, incl. `llm_gateway` com `--provider local`) | runtime legado de referência funcional | **manter histórico** — fora do caminho ativo; Python não controla o pipeline DDS |
| `src/automation/` | playbooks Ansible/benchmark que sobem `llama-server` | **manter histórico** — resultados preservados; não usar na campanha cloud |
| `models/` (9 arquivos GGUF) | pesos locais | **manter histórico** — nunca apagar |
| `src/rust/workers/laya-worker/` | worker Laya (classificador Q12) + `tools/llm_planner.py` | **manter disabled** (já fora do runtime; pesquisa) |

## 3. Baselines (M6)

| Caminho | Papel | Destino |
|---|---|---|
| `src/rust/baselines/py/baselines/providers/llama.py` | provider de inferência local dos baselines Python | **desativar na campanha cloud** — M6 exige OpenRouter nos baselines, preservando a lógica de cada framework |
| `src/rust/baselines/py/baselines/providers/deterministic.py` | provider determinístico (resposta fixa) | **manter** — é o insumo do modo A (infra-only) do M7 |

## 4. Achados que afetam o contrato experimental

**A1 — o salto `LLM.*` sai da malha no caminho cloud.** Verificado por leitura:
quem publica `LLM.InferenceRequest` e consome `LLM.InferenceResult/Error` no
Rust é **apenas** `engine_dds.rs`. Com `--engine cloud` (default) o agente
chama o OpenRouter diretamente e publica `TaskOutput` — os tópicos
`LLM.InferenceRequest`, `LLM.InferenceResult` e `LLM.InferenceError` **não
são exercitados** pelo caminho ativo, e `ServerStatus` fica sem writer ativo
(é publicado pela ponte C++/gateway). Consequência para a dissertação: a
comparação DDS x MAF x LangGraph mede coordenação de workflow, **sem** o salto
de pedido de inferência na malha. Isso precisa estar explícito na emenda
metodológica (M7) e na seção de arquitetura (M10).

**A2 — `--provider-constraint` default `local-only` com `--engine cloud`.**
O campo é serializado em `LLM.InferenceRequest`, que o engine cloud não
publica; portanto não há efeito funcional no caminho ativo, mas o default
contraria a semântica cloud-only e confunde a leitura da CLI. Decisão
registrada: manter o default do enum (compatibilidade com os engines
arquivados) e corrigir na documentação/CLI em M9 — **não** alterado agora.

**A3 — não há metadado de controle de versão neste host.** `git rev-parse` em
`Z:\tese` retorna *not a git repository*; o baseline do M0 foi registrado por
hash de arquivo em `CLOUD_ONLY_FREEZE.json`.

## 5. Não verificado nesta etapa (pendente)

- Quais dos demais tópicos do contrato (Context.*, ToolCall.Request,
  Security.*, Execution.Trace, QoS.*) têm writer no caminho ativo cloud — a
  verificação cobriu apenas `LLM.*` e `ServerStatus`.
- Se algum script em `src/automation/` ainda é invocado por alguém fora da
  campanha histórica.
- O estado do `build` do `src/llama_cpp/` nas VMs (não inspecionado).
