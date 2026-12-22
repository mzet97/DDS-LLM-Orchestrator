# PARITY_REQUIREMENTS

## 1. O que é paridade aqui

Comparar **o mesmo trabalho lógico** executado por três frameworks, com os
mesmos modelos, prompts, parâmetros, ferramentas, contratos e critérios de
conclusão. Não é exigir igualdade textual de respostas estocásticas.

## 2. Representação canônica

Ver `CONTRACTS.md` §2. Cada braço **projeta** a representação canônica para
sua execução e registra os hashes; divergências são documentadas, não mascaradas.

## 3. Modos

| Modo | Congelado | Varia | Objetivo |
|---|---|---|---|
| **A — execução controlada** | DAG, workload, modelos, prompts, parâmetros, ferramentas, regras de conclusão | framework | comparação arquitetural **principal** |
| **B — sistema completo** | entrada comum | planejamento, seleção de agentes e modelos (quando fizer parte da condição) | avaliação do sistema completo (complementar, depende de aprovação) |

Resultados dos modos **nunca** se misturam na mesma tabela.

## 4. Configuração dos baselines (REQ-PARITY-004)

Usar configurações recomendadas por cada framework. **Não** desabilitar
checkpointing, persistência ou recuperação legítimos; **não** reduzir
artificialmente a eficiência dos baselines. Registrar diferenças de linguagem,
processos, runtime, persistência e arquitetura, e não atribuir automaticamente
toda diferença ao DDS quando outras variáveis também mudarem.

## 5. Parâmetros idênticos (REQ-TOKEN-005)

Modelo resolvido, endpoint (quando fixável), temperatura, top-p, limite de
saída, política de raciocínio, streaming, timeout, retries, ferramentas,
structured outputs e formato de mensagens. Seeds quando suportadas, sem assumir
determinismo do provedor.

## 6. Subgates do G19 (REQ-PARITY-005)

| Subgate | O que exige | Pode fechar nesta etapa? |
|---|---|---|
| G19.a — configuração offline | mesma configuração canônica nos três braços, verificada sem inferência | **sim** |
| G19.b — funcional com fixtures | mesmo trabalho lógico executado com respostas fixas, com testes positivos e controles negativos | **sim** |
| G19.c — inferência real | mesma condição com provedor real | **não** (sem autorização) |
| G19.d — científica confirmatória | repetição independente, análise pareada, margens pré-registradas | **não** |

**O G19 global não vira PASS** enquanto G19.c/G19.d não estiverem autorizados e
evidenciados.

## 7. Evidência atual

- `evidence/PARITY_OFFLINE.json`: LangGraph × MAF byte-idênticos nas três etapas.
- `evidence/PARITY_DDS_ARM.json`: braço DDS com 3 artefatos iguais aos replies do mock.
- `evidence/PARITY_CROSS_ARM.json`: `same_model_per_stage=true`,
  `dds_artifacts_match_mock_reply=true`, `dds_versus_python_byte_identical=false`
  (diferença estrutural de montagem de prompt).
- Piloto 4: três braços 8/8, com assimetria de teto de tokens (526 × 512).
