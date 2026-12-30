$ErrorActionPreference = 'Stop'
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
Set-Location (Split-Path -Parent $PSScriptRoot)
& cargo fmt --all -- --check
if ($LASTEXITCODE -ne 0) { throw "cargo fmt failed ($LASTEXITCODE)" }
& cargo build --release --workspace --locked
if ($LASTEXITCODE -ne 0) { throw "cargo build failed ($LASTEXITCODE)" }
Write-Host 'Release binaries are in target\release.'
