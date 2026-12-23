# Análise de Custo-Benefício e Eficiência Energética — OpenRouter (Nuvem) vs. Inferência Local (Fase 915)

- **Data:** 2026-12-22
- **Orçamento OpenRouter autorizado até o momento:** **US\$ 0,00** (teto congelado em **US\$ 20,00** preservado integralmente até decisão do autor).
- **Fontes empíricas reais do repositório:**
  - Preços unitários auditados via preflight OpenRouter: [`MODEL_CATALOG_AUDIT.json`](file:///z:/tese/src/rust/specs/frontier-dag-luna/evidence/MODEL_CATALOG_AUDIT.json) + [`models.openrouter.toml`](file:///z:/tese/src/rust/config/models.openrouter.toml)
  - Piloto de inferência em nuvem (3 sistemas, 30 chamadas medidas): [`CLOUD_PILOT4_SUMMARY.md`](file:///z:/tese/src/rust/specs/frontier-dag-luna/evidence/CLOUD_PILOT4_SUMMARY.md) + `CLOUD_PILOT4_agent_telemetry.jsonl`
  - Sonda real do planejador Luna (JSON Schema estrito): [`LUNA_PROBE_OPENROUTER.json`](file:///z:/tese/src/rust/specs/frontier-dag-luna/evidence/LUNA_PROBE_OPENROUTER.json)
  - Piloto local 3-sistemas (12B Q4_K_XL): [`PILOTO_3SISTEMAS.md`](file:///z:/tese/benchmarks/community/PILOTO_3SISTEMAS.md)
  - Campanha local Cap. 5 (`Qwen3.5-0.8B`, RTX 3080, 30 runs): `dissertacao_matheus_zeitune_v2.pdf`, §5.3.3 e §5.7.5 (pp. 135–149)
  - Dataset estratificado `EXP6` (100 prompts): [`exp6_prompts_100.jsonl`](file:///z:/tese/src/rust/specs/915-dissertacao-experimentos/datasets/exp6_prompts_100.jsonl)

---

## 1. Premissas Auditadas (Tarifas, Potência e Preços por Token)

### 1.1 Modelo Energético do Servidor Local (`<LAN>.61` — Proxmox + Passthrough GPU)
- **Hardware registrado na dissertação (p. 135):** `2× Intel Xeon E5-2680 v4 @ 2,40 GHz` (TDP nominal $2 \times 120\text{ W} = 240\text{ W}$) + `NVIDIA RTX 3080 10 GB` (TDP $320\text{ W}$) + placa dual-socket, ECC DDR4, discos e ventoinhas (~$90\text{ W}$).
- **Potência elétrica na tomada (eficiência PSU $\eta \approx 0{,}88$):**
  - **Regime de inferência contínua em GPU (custo total alocado):** GPU ~280 W + dual-Xeon sob virtualização/orquestração ~145 W + plataforma 90 W = $515\text{ W DC} \div 0{,}88 \approx \mathbf{585\text{ W}}$ ($0{,}585\text{ kW}$; faixa realista $500\text{–}650\text{ W}$).
  - **Delta incremental acima do *idle* do servidor (~185 W):** **$\mathbf{+400\text{ W}}$** ($0{,}400\text{ kW}$).
- **Tarifa elétrica de referência (Rio de Janeiro — Light/Enel RJ com tributos e bandeira):** **R\$ 1,10 / kWh** (faixa R\$ 0,95–1,25/kWh). Com câmbio de referência **R\$ 5,50 / US\$ 1,00**, tem-se **US\$ 0,200 / kWh**:
  - **Custo total de tomada (585 W):** **R\$ 0,64 / h** (**US\$ 0,117 / h**).
  - **Custo incremental (+400 W):** **R\$ 0,44 / h** (**US\$ 0,080 / h**).
  - *Nota:* não inclui climatização/ar-condicionado (+25–35% indireto) nem depreciação/desgaste térmico da GPU.

### 1.2 Preços Auditados no Catálogo Versionado OpenRouter (`MODEL_CATALOG_AUDIT.json`)

| Papel no Catálogo | Modelo ID | Entrada (US\$/1M tok) | Saída (US\$/1M tok) | Evidência Empírica de Piloto |
|---|---|---|---|---|
| **Tier Low (econômico)** | `deepseek/deepseek-v4.1-flash-1017` | \$0,0200 | \$0,2000 | Contexto 1M; ideal p/ alto volume (EXT2/EXP10-B/execução EXP13) |
| **Planner obrigatório (M1)** | `openai/gpt-6-luna` | \$0,1000 | \$0,5000 | `LUNA_PROBE`: 412 in + 1 021 out = **552 µUSD/call**, 10,63 s/call, `schema_accepted=true` |
| **Tier Medium** | `z-ai/glm-5.3` | \$0,0697 | \$1,4000 | `CLOUD_PILOT4` (30 calls): 158,6 in + 503,5 out = **716 µUSD/call**, 5,26 s/call, 0 falhas |
| **Tier Advanced** | `moonshotai/kimi-k3.1-pro` | \$0,2530 | \$8,1000 | Reservado para nós de alta complexidade (desnecessário p/ EXT2/EXP10-B) |
| **Tier Ultra** | `google/gemini-4-carbon` | \$4,0000 | \$20,0000 | Evitar em campanhas de alto volume (200× mais caro que Tier Low) |

---

## 2. Tabela Comparativa por Experimento (`EXT2`, `EXP6-B`, `EXP10-B`, `EXP13-B`)

> **Premissa de carga local comparável:** para `EXT2` com MCP, `EXP6-B` (JSON Schema estrito `plan-proposal.v2`) e `EXP13-B`, modelos minúsculos como `Qwen3.5-0.8B` já demonstraram esgotamento de orçamento de raciocínio no Cap. 5 (§5.7.5) e não suportam de forma confiável *tool calling* MCP nem compilação estrita de DAGs. Portanto, a comparação honesta usa inferência local em modelo de classe **12B quantizado (ex.: `gemma-4-12b-it-UD-Q4_K_XL`) na RTX 3080 10 GB** (escalado a partir dos 38 s/3 estágios medidos na RX 7900 XTX em `PILOTO_3SISTEMAS.md` → ~16 s/call na RTX 3080 em `np=1`, e ~28 s/call para planos JSON de ~1 021 tokens).

| Experimento | Req. Estimadas (c/ warmup) | Tokens Est. (Entrada / Saída) | Modelo Recomendado (Catálogo) & Justificativa | Custo Est. OpenRouter (Rec. / Alt. Medium) | Consumo Energético & Custo Local (585 W total \| +400 W incr.) | Tempo Est. (Nuvem vs. Local) | Impacto Científico na Dissertação |
|---|---|---|---|---|---|---|---|
| **EXT2** *(3 sistemas × 2 condições sem/com MCP × 30 runs)* | **740 chamadas** *(270 s/ MCP + 405 c/ MCP + ~65 warmup)* | **247,2k in / 349,0k out** *(~596k tot)* | **`deepseek/deepseek-v4.1-flash-1017`** *(Tier Low)* — mantém paridade exata nos 3 braços (`temp=0`, mesmo teto), suporta MCP e reduz custo em ~7× vs Tier Medium. *(Alt.: `z-ai/glm-5.3`, já testado no `CLOUD_PILOT4`)* | **US\$ 0,075** *(R\$ 0,41)* \| Alt.: US\$ 0,506 *(R\$ 2,78)* | **1,92 kWh → US\$ 0,385** *(R\$ 2,12)* \| Incr.: 1,32 kWh → **US\$ 0,263** *(R\$ 1,45)* | **Nuvem:** ~65 min *(seq.)* / ~25 min *(paral.)* · **Local:** ~197 min *(3,3 h)* | **Decisivo (Cap. 5/6 — RQ2 / H1):** responde à lacuna do EXP2 local (mede $T_{\text{backend}}$ por chamada + fração $T_{\text{extra}}/T_{\text{total}}$ em regime de nuvem com e sem MCP). **Local não substitui** porque o objetivo explícito de EXT2 (§6.6.3) é o regime de nuvem. |
| **EXP6-B** *(`luna-planner`: 100 prompts × 5 reps, após $\kappa \ge 0,75$)* | **500 chamadas** *(aguardando 2º avaliador humano)* | **225,0k in / 510,5k out** *(~736k tot)* | **`openai/gpt-6-luna`** *(obrigatório no contrato M1 / `models.openrouter.toml`)* — único modelo validado com `strict_json_schema_required=true` para `plan-proposal.v2` (`LUNA_PROBE`: 552 µUSD/call). | **US\$ 0,278** *(R\$ 1,53)* \| *(Alt. ablação Low: US\$ 0,107)* | **2,27 kWh → US\$ 0,455** *(R\$ 2,50)* \| Incr.: 1,56 kWh → **US\$ 0,311** *(R\$ 1,71)* | **Nuvem:** ~89 min *(seq.)* / ~22 min *(c=4)* · **Local:** ~233 min *(3,9 h)* | **Essencial (Cap. 6 — RQ6):** mede validade sintática, consistência intra-prompt e fidelidade semântica contra *ground truth* de 2 avaliadores ($\kappa \ge 0,75$). **Local invalida o contrato M1** (`PLANNER_MODEL = openai/gpt-6-luna`). |
| **EXP10-B** *(mini-run de integração live do `llm-gateway` + ledger)* | **30 chamadas** *(12 cenários já validados em loopback)* | **6,0k in / 9,0k out** *(~15k tot)* | **`deepseek/deepseek-v4.1-flash-1017`** *(Tier Low)* — prova TLS real, streaming SSE, `generation_id`, reserva e reconciliação exata de `usage.cost` no ledger SQLite. *(Alt.: `z-ai/glm-5.3`)* | **US\$ 0,002** *(R\$ 0,01)* \| Alt.: US\$ 0,013 *(R\$ 0,07)* | **0,05 kWh → US\$ 0,010** *(R\$ 0,05)* \| Incr.: 0,03 kWh → **US\$ 0,007** *(R\$ 0,04)* | **Nuvem:** ~2 min · **Local:** ~5 min *(não prova OpenRouter)* | **Alto custo-benefício (Cap. 6 — RQ7 / HP4):** por **menos de 1 centavo de dólar**, fecha a principal ameaça à validade de EXP10 (§6.7.6: distância entre provedor simulado e provedor real com cobrança efetiva). **Local é inaplicável.** |
| **EXP13-B** *(estudo de caso integrado: 16 etapas, 3 limpos + 3 c/ falha)* | **42 chamadas** *(6 planner + 36 nós/MCP/retries)* | **18,9k in / 24,1k out** *(~43k tot)* | **`openai/gpt-6-luna`** *(planejamento)* + **`deepseek/deepseek-v4.1-flash-1017`** *(execução nós/MCP)* — percorre o pipeline real completo com catálogo M1, ledger, política e Studio. *(Alt. exec.: `z-ai/glm-5.3`)* | **US\$ 0,007** *(R\$ 0,04)* \| Alt.: US\$ 0,030 *(R\$ 0,16)* | **0,12 kWh → US\$ 0,024** *(R\$ 0,13)* \| Incr.: 0,08 kWh → **US\$ 0,017** *(R\$ 0,09)* | **Nuvem:** ~4 min · **Local:** ~12 min | **Fechamento da tese (Cap. 6 — RQ8 / P1–P8):** demonstra que todas as 8 propriedades integradas se sustentam em conjunto sob provedor pago real, política, MCP e falha controlada. Custo **< US\$ 0,01**! |
| **TOTAL (4 blocos)** | **1 312 chamadas** | **497,1k in / 892,6k out** *(1,39M tot)* | **Nuvem recomendada:** `gpt-6-luna` + `deepseek-v4.1-flash-1017` | **US\$ 0,362** *(R\$ 1,99)* \| Alt.: **US\$ 0,655** *(R\$ 3,60)* | **4,37 kWh → US\$ 0,874** *(R\$ 4,81)* \| Incr.: 2,99 kWh → **US\$ 0,597** *(R\$ 3,29)* | **Nuvem:** ~2,66 h *(ou ~0,9 h c/ paral.)* · **Local:** ~7,47 h | **Nuvem vence em 100% dos critérios:** custo, tempo, validade científica e aderência integral ao protocolo do Cap. 6. |

---

## 3. Veredicto Econômico e Energético (Por que a Nuvem Vence com Folga)

1. **Economia financeira direta de 59% (total) a 39% (incremental) na nuvem:**
   - Executar os **4 experimentos completos no OpenRouter** com a combinação recomendada (`deepseek/deepseek-v4.1-flash-1017` + `openai/gpt-6-luna`) custa **US\$ 0,36 (R\$ 1,99)** — ou **US\$ 0,47 (R\$ 2,59)** com margem de segurança de +30% para retries e warmups — consumindo apenas **1,8% a 2,4% do teto de US\$ 20,00**!
   - Mesmo optando pelo Tier Medium (`z-ai/glm-5.3`) já validado no `CLOUD_PILOT4`, o total dos 4 blocos fica em **US\$ 0,66 (R\$ 3,60)** (~**US\$ 0,85** com margem de +30%, ou **4,3% do teto**).
   - Em contraste, a **eletricidade sozinha** do servidor local (`2× Xeon E5-2680 v4 + RTX 3080`) custa **R\$ 4,81 (US\$ 0,87)** em potência total de tomada (**2,4× mais caro que OpenRouter**) ou **R\$ 3,29 (US\$ 0,60)** apenas no delta incremental acima do *idle* (**1,65× mais caro**), além de levar **~7,5 horas** de GPU sob carga pesada (contra **< 1 hora a 2,7 horas** na nuvem).
2. **Alinhamento metodológico e qualidade científica:**
   - Todos os 4 blocos foram especificados no Cap. 6 para exercitar o cliente `openrouter`, o catálogo M1, o faturamento por `generation_id` e o ledger SQLite real. Substituí-los por inferência local **reduziria** a validade externa da dissertação e ainda sairia mais caro em conta de luz.
3. **Ordem recomendada quando você decidir liberar o orçamento (mantendo hoje em US\$ 0,00):**
   1. **Rodada 1 imediata (~US\$ 0,08–0,10):** `EXP10-B` (US\$ 0,002) + `EXP13-B` (US\$ 0,007) + `EXT2` (US\$ 0,075) — já fecha **RQ2, RQ7 e RQ8** na dissertação por cerca de **R\$ 0,50**, sem depender da anotação humana do `EXP6`.
   2. **Rodada 2 após dupla anotação humana ($\kappa \ge 0,75$):** `EXP6-B` (~US\$ 0,28 / R\$ 1,53) — fecha **RQ6** com rigor integral.
