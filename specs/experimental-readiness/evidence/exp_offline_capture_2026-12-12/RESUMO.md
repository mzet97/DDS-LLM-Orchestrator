# Captura ponta a ponta das requisições por braço — 2026-12-12 (B4 / FIX17)

Fecha o residual de FIX17: os três braços foram executados contra o **proxy de
captura** (`baselines/backends/capture_proxy.py`), que registra o corpo HTTP de
cada POST e repassa ao servidor determinístico local. Cada braço rodou em
processo separado, com arquivo de captura próprio.

## Resultado da comparação

```json
{
  "arms": ["dds", "langgraph", "maf"],
  "registros_por_braco": {"langgraph": 12, "maf": 12, "dds": 12},
  "divergencias": [],
  "diferencas_documentadas": []
}
```

**Nenhuma divergência** nos campos que devem bater entre os braços (model,
messages com papéis e ordem, `max_tokens`, `temperature`, `top_p`, `stream`,
`response_format`, `tools`, `tool_choice`, `provider`), e nenhuma diferença
documentada pendente.

## Como reproduzir

```bash
python -m baselines.backends.serve --port 18080 &
python -m baselines.backends.capture_proxy --port 18081 --upstream 18080 --out /tmp/cap.jsonl &
# um braço por vez, com --llama-url http://127.0.0.1:18081
python -m baselines.driver --systems langgraph --scenario seq --runs 3 --warmup 1 \
  --case caso-04 --provider llama --llama-url http://127.0.0.1:18081 --out /tmp/cap-lg
# braço DDS: agentes com --llama-url apontando para o proxy
python -m baselines.backends.capture_report langgraph=cap-langgraph.jsonl \
  maf=cap-maf.jsonl dds=cap-dds.jsonl
```

## O que é gravado

`path`, `user_agent` e a forma canônica de `request_capture.normalize` (model,
messages com role+content, `max_tokens`, `temperature`, `top_p`, `stream`,
`response_format`, `tools`, `tool_choice`, `provider`). **Nenhum cabeçalho de
autenticação é gravado** — apenas o User-Agent. O conteúdo das mensagens entra
no registro, então use só com prompts de fixture (é o caso aqui).
