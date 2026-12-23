<#
.SYNOPSIS
Compila e executa o DDS-LLM-Orchestrator Control Panel (axum web UI) nativamente no Windows.

.DESCRIPTION
Usa CARGO_TARGET_DIR fora de shares de rede (por padrao em %LOCALAPPDATA%\tese-rust-target)
e sobe o servidor HTTP local em http://127.0.0.1:<Port>.
#>
param(
    [switch]$WithDds,
    [switch]$Release,
    [string]$BindHost = "127.0.0.1",
    [int]$Port = 5000,
    [int]$Domain = 170,
    [switch]$OpenBrowser
)

$ErrorActionPreference = "Stop"
$RustRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
if (-not $env:CARGO_TARGET_DIR) {
    $env:CARGO_TARGET_DIR = Join-Path $env:LOCALAPPDATA "tese-rust-target"
}
$env:CP_PROJECT_ROOT = $RustRoot
$env:CP_SUPERVISOR_HOST = $BindHost
$env:CP_SUPERVISOR_PORT = "$Port"
$env:DDS_DOMAIN = "$Domain"
$env:CP_MODEL_CATALOG = Join-Path $RustRoot "config\models.openrouter.toml"

$cargoArgs = @("build", "-p", "control-panel", "--bin", "control-panel")
if ($Release) { $cargoArgs += "--release" }
if ($WithDds) {
    $env:CYCLONEDDS_STATIC = "1"
    $cargoArgs += @("--features", "dds")
}

Write-Host "[control-panel] RustRoot=$RustRoot"
Write-Host "[control-panel] CARGO_TARGET_DIR=$($env:CARGO_TARGET_DIR)"
Write-Host "[control-panel] cargo $($cargoArgs -join ' ')"

Push-Location $RustRoot
try {
    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) {
        throw "Falha ao compilar control-panel (exit=$LASTEXITCODE)"
    }
    $profileDir = if ($Release) { "release" } else { "debug" }
    $exe = Join-Path $env:CARGO_TARGET_DIR "$profileDir\control-panel.exe"
    $url = "http://${BindHost}:${Port}"
    Write-Host "[control-panel] Iniciando $exe em $url ..."
    if ($OpenBrowser) {
        Start-Process $url
    }
    & $exe
} finally {
    Pop-Location
}
