# Gate estatico de performance (Clippy perf + allocs + async locks + large futures), POR CRATE.
# Espelho Windows de tools/ws_perf_clippy.sh.
#
# Uso:
#   powershell -NoProfile -ExecutionPolicy Bypass -File src/rust/tools/ws_perf_clippy.ps1
#   powershell -NoProfile -ExecutionPolicy Bypass -File src/rust/tools/ws_perf_clippy.ps1 -Crates dds-dataspace,agent
param(
    [string[]]$Crates = @(),
    [switch]$DenyWarnings
)
$ErrorActionPreference = 'Continue'

if (-not $env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = "$env:USERPROFILE\.cache\tese-rust-target" }
$env:CYCLONEDDS_STATIC = '1'
Set-Location (Join-Path $PSScriptRoot '..')

if ($Crates.Count -eq 0) {
    $Crates = Get-ChildItem -Path 'crates' -Directory |
        Where-Object { Test-Path (Join-Path $_.FullName 'Cargo.toml') } |
        Sort-Object Name |
        ForEach-Object { $_.Name }
} else {
    $Crates = $Crates | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim() } | Where-Object { $_ -ne '' }
}

$level = if ($DenyWarnings) { '-D' } else { '-W' }
$perfFlags = @(
    $level, 'clippy::perf',
    $level, 'clippy::redundant_clone',
    $level, 'clippy::large_enum_variant',
    $level, 'clippy::await_holding_lock',
    $level, 'clippy::large_futures'
)

$totalWarnings = 0
$failed = 0

foreach ($c in $Crates) {
    Write-Output "=== perf-clippy: $c (default) ==="
    $out = & cargo clippy -p $c --lib --bins --message-format=short -- @perfFlags 2>&1
    $rc = $LASTEXITCODE
    $warns = $out | Where-Object { $_ -match 'warning:|error:' }
    if ($warns) {
        $warns | ForEach-Object { Write-Output $_ }
        $totalWarnings += ($warns | Measure-Object).Count
    } else {
        Write-Output "(clean)"
    }
    if ($rc -ne 0) { $failed++ }
}

Write-Output "WS_PERF_CLIPPY_WARNINGS=$totalWarnings"
Write-Output "WS_PERF_CLIPPY_FAILED=$failed"
if ($failed -gt 0) { exit 1 }
exit 0
