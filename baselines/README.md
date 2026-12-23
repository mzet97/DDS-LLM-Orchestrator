# `baselines/` — Comparação Justa (MAF × LangGraph × DDS-LLM-Orchestrator)

Baselines **canônicos no repositório** para a avaliação experimental da dissertação:
os frameworks completos (**Microsoft Agent Framework `1.18.0`** e **LangGraph `1.2.11`**) comparados contra o **DDS-LLM-Orchestrator (Rust `0.3.0`, `cyclonedds =3.2.0`, HRW Fast-Confirm + `submit-daemon`)**, usando os **mesmos prompts congelados**, o **mesmo modelo cloud OpenRouter M1** (`deepseek/deepseek-v4.1-flash-1017` em `EXT2`) e a **mesma instrumentação T1–T6**.

## Resultados Consolidados (Fases 915–917 — Todos Concluídos)

| Experimento | Descrição | DDS-Rust | MAF | LangGraph | Veredito |
|---|---|---:|---:|---:|---|
| **EXT0** | Equivalência funcional (3 workflows × 5 reps × 3 sistemas) | 15/15 | 15/15 | 15/15 | **45/45 byte-idênticos** |
| **EXT1** | Overhead A→B→C determinístico (mediana) | **6,21 ms** | ~6,0 ms | ~10,0 ms | **H1 EQUIVALENTE** (−38,1% vs LangGraph; 111× ganho Fase 916) |
| **EXT2** (`no_tools`) | LLM real OpenRouter (`n=30`, `deepseek-v4.1-flash-1017`) | **4,34 ms** (0,107%) | 19,81 ms | 25,34 ms | **H1 EQUIVALENTE** (menor overhead) |
| **EXT2** (`with_mcp_fs`) | LLM real + ferramenta MCP sandboxed (`n=30`) | **4,90 ms** (0,111%) | — | — | **H1 EQUIVALENTE**, 0 escapes |
| **EXT3** (`c=8`) | Vazão multi-cliente concorrente | **224,0 wf/s** | 203,0 wf/s | — | **+10,3% sobre MAF** (19,5× ganho Fase 916) |
| **EXT4** | Failover sob `kill -9` em agente ativo (mediana) | **20,98 ms** | — | — | **H3 EQUIVALENTE** (106× ganho; 0 duplicatas) |
| **EXT-C** | Contenção de claim distribuído (multi-agente) | **0/17.118 dup** | — | — | **0,00%–0,11% conflitos** |

Relatório completo e artefatos (Fases 915–917):
- [`../specs/915-dissertacao-experimentos/REPORT.md`](../specs/915-dissertacao-experimentos/REPORT.md)
- [`../specs/915-dissertacao-experimentos/results/`](../specs/915-dissertacao-experimentos/results/)

## Como Rodar

```bash
# 1) Criar venv fora de SMB/CIFS
python3 -m venv ~/.cache/tese-venv-baselines
~/.cache/tese-venv-baselines/bin/pip install -r baselines/py/requirements-frozen.txt

# 2) Testes unitários e de equivalência offline (custo zero)
~/.cache/tese-venv-baselines/bin/python -m pytest baselines/py/tests -q

# 3) Execução do driver comparativo (ex.: determinístico ou OpenRouter live)
~/.cache/tese-venv-baselines/bin/python -m baselines.driver \
    --system {langgraph|maf|dds} --scenario seq --runs 30 --warmup 5 \
    --out ~/.cache/tese-results/<run_id>/
```

## Matriz de Paridade e Diferenciais

- **Paridade justa:** workflow sequencial A→B→C, fan-out/fan-in, retry com teto, concorrência `c ∈ {1, 2, 4, 8}`, contexto compartilhado e ferramentas MCP sandboxed.
- **Diferenciais nativos do DDS (medidos separadamente, nunca simulados nos baselines):** claim distribuído HRW Fast-Confirm + `Ownership::Exclusive` sem despachante central, recuperação no data space após `kill -9`, entrega `Reliable` sob perda `tc netem` (EXP5), governança `Security.PolicySnapshot` fail-closed (EXP10-B) e perfil de QoS sempre definido explicitamente pelo chamador (ADR-01).
- **Higiene:** resultados brutos ficam fora do Git (`~/.cache/tese-results/`); somente sumários consolidados e verificáveis entram em `specs/`.
