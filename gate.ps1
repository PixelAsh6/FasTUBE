# FasTUBE gate runner: fmt, clippy, tests, deny. Prints one summary
# line per gate plus failures only. Usage: powershell -File gate.ps1
# Flags: -Fix (rustfmt applies instead of checking), -Jobs N (cargo -j).
param(
    [switch]$Fix,
    [switch]$Quick,
    [int]$Jobs = 0
)
$ErrorActionPreference = 'Continue'
Set-Location "$PSScriptRoot\windows"
$sw = [Diagnostics.Stopwatch]::StartNew()
$jobsArg = @(); if ($Jobs -gt 0) { $jobsArg = @('-j', $Jobs) }
$failed = 0

function Gate($name, $started) {
    $ok = $LASTEXITCODE -eq 0
    if (-not $ok) { $script:failed++ }
    $elapsed = ((Get-Date) - $started).TotalSeconds
    Write-Host ("{0,-8} {1}  ({2:n0}s)" -f $name, $(if ($ok) { 'PASS' } else { 'FAIL' }), $elapsed) -ForegroundColor ($(if ($ok) { 'Green' } else { 'Red' }))
}

if ($Quick) {
    # Type-check only: the mid-fix loop's gate, seconds not minutes.
    $t = Get-Date
    cargo check --workspace --all-targets @jobsArg 2>&1 | Select-String -Pattern '^error' -Context 0, 4 | ForEach-Object { $_.Context.PostContext; $_.Line }
    Gate 'check' $t
    exit $failed
}

$t = Get-Date
if ($Fix) { cargo fmt; Gate 'fmt' $t } else { cargo fmt --check; Gate 'fmt' $t }

$t = Get-Date
cargo clippy --workspace --all-targets -- -D warnings @jobsArg
Gate 'clippy' $t

$t = Get-Date
cargo test --workspace @jobsArg 2>&1 | Select-String -Pattern 'test result:|FAILED|^error' | ForEach-Object { $_.Line }
Gate 'test' $t

$t = Get-Date
cargo deny check licenses bans sources advisories 2>&1 | Select-String -Pattern '^\w+ (ok|FAILED)' | ForEach-Object { $_.Line }
Gate 'deny' $t

$sw.Stop()
Write-Host ("TOTAL {0:n0}s - {1} gate(s) failed" -f $sw.Elapsed.TotalSeconds, $failed) -ForegroundColor ($(if ($failed -eq 0) { 'Green' } else { 'Red' }))
exit $failed
