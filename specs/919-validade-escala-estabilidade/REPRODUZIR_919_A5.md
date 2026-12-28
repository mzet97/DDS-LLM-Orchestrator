# Guia de Reprodução Independente — Campanha 919 Fase A5

Este guia permite a **qualquer revisor sem acesso às VMs do laboratório** reproduzir **100% dos 19 arquivos em `pares/` e todas as análises numéricas em `resultados/`** usando exclusivamente o pacote `entrega_919_a5.zip`, em custo **US\$ 0,00**.

## 1. Versões e Dependências Testadas

- **Python (análise estatística):** Python `3.12.3`, `numpy 2.5.5`, `scipy 1.18.1`, `pytest 9.1.1`
- **Geração de figuras vetoriais (`14 cm`, `≥ 14,5 pt`):** `matplotlib 3.11.2`
- **Baselines medidos:** Microsoft Agent Framework (`agent-framework 1.18.0`), LangGraph (`1.2.11`)
- **Runtime Rust histórico (`c49c109`):** `c49c1097b131de8e545b54f2b7ed843f8d8ef0c2`, `cyclonedds = 3.2.0` (`cyclonedds-src 1.0.3`, Eclipse CycloneDDS `11.0.1`, vínculo estático `needed_ddsc = 0`)
- **Protótipo nativo Rust (`wf-daemon`, Fase A5):** patch `correcoes/wf_daemon_native_a5.patch` sobre `c49c1097...`, binário estático SHA-256 `67c88158ab6df251a9b716d6003406edd107e16a28c6da3f6f17b0455366e3a1`

## 2. Reprodução Offline Completa em Pasta Limpa (Sem VM!)

Extraia `entrega_919_a5.zip` em uma pasta vazia (ex.: `/tmp/repro_a5`) e execute:

```bash
cd /tmp/repro_a5

# 1. Verificar integridade criptográfica de toda a entrega (SHA256SUMS_A5.txt exclui a si mesmo)
sha256sum -c SHA256SUMS_A5.txt

# 2. Regenerar todos os 19 CSVs em pares/ e resultados/ em pasta limpa usando APENAS fontes/
mkdir -p /tmp/repro_a5_out
python3 scripts/reproduzir_tudo_a5.py --fontes-dir fontes --out-dir /tmp/repro_a5_out

# 3. Conferir igualdade exata de todos os 19 pares e dos resultados recalculados
diff -ru pares /tmp/repro_a5_out/pares

# 4. Rodar suíte de regressão do TOST numericamente estável (5 testes marcados como sintéticos)
pytest -v -W ignore::pytest.PytestUnknownMarkWarning testes/test_stats_a5.py

# 5. Validar MATRIZ_RQ_919_A5.csv em modo estrito (30 linhas x 14 campos)
python3 -c "import csv; r=list(csv.reader(open('MATRIZ_RQ_919_A5.csv', encoding='utf-8'), strict=True)); assert len(r)==31 and all(len(x)==14 for x in r); print('MATRIZ OK:', len(r)-1, 'x 14')"

# 6. Limpar saída temporária
rm -rf /tmp/repro_a5_out
```

Se possuir também `Kit_Execucao_DDS_919_A5.zip` extraído em `$KIT`, rode os dois verificadores independentes diretamente sobre os pares gerados:

```bash
python3 "$KIT/revisao/Verificar_919_A4.py" \
  --h3 pares/h3_pos_falha.csv \
  --vazao pares/h2_c8_vazao_maf.csv \
  --p95 pares/h2_c8_p95_maf.csv

for spec in \
  "h1_0ms_extra_maf.csv:h1_ms" \
  "h1_0ms_fracao_maf.csv:h1_pp" \
  "h1_50ms_extra_maf.csv:h1_ms" \
  "h1_50ms_fracao_maf.csv:h1_pp"
do
  f="${spec%%:*}"; m="${spec##*:}"
  python3 "$KIT/referencias/Conferir_919_A3.py" --pares "pares/$f" --metrica "$m"
done
```

## 3. Reprodução do Protótipo Nativo Rust `wf-daemon` (Opcional, em Máquina com Rust + CycloneDDS)

```bash
git clone <repo_local_em_c49c109> ws-a5-repro
cd ws-a5-repro && git checkout --detach c49c1097b131de8e545b54f2b7ed843f8d8ef0c2
git apply /caminho/para/entrega_919_a5/correcoes/wf_daemon_native_a5.patch
export CARGO_TARGET_DIR="$HOME/.cache/tese-rust-target-a5-repro"
export CYCLONEDDS_STATIC=1
cargo test -p client --features dds dag_runner
cargo clippy -p client --features dds --all-targets -- -D warnings
cargo build --release -p client --bin wf-daemon --features dds
```

## 4. Restrições de Dados Compartilháveis

- Os recortes em `fontes/` contêm todos os registros numéricos, IDs de pares, timestamps em nanossegundos e métricas de processo necessários para reproduzir integralmente H1, H2, H3, A5 nativo 4 braços, P3, escala 3 min, `c16_15min`, `EXP5`, `EXP6-B` (indicadores estruturais), `EXP8`, `EXP10-B`, `EXP13-B`, `RxO` e `RHC`.
- Prompts confidenciais, respostas textuais de nuvem, IDs de cobrança, fichas/identidades de avaliadores humanos, endereços privados de rede e credenciais foram rigorosamente excluídos.
