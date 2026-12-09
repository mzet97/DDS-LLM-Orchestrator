# Gate de TESTES do workspace Rust, POR CRATE (espelho Windows de tools/ws_test.sh).
#
# Por que por crate: `cargo test --workspace` unifica features entre pacotes e
# quebra os testes escritos para o mock. Por crate, cada um roda no seu proprio
# conjunto de features - e as crates com feature `dds` rodam nas DUAS configuracoes.
#
# Classificacao: falha de TESTE/COMPILACAO (codigo) x bloqueio de AMBIENTE
# (aws-lc-sys/NASM, disco cheio, linker ausente). Saida: 1 = falha real,
# 2 = bloqueio de ambiente, 0 = tudo verde.
#
# Uso (a politica de execucao bloqueia scripts nao assinados):
#   powershell -NoProfile -ExecutionPolicy Bypass -File src/rust/tools/ws_test.ps1
$ErrorActionPreference = 'Continue'

if (-not $env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = "$env:USERPROFILE\.cache\tese-rust-target" }
Set-Location (Join-Path $PSScriptRoot '..')

$envRe = 'aws-lc-sys|NASM command not found|failed to create directory|failed to run custom build command|linker .* not found|No space left on device|os error 28'
$fail = 0
$envBlocked = 0

function Invoke-CrateTests {
    param([string]$Crate, [string]$Label, [string[]]$Extra)
    $out = & cargo test -p $Crate @Extra -- --test-threads=1 2>&1
    $rc = $LASTEXITCODE
    $out | Select-String -Pattern '^test result|FAILED|^error' | Select-Object -Last 12 | ForEach-Object { $_.Line }
    if ($rc -ne 0) {
        $joined = ($out | Out-String)
        if ($joined -match $envRe) {
            Write-Output "BLOQUEADO (ambiente): $Crate ($Label)"
            $script:envBlocked++
        } else {
            Write-Output "FALHOU: $Crate ($Label)"
            $script:fail++
        }
    }
}

foreach ($dir in Get-ChildItem -Path 'crates' -Directory) {
    $c = $dir.Name
    $toml = Join-Path $dir.FullName 'Cargo.toml'
    if (-not (Test-Path $toml)) { continue }
    $content = Get-Content $toml -Raw

    Write-Output "=== $c (default) ==="
    Invoke-CrateTests -Crate $c -Label 'default' -Extra @()

    if ($content -match '(?m)^\[features\]' -and $content -match '(?m)^dds = ') {
        Write-Output "=== $c (dds) ==="
        $env:CYCLONEDDS_STATIC = '1'
        Invoke-CrateTests -Crate $c -Label 'dds' -Extra @('--features', 'dds')
    }

    if ($content -match '(?m)^research-openai = ') {
        Write-Output "=== $c (research-openai) ==="
        Invoke-CrateTests -Crate $c -Label 'research-openai' -Extra @('--features', 'research-openai')
    }
}

Write-Output "WS_TEST_FAIL=$fail"
Write-Output "WS_TEST_ENV_BLOCKED=$envBlocked"
if ($fail -gt 0) { exit 1 }
if ($envBlocked -gt 0) { exit 2 }
exit 0
