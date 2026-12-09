# BENCHMARK_ADAPTERS

## 1. Princípio

Não criar benchmarks próprios quando houver alternativa publicada adequada.
Cada adaptador é classificado como: reprodução direta, adaptação por interface,
extensão metodológica, reutilização apenas do workload, reutilização apenas da
instrumentação, ou experimento específico da arquitetura proposta.

**Não afirmar que um teste criado para o projeto pertence originalmente a um
benchmark externo.**

## 2. Auditoria antes de implementar (REQ-BENCH-002)

Ler o artigo; inspecionar o código original; identificar runners, datasets,
interfaces de comunicação, validadores, métricas, dependências, **chamadas
pagas ocultas**, ferramentas externas, requisitos computacionais, pontos de
extensão e estimativa de custos.

**Nunca executar automaticamente scripts de terceiros que possam realizar
chamadas pagas.**

## 3. Forma do adaptador

```text
adaptador/
  provenance.json      # 13 campos de proveniência
  workload/            # casos congelados (hash)
  adapter_<braço>.py   # dds | maf | langgraph
  validators/          # validadores originais preservados
  dry_run.py           # execução offline com fixture
```

Regras:

- Versões congeladas de código e dataset; respeitar licenças; não incorporar
  código incompatível com a licença do projeto.
- Preservar os critérios originais de avaliação sempre que possível.
- Cada adaptador tem **dry-run offline** (sem inferência) antes de qualquer uso
  em campanha.

## 4. Candidatos

Ver `BENCHMARK_SELECTION.md` e `BENCHMARK_INTEGRATION_MATRIX.md` (produzidos
com verificação em fonte primária). Candidatos: ProtocolBench
(`ulab-uiuc/AgentProtocols`, cenários *Streaming Queue* e *Fail-Storm
Recovery*), Open Agent Specification (`oracle/agent-spec`), MultiAgentBench
(`ulab-uiuc/MARBLE`), REALM-Bench (`genglongling/REALM-Bench`), AgentChaos
(`floritange/AgentChaos`), DDS-Perf e `ddsperf`.

## 5. Estado

Nenhum adaptador implementado nesta etapa até que a verificação bibliográfica e
a auditoria técnica estejam concluídas.
