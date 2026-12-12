# EXP offline v2 — três braços, após a correção do cliente (2026-12-12)

Coleta repetida depois de corrigir o `seq_gap` do cliente (dedup de duplicata
at-least-once). **120 runs, 120 concluídos, zero falhas** — na coleta v1 o
braço DDS havia falhado 2 vezes com `esperado seq_num 1, recebido 0`.

**Ambiente.** VM .62, venv do harness, servidor determinístico local em
`127.0.0.1:18080`, dois agentes `agent --engine http` no domínio 79. Nenhuma
inferência paga, nenhuma rede externa.

**Desenho.** Cenário `seq` (A→B→C), caso `caso-04`, `seed_base` 1000,
**30 runs + 10 de warmup por braço**, round-robin; warmup excluído.

## Tempo total por workflow (s)

| Braço | n | p50 | p95 | média |
|---|---|---|---|---|
| langgraph | 30 | 0,1018 | 0,1332 | 0,1065 |
| maf | 30 | 0,2550 | 0,2692 | 0,2578 |
| dds (legado) | 30 | 0,3693 | 0,4679 | 0,3758 |

## Diferenças pareadas (Hodges-Lehmann, s)

| Comparação | Δ HL | IC 90% |
|---|---|---|
| langgraph → dds | +0,2626 | 0,2541 a 0,2846 |
| maf → dds | +0,1121 | 0,1034 a 0,1326 |

## Defeito encontrado na v1 e corrigido

Na coleta v1, 2 runs do braço DDS falharam com
`stream incompleto ...: esperado seq_num 1, recebido 0 (chunk perdido)`.
Causa: o `seq_gap` do cliente (`crates/client/src/lib.rs`) tratava **duplicata**
de `seq_num` como buraco, mas a entrega do DDS é **at-least-once** e o contrato
deduplica por `(task_id, seq_num)`. Como o engine HTTP publica um único chunk
(`seq_num 0`), duas entregas da mesma amostra viravam `[0, 0]` e disparavam o
erro.

Correção: `seq_gap` ordena e **deduplica** antes de checar contiguidade — buraco
real continua sendo detectado (`[0, 0, 2]` → esperado 1, recebido 2). Testes:
`seq_gap_tolera_duplicata_at_least_once` e o caso de buraco após duplicatas.

## Ressalvas para o artigo

1. Backend determinístico local: mede orquestração e transporte, **não** latência
   de modelo.
2. O braço DDS medido é o **caminho legado** (`submit-one` por estágio, com um
   subprocesso por estágio). O caminho ativo (`luna-run` + `agent --engine
   cloud`) não é exercitável offline.
3. As margens TOST (±20 ms) **não estão pré-registradas** (item A4): o veredicto
   `NÃO-equivalente` é descritivo, não um teste formal de equivalência.
4. Os números da v1 (com 2 falhas, `n=29` no DDS) estão em
   `../exp_offline_3bracos_2026-12-12/` e servem de evidência do defeito.
