# Emenda experimental v1 — inferência cloud-only (OpenRouter)

- **Versão:** 1
- **Data:** 2026-12-08
- **Status:** **PROPOSTA — aguarda aprovação do orientador**
- **Efeito:** nenhuma coleta nova de resultados pode começar antes da
  aprovação. Resultados anteriores permanecem intactos (não são sobrescritos).

## 1. O que muda

| Item | Antes | Depois |
|---|---|---|
| Inferência dos experimentos | local (llama.cpp/GGUF, GPU) | OpenRouter (cloud), egress único |
| Modelo por etapa | um modelo local por condição | modo B: um modelo remoto congelado por condição; modo C: tier por nó congelado antes da janela |
| Medição de overhead | misturada com inferência local | separada: modo A (infra-only) mede overhead; B/C medem inferência real |
| Custo | energia/tempo de GPU | `usage.cost` por chamada (ausente = desconhecido) + teto enforced por reserva |
| Planejador | fora do caminho medido | modo C: Luna planeja uma vez **fora** da janela cronometrada; tempo e custo do planejamento medidos em experimento próprio |

## 2. O que não muda

- As perguntas científicas e o desenho de EXP1/EXP1a/EXP1b e os controles de
  EXP3/EXP4.
- EXP0 (equivalência lógica/fixtures).
- As MEIs da Tab. 7 e a regra "nenhuma afirmação de vitória sem TOST"
  (REQ-907-011) — aplicadas ao **modo A**.
- A evidência canônica de EXP4 da fase 880 (30+30) — preservada como está.

## 3. Justificativa

1. O caminho local exige GPU, binários estáticos e modelos GGUF, e acopla a
   medição de coordenação ao desempenho do modelo local.
2. Com inferência cloud, o overhead de coordenação deixa de ser contaminado
   por inferência — desde que medido no modo A.
3. Custo e latência passam a ter componente externo não determinístico, o que
   exige separar claramente overhead (A) de inferência (B/C).

## 4. Impacto nas ameaças à validade

- **Dependência externa:** disponibilidade e troca de provedor upstream;
  mitigação: pin de endpoint quando possível, `allow_fallbacks=false`,
  registro de variação e limitação da conclusão.
- **Jitter:** percentis com repetições independentes e ordem intercalada;
  p99 exploratório se `n` pequeno.
- **Variabilidade de modelo:** sem byte-equality entre braços; a equivalência
  lógica continua em EXP0.
- **Custo:** teto enforced por reserva + dry-run antes da coleta; custo real
  só conhecido depois.
- **Perda do salto `LLM.*` na malha** (achado A1 do M0): a comparação mede
  coordenação de workflow, não o transporte do pedido de inferência —
  declarar explicitamente na tese.

## 5. Decisões que dependem do orientador

1. Aprovar (ou não) a separação em modos A/B/C e o mapa EXP1–EXP4.
2. Definir as **margens cloud pré-registradas** para TOST nos modos B/C — ou
   declarar que nenhuma afirmação de equivalência será feita fora do modo A.
3. Definir a métrica e o protocolo de avaliação de **qualidade de resposta**.
4. Autorizar teto de gasto e número máximo de chamadas da campanha.

## 6. Referências

- `specs/907-baseline-full-framework/spec.md` — REQ-907-011 (percentis, TOST
  α=0,05 IC 90%, Hodges–Lehmann, MEIs da Tab. 7).
- `specs/907-baseline-full-framework/REPORT.md` — piloto n=3 é indicação, não
  estatística; campanha n≥30 decide; EXP4 do lado DDS não reexecutado na 907.
- `ADRs/ADR-09-cloud-inference-openrouter-v1.md` — decisão cloud-only.
- `M0_INVENTORY.md` — achados A1/A2.
- `BENCHMARK_CLOUD_PROTOCOL.md` — protocolo proposto.