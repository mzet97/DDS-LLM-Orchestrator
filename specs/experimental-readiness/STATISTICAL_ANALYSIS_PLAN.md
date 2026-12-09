# STATISTICAL_ANALYSIS_PLAN

## 1. Princípios

- Não tratar 30 repetições como suficientes por definição.
- Não tratar tarefas processadas simultaneamente como observações independentes
  sem verificar a estrutura dos dados.
- **Ausência de significância não é evidência de equivalência.**
- **Margens TOST não podem ser definidas depois de observar resultados.**
- Margens ficam **parametrizadas e vazias** até aprovação metodológica (G20).

## 2. Métodos a preparar

| Família | Método | Observação |
|---|---|---|
| Descritiva | média, mediana, DP, IQR, p50/p95/p99 | sempre reportar junto do IC |
| Incerteza | IC 95%; bootstrap pareado; bootstrap por blocos/cluster | escolher conforme estrutura |
| Efeito | tamanho de efeito padronizado e não paramétrico | reportar magnitude, não só p |
| Hipóteses | testes apropriados ao desenho; McNemar para pares dicotômicos | não escolher teste pós-hoc |
| Equivalência | TOST com margens pré-registradas | margens vazias até aprovação |
| Multiplicidade | correção de Holm | aplicada por família de comparações |
| Poder | análise de poder estatístico | antes da coleta |
| Sobrevivência | análise de sobrevivência para recuperações censuradas | quando houver censura |

## 3. Parâmetros

```yaml
tost:
  margins: {}          # vazio até aprovação do orientador
bootstrap:
  resamples: 10000
  seed: 20261209
holm:
  family: []           # definido por experimento
```

## 4. O que já existe

`baselines/py/baselines/analysis.py` (percentis, TOST, Hodges–Lehmann) e
`specs/880-campanha/analise/tost_exp2_exp3.py`, `tost_h1.py`. A infraestrutura
deve ser **parametrizada** e testada offline com dados sintéticos identificados
como tal.

## 5. Proibições

- Não gerar resultados científicos fictícios; dados sintéticos usados para
  validar relatórios devem ter identificação inequívoca.
- Não declarar vencedor sem TOST com margens pré-registradas.
