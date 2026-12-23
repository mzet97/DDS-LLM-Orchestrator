<#
.SYNOPSIS
Compila e executa o DDS-LLM-Orchestrator Studio (egui) nativamente no Windows.

.DESCRIPTION
Usa CARGO_TARGET_DIR fora de shares de rede (por padrao em %LOCALAPPDATA%\tese-rust-target)
e inicializa o binario `studio.exe`. A feature `dds` e opcional (requer CycloneDDS/CMake/MSVC).
#>
param(
    [switch]$WithDds,
    [switch]$Release,
    [int]$Domain = 170,
    [string]$InferUrl = "http://127.0.0.1:8080",
    [string]$OrchUrl = "http://127.0.0.1:8080"
)

$ErrorActionPreference = "Stop"
$RustRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
if (-not $env:CARGO_TARGET_DIR) {
    $env:CARGO_TARGET_DIR = Join-Path $env:LOCALAPPDATA "tese-rust-target"
}
if (-not (Get-Command nasm -ErrorAction SilentlyContinue)) {
    $env:AWS_LC_SYS_PREBUILT_NASM = "1"
}
$env:STUDIO_DDS_DOMAIN = "$Domain"
$env:STUDIO_INFER_URL = $InferUrl
$env:STUDIO_ORCH_URL = $OrchUrl
$env:STUDIO_CATALOG_PATH = Join-Path $RustRoot "config\models.openrouter.toml"

$cargoArgs = @("build", "-p", "orchestrator-studio", "--bin", "studio")
if ($Release) { $cargoArgs += "--release" }
if ($WithDds) {
    $env:CYCLONEDDS_STATIC = "1"
    $cargoArgs += @("--features", "dds")
}

Write-Host "[studio] RustRoot=$RustRoot"
Write-Host "[studio] CARGO_TARGET_DIR=$($env:CARGO_TARGET_DIR)"
Write-Host "[studio] cargo $($cargoArgs -join ' ')"

Push-Location $RustRoot
try {
    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) {
        throw "Falha ao compilar orchestrator-studio (exit=$LASTEXITCODE)"
    }
    $profileDir = if ($Release) { "release" } else { "debug" }
    $exe = Join-Path $env:CARGO_TARGET_DIR "$profileDir\studio.exe"
    Write-Host "[studio] Iniciando $exe (STUDIO_DDS_DOMAIN=$Domain)..."
    & $exe
} finally {
    Pop-Location
}
