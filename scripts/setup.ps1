$ErrorActionPreference = 'Stop'
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
$root = Split-Path -Parent $PSScriptRoot
New-Item -ItemType Directory -Force -Path (Join-Path $root 'artifacts'), (Join-Path $root 'target\trial') | Out-Null
Write-Host "OpenTRCC-Rust workspace is ready at $root"
Write-Host 'This script leaves the legacy OpenTRCC installation and startup task untouched.'
