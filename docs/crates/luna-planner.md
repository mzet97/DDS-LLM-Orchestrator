# `luna-planner` — planejador DAG de fronteira (QoS do chamador)

> Crate: `src/rust/crates/luna-planner/` · Biblioteca pura (sem dependência direta de CycloneDDS) ·
> Validada em larga escala em **EXP6-B** (`100 prompts × 5 reps = 500 chamadas` em `openai/gpt-6-luna`).

## Propósito

Traduzir pedidos de usuário com diretivas explícitas em planos DAG validados e compilados para o `workflow-engine`:

1. **Parser estrito de tags (`tags.rs`):** lê o bloco inicial delimitado por `---` (`qos`, `mode`, `max_parallelism`, `deadline_ms`, `budget_microusd`, `output_format`, `approval`, `privacy`).
2. **Regra central (ADR-01):** **QoS é sempre do usuário.** A decisão emitida por `wire.rs` é 100% determinística a partir da tag `qos` informada pelo chamador — nenhum modelo de IA escolhe ou sobrescreve QoS.
3. **Proposta v2 (`proposal_v2.rs`, `prompt_v2.rs`, `backend_openrouter.rs`):** envia o contexto de agentes e ferramentas disponíveis ao planner (`openai/gpt-6-luna`, schema estrito `plan-proposal.v2`) para propor nós, arestas de dependência, uso de ferramentas e tier por nó.
4. **Compilador e validação determinística (`compiler_v2.rs`, `token_policy.rs`):**
   - Resolve modelos exclusivamente a partir do catálogo versionado (`ModelCatalog`) — nunca aceita nomes de modelo vindos diretamente do texto do LLM;
   - Preserva `TierChoice` explícito do usuário quando definido;
   - Valida aciclicidade do DAG, referências de nós, allowlist de ferramentas e tetos de tokens por nó (`GenerationProfile`: `standard-16k`, `standard-32k`, `extended-64k`, `stress-128k`, `model-max`) contra o orçamento agregado (fail-closed);
   - Gera `plan_hash` determinístico (`digest.rs`) e projeções `Workflow.PlanMeta` / `Workflow.NodeTiers` (`plan_meta.rs`).

## Resultados Medidos (EXP6-B, `n=500` live)

- **100,0%** conformidade com JSON Schema estrito (`plan-proposal.v2`);
- **99,8%** (499/500) aciclicidade/consistência de referências DAG (o único desvio de acentuação em nome de nó foi rejeitado de forma segura pelo validador determinístico);
- **100,0%** preservação do perfil de QoS definido pelo chamador;
- **91,2%** fidelidade semântica exata 5/5 (100,0% na classe `dag_with_tools`).

## Testes

```bash
cargo test -p luna-planner
```

Cobre parser de tags, projeções wire v1/v2/v3, compilação v2, política de tokens, backend mock e auditoria 100% offline.

## Limites

- Feature `research-openai` (backend direto OpenAI) existe apenas para fins de pesquisa; o caminho ativo usa `backend_openrouter` (`openrouter`).
- O planejador não executa tasks nem acessa DDS diretamente — a execução e o journal SQLite pertencem ao `workflow-engine` / `frontier-runtime`.
