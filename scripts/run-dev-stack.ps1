<#
.SYNOPSIS
Sobe o stack DDS local completo no Windows para teste integrado do Studio e Control Panel (custo cloud US$ 0,00).

.DESCRIPTION
Compila (se necessario) e inicia em dominio DDS compartilhado:
  1. studio-noded.exe   (HTTP :4317 + Studio.NodePresence)
  2. orchestrator.exe   (HTTP :8080 + DDS monitor/reaper)
  3. agent.exe x2       (agent-win-1 e agent-win-2, --engine mock, 8 slots)
  4. control-panel.exe  (Web UI http://127.0.0.1:<PanelPort> com Chat DDS)
  5. studio.exe         (Desktop egui com Topologia em Grafo dos Nos)
Use -Stop para encerrar todos os processos do stack.
#>
param(
    [int]$Domain = 170,
    [int]$PanelPort = 8150,
    [switch]$SkipBuild,
    [switch]$Stop
)

$ErrorActionPreference = "Stop"
$RustRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
if (-not $env:CARGO_TARGET_DIR) {
    $env:CARGO_TARGET_DIR = Join-Path $env:LOCALAPPDATA "tese-rust-target"
}
if (-not (Get-Command nasm -ErrorAction SilentlyContinue)) {
    $env:AWS_LC_SYS_PREBUILT_NASM = "1"
}
$env:CYCLONEDDS_STATIC = "1"
$binDir = Join-Path $env:CARGO_TARGET_DIR "release"
$logDir = Join-Path $env:TEMP "dds-dev-stack-logs"
New-Item -ItemType Directory -Force -Path $logDir | Out-Null

if ($Stop) {
    foreach ($name in @("studio", "control-panel", "agent", "orchestrator", "studio-noded")) {
        Get-Process -Name $name -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    }
    Write-Host "[stack] Processos DDS locais encerrados."
    return
}

if (-not $SkipBuild) {
    Push-Location $RustRoot
    try {
        & cargo build --release --features dds `
            -p studio-node --bin studio-noded `
            -p orchestrator --bin orchestrator `
            -p agent --bin agent `
            -p control-panel --bin control-panel `
            -p orchestrator-studio --bin studio
        if ($LASTEXITCODE -ne 0) {
            throw "Falha no build do stack DDS (exit=$LASTEXITCODE)"
        }
    } finally {
        Pop-Location
    }
}

# Encerra instancias antigas para evitar conflito de porta
foreach ($name in @("studio", "control-panel", "agent", "orchestrator", "studio-noded")) {
    Get-Process -Name $name -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
}
Start-Sleep -Milliseconds 500

$env:STUDIO_NODE_DDS_DOMAIN = "$Domain"
$env:STUDIO_NODE_PORT = "4317"
$env:STUDIO_NODE_BIND = "127.0.0.1"
$env:STUDIO_NODE_DB = Join-Path $logDir "studio-node.db"
Start-Process -FilePath (Join-Path $binDir "studio-noded.exe") `
    -RedirectStandardOutput (Join-Path $logDir "studio-noded.out.log") `
    -RedirectStandardError (Join-Path $logDir "studio-noded.err.log") `
    -WindowStyle Hidden

Start-Process -FilePath (Join-Path $binDir "orchestrator.exe") `
    -ArgumentList @("--dds-domain", "$Domain", "--bind", "127.0.0.1", "--port", "8080") `
    -RedirectStandardOutput (Join-Path $logDir "orchestrator.out.log") `
    -RedirectStandardError (Join-Path $logDir "orchestrator.err.log") `
    -WindowStyle Hidden

foreach ($id in @("agent-win-1", "agent-win-2")) {
    Start-Process -FilePath (Join-Path $binDir "agent.exe") `
        -ArgumentList @(
            "--agent-id", $id,
            "--engine", "mock",
            "--slots", "8",
            "--model", "deepseek/deepseek-v4.1-flash-1017",
            "--dds-domain", "$Domain"
        ) `
        -RedirectStandardOutput (Join-Path $logDir "$id.out.log") `
        -RedirectStandardError (Join-Path $logDir "$id.err.log") `
        -WindowStyle Hidden
}

$env:CP_PROJECT_ROOT = $RustRoot
$env:CP_SUPERVISOR_HOST = "127.0.0.1"
$env:CP_SUPERVISOR_PORT = "$PanelPort"
$env:DDS_DOMAIN = "$Domain"
$env:CP_MODEL_CATALOG = Join-Path $RustRoot "config\models.openrouter.toml"
Start-Process -FilePath (Join-Path $binDir "control-panel.exe") `
    -RedirectStandardOutput (Join-Path $logDir "control-panel.out.log") `
    -RedirectStandardError (Join-Path $logDir "control-panel.err.log") `
    -WindowStyle Hidden

Start-Sleep -Seconds 2

$env:STUDIO_DDS_DOMAIN = "$Domain"
$env:STUDIO_INFER_URL = "http://127.0.0.1:8081"
$env:STUDIO_ORCH_URL = "http://127.0.0.1:8080"
$env:STUDIO_DISPATCH_URL = "http://127.0.0.1:8080"
$env:STUDIO_CATALOG_PATH = Join-Path $RustRoot "config\models.openrouter.toml"
Start-Process -FilePath (Join-Path $binDir "studio.exe")

Write-Host ""
Write-Host "[stack] Stack DDS completo ativo no dominio $Domain (custo cloud: US$ 0,00):"
Write-Host "  - Studio Desktop (egui, Grafo dos Nos): studio.exe"
Write-Host "  - Control Panel Web:                    http://127.0.0.1:$PanelPort"
Write-Host "  - Orchestrator HTTP/DDS:                http://127.0.0.1:8080"
Write-Host "  - Studio Node HTTP/DDS:                 http://127.0.0.1:4317"
Write-Host "  - Agentes DDS (mock, 8 slots cada):     agent-win-1, agent-win-2"
Write-Host "  - Logs:                                 $logDir"
Write-Host "  - Para parar tudo: .\scripts\run-dev-stack.ps1 -Stop"
