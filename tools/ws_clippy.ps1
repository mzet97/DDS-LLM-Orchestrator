# Gate de CLIPPY do workspace Rust, POR CRATE (espelho Windows de tools/ws_clippy.sh).
#
# Por que por crate: `cargo clippy --workspace` unifica features entre pacotes e
# quebra os testes do space v2. Por crate, cada um e avaliado no seu conjunto de
# features - e as crates com feature `dds` sao avaliadas nas DUAS configuracoes.
#
# Classificacao: falha de LINT/COMPILACAO (codigo) x bloqueio de AMBIENTE
# (aws-lc-sys/NASM, disco cheio, linker ausente). Saida: 1 = falha real,
# 2 = bloqueio de ambiente, 0 = tudo verde.
#
# Uso (a politica de execucao bloqueia scripts nao assinados):
#   powershell -NoProfile -ExecutionPolicy Bypass -File src/rust/tools/ws_clippy.ps1
$ErrorActionPreference = 'Continue'

if (-not $env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = "$env:USERPROFILE\.cache\tese-rust-target" }
Set-Location (Join-Path $PSScriptRoot '..')
# SMB/CIFS nao suporta symlink: o CycloneDDS tem de ser estatico.
$env:CYCLONEDDS_STATIC = '1'

$envRe = 'aws-lc-sys|NASM command not found|failed to create directory|failed to run custom build command|linker .* not found|No space left on device|os error 28'
$fail = 0
$envBlocked = 0

function Invoke-CrateClippy {
    param([string]$Crate, [string]$Label, [string[]]$Extra)
    $out = & cargo clippy -p $Crate --all-targets @Extra -- -D warnings 2>&1
    $rc = $LASTEXITCODE
    $out | Select-Object -Last 12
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
    Invoke-CrateClippy -Crate $c -Label 'default' -Extra @()

    if ($content -match '(?m)^\[features\]' -and $content -match '(?m)^dds = ') {
        Write-Output "=== $c (dds) ==="
        Invoke-CrateClippy -Crate $c -Label 'dds' -Extra @('--features', 'dds')
    }

    if ($content -match '(?m)^research-openai = ') {
        Write-Output "=== $c (research-openai) ==="
        Invoke-CrateClippy -Crate $c -Label 'research-openai' -Extra @('--features', 'research-openai')
    }
}

Write-Output "WS_CLIPPY_FAIL=$fail"
Write-Output "WS_CLIPPY_ENV_BLOCKED=$envBlocked"
if ($fail -gt 0) { exit 1 }
if ($envBlocked -gt 0) { exit 2 }
exit 0
