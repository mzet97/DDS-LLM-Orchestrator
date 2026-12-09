# ADR-09 — Inferência cloud-only via OpenRouter (cloud-inference-openrouter-v1)

- **Status:** aceito (direção aprovada pelo autor em 2026-12-08); escopo
  congelado por este ADR.
- **Data:** 2026-12-08
- **Relacionados:** ADR-01 (autoridade de QoS), ADR-03 (catálogo v2),
  ADR-07 (backend do planner), ADR-08 (custo do planner)

## Contexto

O runtime ativo dependia de inferência local (`llama.cpp` com ponte DDS,
`llama-server` HTTP, gateway com roteamento local x cloud). Para a campanha
confirmatória, isso exige GPU, binários estáticos e modelos GGUF, e acopla a
medição de coordenação ao desempenho do modelo local. O plano Cloud-Only
OpenRouter (M0–M10) substitui a inferência local por um único egress externo,
mantendo Rust, CycloneDDS, `workflow-engine`, QoS por tags e os contratos.

## Decisão

1. **Fronteira.** O agente Rust chama o OpenRouter por HTTPS e publica o
   resultado em `TaskOutput`; o planner Luna também usa OpenRouter
   (`openrouter` crate, egress único `https://openrouter.ai/api/v1`).
2. **Sem inferência local no caminho ativo.** `--engine cloud` é o default;
   `dds`/`http` exigem `--allow-local-inference` (reprodução histórica).
   Nenhum artefato local é apagado.
3. **Gasto nunca automático.** Chamadas pagas exigem `--allow-paid-api` e teto
   de orçamento; sem chave, sem chamada.
4. **Modelo por nó vem do catálogo, não do texto do LLM.** Luna propõe
   `difficulty_tier`; o compilador Rust resolve o modelo pelo catálogo; tier
   do usuário é imutável; **não há fallback entre tiers**.
5. **Tier não é QoS.** QoS continua autoridade do usuário (`#qos`), aplicada
   pelo Rust; nenhum modelo altera prioridade de transporte.
6. **Privacidade.** `#privacy:local_only` é rejeitado antes de qualquer
   chamada externa (inclusive o planejamento).

## Consequências

- O runtime ativo roda sem GPU, sem Python e sem `llama-server`.
- Custo e latência passam a ter componente externo, não determinístico.
- **Perda do salto `LLM.*` na malha** (achado A1 do `M0_INVENTORY.md`):
  `LLM.InferenceRequest/Result/Error` e `ServerStatus` deixam de ser
  exercitados no caminho ativo. A tese deve declarar que a comparação mede
  coordenação de workflow, não o transporte do pedido de inferência.
- Os baselines MAF/LangGraph precisam migrar **apenas** o backend de inferência
  para OpenRouter (M6), preservando a lógica de cada framework.

## Riscos

| Risco | Mitigação |
|---|---|
| Dependência externa (disponibilidade, mudança de provedor upstream) | Pin de endpoint quando possível; registrar variação; `allow_fallbacks=false` no planner |
| Custo | `--allow-paid-api` + teto; reserva atômica no budget; `planner_calls` + reserva no journal; dry-run de orçamento antes da campanha |
| Dados privados | Gate `#privacy`; nada de anexos a terceiros sem autorização; sem segredo em log |
| Jitter/variabilidade do provedor | Repetições independentes, ordem intercalada, p50/p95/p99, congelar modelos/prompts/config |
| Comparabilidade com EXP1–EXP4 | Modos A (infra-only determinístico), B (cloud-fixed) e C (cloud-tiered) separados; emenda versionada **antes** de coletar |
| Reversibilidade | Engines locais e artefatos permanecem atrás de flag; contratos v1/v2 byte-idênticos |

## Reversibilidade

Voltar ao caminho local exige apenas `--engine dds|http --allow-local-inference`
(agente) e o `wf-run` legado; o plano cloud não altera IDL v1 nem apaga
artefatos. A troca de volta tem custo de revalidação, não de reimplementação.

## Itens abertos

1. Tier no wire (tópico v3) e `PlanMeta` — hoje o tier do usuário vem de
   `--tier` no `luna-run` (W4).
2. `--provider-constraint` default `local-only` com engine cloud (achado A2):
   corrigir documentação/CLI em M9.
3. Inventário dos demais tópicos sem writer no caminho ativo (M0 §5).
