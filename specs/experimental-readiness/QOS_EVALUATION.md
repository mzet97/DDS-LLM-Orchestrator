# QOS_EVALUATION

## 1. Objetivo

Avaliar o efeito das políticas de QoS do DDS na coordenação e na comunicação,
**sem** transformar a dissertação em comparação entre implementações DDS ou
protocolos de transporte.

## 2. Níveis de escala (EXP3)

```text
1 · 2 · 4 · 8 · 16 · 32
```

Separar experimentalmente: quantidade de agentes, quantidade de slots, workflows
simultâneos, taxa de chegada de tarefas, quantidade de hosts e tamanho de
respostas. **Não aumentar todas as variáveis ao mesmo tempo.**

## 3. Métricas

Throughput, goodput, latência p50/p95/p99, jitter, saturação, backpressure,
queue depth, CPU, memória, tráfego de rede, distribuição de carga, starvation,
violações de deadline, perda de tarefas e duplicações.

Distinguir **saturação do orquestrador** de **saturação do provedor OpenRouter**.

## 4. Políticas DDS a avaliar (conforme suporte real do CycloneDDS)

Reliability, Durability, History, Deadline, Liveliness, Ownership, Ownership
Strength, Transport Priority, Resource Limits e Lifespan (quando aplicável).

Cuidados obrigatórios:

- **Deadline do DDS não é o prazo de conclusão fim a fim do workflow.**
- **Transport Priority não garante prioridade efetiva** de escalonamento no SO
  ou na rede.
- Validar as capacidades reais do CycloneDDS antes de afirmar suporte.

## 5. Restrição de escopo

DDS-Perf e `ddsperf` servem como **caracterização auxiliar do middleware**; não
viram comparação entre implementações DDS nem substituem os experimentos da
tese.

## 6. Estado atual

Perfis canônicos `QoS_LowCost/Balanced/Critical/Failover/StreamLike` em
`crates/dds-contract/src/qos.rs`; hot-swap só de `transport priority` e
`ownership strength`. A avaliação experimental em escala **não** foi executada.
