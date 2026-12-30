param([int]$Frames = 600)
$ErrorActionPreference = 'Stop'
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
Set-Location (Split-Path -Parent $PSScriptRoot)
$env:OPENTRCC_DATA_DIRECTORY = Join-Path $PWD 'target\benchmark-data'
& .\target\release\opentrcc-probe.exe bench --theme aurora-320x240 --frames $Frames
