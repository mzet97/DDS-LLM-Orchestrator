# WS_TEST_LINUX_2026-12-12 — gate de testes do workspace Rust

**Data:** 2026-12-12 · **VM:** 192.168.1.63 (Ubuntu) · **Código:** `1a51665`

## Comando e ambiente

```bash
cd /home/agent/frontier-verify/src/rust
. $HOME/.cargo/env
export CARGO_TARGET_DIR=$HOME/.cache/tese-rust-target
export CARGO_PROFILE_TEST_DEBUG=0
bash tools/ws_test.sh            # gate POR CRATE (default + dds + research-openai)
```

`CYCLONEDDS_STATIC=1` é aplicado pelo próprio gate nas seções `dds`.
`CARGO_PROFILE_TEST_DEBUG=0` é obrigatório nesta VM: com debug completo o
alvo de build não cabe nos 48 GB e o gate acusa falhas espúrias por
`No space left on device`.

## Resultado

```
GATE_EXIT=0
WS_TEST_FAIL=0
WS_TEST_ENV_BLOCKED=0
```

**46 seções**, todas verdes, **0** `FALHOU` e **0** `BLOQUEADO (ambiente)`:

agent (default/dds) · benchmarks (default/dds) · client (default/dds) ·
context-store (default/dds) · control-panel (default/dds) ·
dds-contract (default/dds) · dds-dataspace (default/dds) ·
decision-router (default/dds) · det-responder (default) ·
frontier-openai (default) · frontier-runtime (default/dds) ·
llm-gateway (default/dds) · luna-planner (default/dds/research-openai) ·
mcp-gateway (default/dds) · observability (default/dds) ·
openrouter (default) · orch-common (default) · orchestrator (default/dds) ·
orchestrator-studio (default/dds) · policy-engine (default/dds) ·
qos-nfcm (default) · spike-interop (default/dds) · studio-core (default) ·
studio-node (default/dds) · studio-ssh (default) ·
workflow-engine (default/dds)

Log integral na VM: `/tmp/ws_test_final2.log` (31 109 bytes). Disco ao final:
40 G usados, 5,8 G livres.

## Isolamento (regra operacional)

Este run foi feito com **uma única VM** executando testes DDS. Ver
`O4B_REGRESSION_EVIDENCE.md` §12: rodar o mesmo alvo em duas VMs
simultaneamente mistura participantes (mesmo domínio, mesmos `task_id` e
`agent_id`) e produz falhas que não existem no código.

## Histórico do mesmo dia

| # | Execução | Resultado |
|---|---|---|
| 1 | gate na .63 com a .62 ativa | `WS_TEST_FAIL=1` — `agent (dds)`, alvo `o4b_observer` (173,81 s) |
| 2 | `cargo test -p agent --features dds` sozinho na .63 | `AGENT_EXIT=0`, todos os alvos verdes; `o4b_observer` 2 passed em 117,05 s |
| 3 | mesmo alvo nas duas VMs, em paralelo | `agent_e2e` falhou **nas duas** (`completed_total` 4 ≠ 10); sozinho na .63 passa em 8,81 s |
| 4 | gate na .63 **isolado** | **verde** (`GATE_EXIT=0`) |

A falha da execução 1 é de ambiente (interferência entre VMs), não de código:
o mesmo alvo passa de forma reprodutível quando roda sozinho.

## Verificações complementares do mesmo dia

- **clippy** (`-D warnings`) em `dds-contract`, `workflow-engine`, `agent` e
  `orchestrator` na VM .62: limpo.
- **feature `security`**: `cargo test -p dds-dataspace --features dds,security
  --test security_smoke` na VM .62 → **2 passed**.
- **harness** (`baselines.cli`): `validate` OK, `dry-run` OK, `run-offline`
  (langgraph + maf, 6 runs, 6 concluídos, sem chamada paga) e `report` OK na
  VM .62 — evidência em `evidence/harness_offline/`.
