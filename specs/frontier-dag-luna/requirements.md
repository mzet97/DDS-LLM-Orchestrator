# requirements — requisito → prova (F0)

Requisitos derivados do prompt mestre do pacote e da arquitetura normativa.
"Prova" é o artefato/teste que evidencia o requisito; nenhum item é marcado
como cumprido sem execução registrada em `tests.md`.

| ID | Requisito | Prova planejada | Fase |
|---|---|---|---|
| REQ-FD-001 | QoS escolhido pelo usuário; nenhum modelo escolhe QoS | `luna-planner::request` + teste "nenhum campo de QoS no PlanProposal"; decisão determinística | F2/F4 |
| REQ-FD-002 | `#qos` obrigatório para executar; ausente ⇒ recusa | teste do parser e do gate | F2 |
| REQ-FD-003 | `#privacy:local_only` bloqueia antes de rede | teste sem chamada ao backend (contador de requisições) | F2/F3 |
| REQ-FD-004 | Parser estrito do bloco `---` com diagnóstico linha/coluna | testes de parser (válido/inválido/duplicado/desconhecido/aberto/code fence) | F2 |
| REQ-FD-005 | `request_id` nunca vem do texto livre | teste de geração/corroboração | F2 |
| REQ-FD-006 | Precedência admin > override por nó > QoS do workflow | teste de política | F2/F4 |
| REQ-FD-007 | System prompt versionado com hash; RUNTIME_CONTEXT separado da intenção | `prompt_hash` estável + teste de que o intent entra como dado | F3 |
| REQ-FD-008 | Responses API com `json_schema` estrito, `store:false`, sem tools | teste contra HTTP fake inspecionando o corpo enviado | F3 |
| REQ-FD-009 | Tratamento distinto de refusal / incomplete / 429 / 5xx / 400 / 401 / 403 / timeout / schema inválido | testes de fake server por caso | F3 |
| REQ-FD-010 | Budget em micro-USD bloqueia antes da chamada | teste de budget | F3 |
| REQ-FD-011 | Segredo só por ambiente; nunca em log/audit/arquivo | teste de redação + revisão de código | F3/F6 |
| REQ-FD-012 | Validação de DAG em Rust, com `dag::validate_candidate` como autoridade | testes de DAG (chain/fork-join/ciclo/limites) | F4 |
| REQ-FD-013 | `user_dag` imutável; `sequential` linear; `auto_dag` validado | testes de modo | F4 |
| REQ-FD-014 | `input_refs` só para saídas declaradas / chaves de entrada autorizadas | testes de binding | F4 |
| REQ-FD-015 | `final_node_id` existe e produz o formato pedido | teste de compilação | F4 |
| REQ-FD-016 | RBAC/allowlist de agentes e ferramentas; `tool` rejeitado (gate V10) | teste de tool proibido | F4 |
| REQ-FD-017 | `ExecutionPlan` imutável com `plan_hash` | teste de sensibilidade do hash | F4 |
| REQ-FD-018 | Plano persistido; recovery sem replanejar | teste de restart | F5 |
| REQ-FD-019 | `plan_only` ⇒ 0 Tasks em DDS real | teste de integração | F5 |
| REQ-FD-020 | Aprovação durável antes de materializar | teste de aprovação | F5 |
| REQ-FD-021 | `max_parallelism` como teto | teste de scheduler | F5 |
| REQ-FD-022 | Artefatos de predecessores chegam ao sucessor | teste de fan-in com conteúdo | F5 |
| REQ-FD-023 | Todas as saídas declaradas validadas; sem stall silencioso | teste de nó multi-saída | F5 |
| REQ-FD-024 | `EffectiveQos` refletido na Task (priority/model/stream) | teste de materialização | F5 |
| REQ-FD-025 | Nenhum Python no caminho de produção | `cargo tree` sem python/torch; binários Rust | F7 |
| REQ-FD-026 | Luna fora de EXP1–EXP4 | revisão de escopo + ausência de dependência | F7 |
| REQ-FD-027 | Sem regressão em EXP0 e gates da fase 900 | testes por crate verdes | F7 |
| REQ-FD-028 | Telemetria por workflow e auditoria JSONL sem segredos | testes de auditoria | F6 |
| REQ-FD-029 | `WorkflowResult` tipado com proveniência | validação contra o schema | F6 |
| REQ-FD-030 | Rollback por configuração | RUNBOOK + `DECISION_FRONTIER_DAG.json` | F8 |
