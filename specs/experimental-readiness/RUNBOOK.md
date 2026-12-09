# RUNBOOK

## 1. Etapa atual (offline, US$ 0)

```powershell
$env:CARGO_TARGET_DIR="$env:USERPROFILE\.cache\tese-rust-target"
$env:CYCLONEDDS_STATIC='1'
Set-Location src\rust
cargo fmt --all -- --check
cargo clippy -p openrouter -p luna-planner -p workflow-engine -p agent -p frontier-runtime --all-targets --features dds -- -D warnings
cargo test -p openrouter -p luna-planner -p workflow-engine
cargo test -p agent -p frontier-runtime --features dds -- --test-threads=1
powershell -NoProfile -ExecutionPolicy Bypass -File tools/ws_test.ps1   # gate do workspace (Windows)
```

```bash
# Linux
cd src/rust && bash tools/ws_test.sh
```

```bash
# Baselines offline (sem rede)
cd src/rust/baselines/py
python -m unittest tests.test_openrouter_provider tests.test_dds_active
```

## 2. Harness (alvo do M7)

```bash
python -m baselines.cli plan       --profile development
python -m baselines.cli validate   --profile development
python -m baselines.cli dry-run    --profile development
python -m baselines.cli run-offline --profile development
python -m baselines.cli estimate   --profile confirmatory
python -m baselines.cli report     --campaign-id <id>
```

## 3. Campanha futura — **NÃO EXECUTAR NESTA ETAPA**

Os comandos abaixo ficam documentados para uso **após** autorização explícita do
autor e aprovação metodológica. Nenhum deles pode ser executado agora.

```bash
# Fase B — smoke real (requer autorização; habilita chamadas pagas)
#   1. alterar live_requests_enabled para true no catálogo (autorização)
#   2. python -m baselines.cli run --profile smoke --allow-paid-api ...
# Fase C — piloto científico (requer autorização + estimativa aprovada)
# Fase D — confirmatória (requer orientação + margens TOST pré-registradas)
```

## 4. Verificações de segurança antes de qualquer execução paga

```bash
grep -n "live_requests_enabled" config/models.openrouter.toml   # deve ser false
grep -rn "allow-paid-api" baselines/py/baselines/                # nenhum script de campanha paga ativo
```
