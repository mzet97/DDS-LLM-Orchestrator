# Gate de testes do workspace — Windows, 2026-12-09 (pós-remediação)

Comando: `powershell -NoProfile -ExecutionPolicy Bypass -File tools/ws_test.ps1`
(política de execução escopada ao processo; o script é bloqueado quando chamado direto).
`CARGO_TARGET_DIR` fora do SMB e `CYCLONEDDS_STATIC=1`.

## Resultado

| Métrica | Valor |
|---|---|
| Seções | 46 |
| Blocos `test result: ok` | 284 |
| Falhas de código | 0 |
| Bloqueios de ambiente | 3 |
| Saída do script | 2 (bloqueio de ambiente; 1 seria falha de código) |

## Bloqueios de ambiente

- `BLOQUEADO (ambiente): orchestrator-studio (default)`
- `BLOQUEADO (ambiente): orchestrator-studio (dds)`
- `BLOQUEADO (ambiente): studio-ssh (default)`

## Seções executadas

- agent (default)
- agent (dds)
- benchmarks (default)
- benchmarks (dds)
- client (default)
- client (dds)
- context-store (default)
- context-store (dds)
- control-panel (default)
- control-panel (dds)
- dds-contract (default)
- dds-contract (dds)
- dds-dataspace (default)
- dds-dataspace (dds)
- decision-router (default)
- decision-router (dds)
- det-responder (default)
- frontier-openai (default)
- frontier-runtime (default)
- frontier-runtime (dds)
- llm-gateway (default)
- llm-gateway (dds)
- luna-planner (default)
- luna-planner (dds)
- luna-planner (research-openai)
- mcp-gateway (default)
- mcp-gateway (dds)
- observability (default)
- observability (dds)
- openrouter (default)
- orch-common (default)
- orchestrator (default)
- orchestrator (dds)
- orchestrator-studio (default)
- orchestrator-studio (dds)
- policy-engine (default)
- policy-engine (dds)
- qos-nfcm (default)
- spike-interop (default)
- spike-interop (dds)
- studio-core (default)
- studio-node (default)
- studio-node (dds)
- studio-ssh (default)
- workflow-engine (default)
- workflow-engine (dds)

## Observações

- A primeira execução deste gate (antes da correção do rótulo) acusou
  `FALHOU: frontier-runtime (dds)` — `downstream_node_receives_resolved_artifact_input`.
  A correção (`79ee15e`) fez a seção passar: `frontier_path` com 13 testes, 0 falhas.
- A feature `security` **não** é coberta por este gate (ele roda `default`, `dds` e
  `research-openai`). A verificação local falhou por ambiente: o CycloneDDS com
  security exige OpenSSL de desenvolvimento, ausente neste host
  (`Could NOT find OpenSSL`). O job `dds-security` do `security.yml` instala
  `libssl-dev` no Ubuntu.
