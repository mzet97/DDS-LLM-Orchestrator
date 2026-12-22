# ENDPOINT_LOCK_REPORT — M5 (2026-12-09)

## 1. O que foi feito

1. **Descoberta** (já existente): `GET /api/v1/models` e
   `GET /api/v1/models/{author}/{slug}/endpoints` — contrato real verificado;
   475 modelos no índice e 151 endpoints para os 5 papéis do catálogo.
2. **Seleção de endpoint** (`openrouter::discovery::select_endpoint`), com
   critérios documentados e testados:
   - apenas endpoints disponíveis (`status == 0`);
   - precisa suportar todos os parâmetros exigidos;
   - `max_completion_tokens` e `context_length` atendem aos mínimos;
   - entre os restantes, **maior capacidade** primeiro, depois **menor preço**,
     e desempate determinístico por provedor.
   - **Nunca** apenas o menor preço (teste `selection_prefers_capability_then_price_then_provider`).
3. **Lockfile congelado** gerado pelo bin `lockfile_pin`: hash do catálogo,
   endpoint fixado, provedor, política de fallback, revisão do catálogo e
   justificativa da seleção por papel.
4. **Validação**: `ExperimentalLockfile::verify` (integridade) e
   `validate_pinned` (a tag fixada existe entre os endpoints descobertos e o
   fallback está desligado).

## 2. Endpoints fixados

| Papel | Modelo resolvido | Endpoint fixado | Provedor |
|---|---|---|---|
| planner | openai/gpt-6-luna | openai/flex | OpenAI |
| tier.low | deepseek/deepseek-v4.1-flash-1017 | ambient/fp4 | Ambient |
| tier.medium | z-ai/glm-5.3 | fireworks/spot/flex | Fireworks |
| tier.advanced | moonshotai/kimi-k3.1-pro | river | River |
| tier.ultra | google/gemini-4-carbon | google-ai-studio/flex | Google AI Studio |

Evidência: `evidence/experimental_lock.json` (hash
`27cee2688fe2f839053a8f5a00981699b7f278f0c71388536dfc8e9f15743b71`).

## 3. Contrato de roteamento (verificado na doc pública)

A documentação oficial de *provider selection* confirma:

- `provider.order` e `provider.only` aceitam **slugs de provedor ou de
  variante de endpoint** (ex.: `deepinfra/turbo`);
- `allow_fallbacks: false` desliga o fallback;
- `require_parameters: true` restringe a provedores que suportam todos os
  parâmetros do pedido.

`discovery::pinned_routing(tag)` monta exatamente esse objeto
(`order` + `only` com a tag fixada, `allow_fallbacks: false`,
`require_parameters: true`).

## 4. O que NÃO foi validado

- O **efeito real** do roteamento fixado só pode ser confirmado em um smoke
  test autorizado (Fase B): a seleção e o lockfile são offline.
- A API **não informa a URL** do endpoint; o congelamento usa o slug/tag.
- Preços e limites mudam: o lockfile é um instantâneo datado e deve ser
  regerado antes da campanha (nova revisão experimental).

## 5. Testes

- `select_endpoint`: capacidade antes de preço, endpoints indisponíveis
  ignorados, `None` quando nenhum atende aos critérios.
- `pinned_routing`: sem fallback, com `require_parameters`.
- `validate_pinned`: tag inexistente, fallback ligado e papel sem endpoint
  fixado são rejeitados.
- `experimental_lock.rs`: o lockfile de evidência passa em `verify` **e**
  `validate_pinned`.
