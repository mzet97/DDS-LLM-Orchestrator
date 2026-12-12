# Adaptador ProtocolBench (W4)

Adaptador **em construção** para o benchmark selecionado em
`specs/experimental-readiness/BENCHMARK_SELECTION.md` §2.1 e classificado como
**classe 3 (extensão metodológica)** em `BENCHMARK_INTEGRATION_MATRIX.md` §3.1.

## Estado atual (2026-12-12)

| Item | Estado |
|---|---|
| Proveniência (13 campos, REQ-BENCH-001) | **feito** — `provenance.json` |
| Artefatos congelados (33 arquivos, sha1 + tamanho) | **feito** — `workload/manifest.json` |
| Download verificado em tempo de execução | **feito** — `fetch_artifacts.py` |
| Validador original preservado (Streaming Queue) | **feito** — `validators/upstream/performance_metrics.py`, byte-idêntico ao upstream (MIT) |
| Dry-run offline (sem inferência, sem rede) | **feito** — `dry_run.py` |
| Adaptadores por braço (DDS / MAF / LangGraph) | **não implementados** |
| Execução do cenário em campanha | **não realizada** |

O dry-run prova o contrato e a proveniência; **não** executa o cenário. A troca
do limite de comunicação por braço (o que o projeto chama de adaptador) continua
aberta e depende da seleção final do autor e do orientador.

## Licença e redistribuição

- Código upstream: **MIT** (`validators/upstream/LICENSE`, sha1
  `8f31ff82519eb4e23f554f8960a6119d39eee137`).
- Somente `performance_metrics.py` e `LICENSE` são versionados aqui.
- **Nenhum dado de terceiros é versionado**: `top1000*.jsonl` e os shards do
  Fail-Storm são baixados em tempo de execução e verificados por sha1. A
  procedência desses datasets **não foi confirmada em fonte primária** e o
  repositório upstream usa GAIA, cuja cláusula de não re-compartilhar impede
  redistribuição.
- A licença da obra publicada (PMLR) **não foi verificada**.

## Uso

```bash
# 1. dry-run offline (não toca em rede nem em provedor)
python benchmarks/protocolbench/dry_run.py

# 2. (opcional) baixar e verificar os artefatos congelados
python benchmarks/protocolbench/fetch_artifacts.py

# 3. dry-run novamente: agora verifica tambem o cache local
python benchmarks/protocolbench/dry_run.py
```

Commit congelado: `6349eb97f0ca83db9cbfd44dea0bbdbb3ea9d37f` (2025-10-28).
