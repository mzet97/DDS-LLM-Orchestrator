# Pré-Registro Congelado — Campanha Experimental da Dissertação (Fase 915)

- **Baseline congelado:** `DDS-LLM-Orchestrator v0.2.0` (`eca3220`) + `cyclonedds-rust v3.2.0` (`6d4b051`) + correções estruturais do Bloco 0 (Fix A WHC `dispose`/`unregister_instance` + Fix B T08 `profiles::cloud_request` `KeepLast(256)+Volatile`).
- **Fonte metodológica:** `dissertacao_matheus_zeitune_v2.pdf` (Capítulos 5 e 6, Tabelas 19–22).
- **Orçamento máximo global para blocos pagos (OpenRouter):** **US\$ 20,00** (`20_000_000` micro-USD) no ledger SQLite compartilhado, bloqueado por `--allow-paid-api` + aprovação explícita por bloco pago (`EXT2`, `EXP6-B`, `EXP10-B`, `EXP13-B`).

## Margens de Equivalência (MEIs) Congeladas Antes da Coleta
- **H1 (`EXP1`, `EXT1`, `EXP2`, `EXT2`):** TOST $\alpha = 0{,}05$ (IC 90%), MEI = $\pm 20\text{ ms}$ (tempo extra) e $\pm 0{,}10$ (fração $T_{\text{extra}} / T_{\text{total}}$).
- **H2 (`EXP3`, `EXT3`):** TOST $\alpha = 0{,}05$ em $c = 8$, MEI = $\pm 15\%$ (vazão / eficiência de escala $E(c)$) e $\pm 20\%$ (p95).
- **H3 (`EXP4`, `EXT4` Cenário 1 — exceção lógica igual):** TOST $\alpha = 0{,}05$, MEI = $\max(20\%\,\tilde{T}_{\text{ref}}, 500\text{ ms})$.
- **HP1 (`EXP5`):** Bootstrap IC 95% (10.000 reamostragens) + TOST $\pm 5\%$ onde equivalência é esperada.
- **HP2 (`EXP7`):** 9 cenários (30 runs temporizados; 10 runs invariantes determinísticos), 0 corrupções de estado/journal.
- **HP3 (`EXP9`):** 12 cenários, 0% permissões indevidas em $\ge 1.000$ tentativas/vetor (IC Clopper–Pearson superior $< 0{,}37\%$).
- **HP4 (`EXP10`):** 12 cenários, 0 violações de teto financeiro, 0 perdas em rajada `1/16/64/256`.
- **HP5 (`EXP11`):** 9 cenários, contagem exata de efeitos externos == chamadas distintas, 0 escritas fora da raiz do sandbox.
- **EXP12:** 9 passos operacionais × 10 execuções completas em 3 máquinas, refresh da UI `< 2 s`, Figs 23–25 capturadas.
- **EXP13:** 16 etapas integradas (3 runs sem falha + 3 com falha em 3 posições), verificador automático P1–P8 100% verde.

## Mapa de Domínios DDS Isolados (Lock Exclusivo de LAN)
| Bloco | Experimento | Domínio DDS |
|---|---|---|
| B0 | Gates & Regressões (Fix A / Fix B) | `180`–`182` |
| B1 | `EXT0`, `EXP1`/`EXT1`, `EXP2`, `EXT3`, `EXT4`, `EXT-C`, `EXT2` | `183`–`189` |
| B2 | `EXP5`, `EXP8` | `190`–`191` |
| B3 | `EXP6`, `EXP7` | `192`–`193` |
| B4 | `EXP9`, `EXP10`, `EXP11`, `EXP12` | `194`–`197` |
| B5 | `EXP13` | `198` |
