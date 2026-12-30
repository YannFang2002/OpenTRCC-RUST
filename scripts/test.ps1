$ErrorActionPreference = 'Stop'
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
Set-Location (Split-Path -Parent $PSScriptRoot)
& cargo fmt --all -- --check
if ($LASTEXITCODE -ne 0) { throw "cargo fmt failed ($LASTEXITCODE)" }
& cargo test --workspace --locked
if ($LASTEXITCODE -ne 0) { throw "cargo test failed ($LASTEXITCODE)" }
