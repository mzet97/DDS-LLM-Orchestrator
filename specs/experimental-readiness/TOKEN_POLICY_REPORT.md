# TOKEN_POLICY_REPORT — M2 (2026-12-09)

## 1. Problema corrigido

O compilador v2 derivava o teto de saída por nó como
`(agregado − tokens do planner) / nós`. Com `512 × 3 + 64 = 1600` e 20 tokens
de planner, o braço DDS cortava em **526** tokens por nó, enquanto os braços
Python cortavam em **512** por chamada — assimetria medida no piloto 4 (24 de 30
inferências do DDS em 526; 19 de 24 do LangGraph em 512).

## 2. O que foi implementado

| Item | Onde | Estado |
|---|---|---|
| Limites independentes na política + `policy_revision` | `luna-planner/src/request.rs` (`AdminPolicy`) | feito |
| Módulo de política de tokens | `luna-planner/src/token_policy.rs` | feito |
| Teto por nó explícito no compilador | `luna-planner/src/compiler_v2.rs` | feito |
| Perfis `standard-16k/32k`, `extended-64k`, `stress-128k`, `model-max` | `token_policy::GenerationProfile` | feito |
| Limite efetivo com recusa (nunca zero silencioso) | `token_policy::effective_output_limit` | feito |
| Flags `--node-max-tokens` e `--generation-profile` | `frontier-runtime` (`luna-run` + `FrontierRunConfig`) | feito |
| Descoberta de capacidades + lockfile | `openrouter/src/discovery.rs` + ferramenta | feito |

## 3. Semântica

- O teto por nó vem da **política**; o agregado continua limitando o workflow.
- A reserva do planner é separada do teto dos nós (REQ-TOKEN-004).
- Teto explícito que não cabe no agregado → **`CompileV2Error::TokenPolicyExceeded`**
  (rejeita; nunca reduz um braço em silêncio).
- Sem teto explícito, a derivação legada continua valendo (compatibilidade).

## 4. Testes

- `token_policy`: 8 testes (perfis, limite efetivo, recusa em vez de zero, teto
  explícito validado, rejeição acima do agregado, derivação legada preservada).
- `compiler_v2` (integração): 3 testes novos — teto explícito substitui a
  derivação (512, não 750), teto acima do agregado é rejeitado, derivação legada
  preservada.
- `openrouter::discovery`: 8 testes (contrato real de `/models` e
  `/endpoints`, campos ausentes permanecem `None`, lockfile com hash).

## 5. Descoberta de capacidades (REQ-MODEL-001)

Contrato real verificado em 2026-12-09: `/models` devolve `{"data": [...]}` e
`/models/{author}/{slug}/endpoints` devolve `{"data": {"endpoints": [...]}}`.
Um modelo pode ter **dezenas** de provedores (48 medidos para `z-ai/glm-5.3`),
com preços e limites distintos; a API **não** informa URL de endpoint.
`structured_outputs` é derivado de `supported_parameters`; não há booleano de
JSON Schema estrito (permanece desconhecido).

Evidência: `evidence/model_capabilities.json` (475 modelos no índice, 151
endpoints) e `evidence/experimental_lock.json`, **verificado** pelo
`ExperimentalLockfile::verify` no teste `openrouter/tests/experimental_lock.rs`.

## 6. Pendências

- Fixar endpoint por modelo no lockfile (escolha do autor entre os provedores).
- O limite financeiro do limite efetivo depende do ledger (M3) — hoje
  `budget_remaining_tokens` é `None` quando não há restrição conhecida.
- Os tetos não estão no contrato de wire (decisão: sem mudança de IDL nesta
  etapa, porque `idlc` está ausente no host Windows).
