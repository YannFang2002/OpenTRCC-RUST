$ErrorActionPreference = 'Stop'
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
Set-Location (Split-Path -Parent $PSScriptRoot)
& $PSScriptRoot\build.ps1
if ($LASTEXITCODE -ne 0) { throw "build failed ($LASTEXITCODE)" }
$version = (Get-Content Cargo.toml | Select-String '^version = ' | Select-Object -First 1).Line.Split('"')[1]
$root = (Resolve-Path .).Path
$packageRoot = [IO.Path]::GetFullPath((Join-Path $root 'target\package'))
if (-not $packageRoot.StartsWith($root, [StringComparison]::OrdinalIgnoreCase)) { throw "invalid package path" }
$stage = Join-Path $packageRoot "OpenTRCC-Rust-$version"
# Preserve previous builds and avoid mixing unrelated files into a repeat build.
if (Test-Path -LiteralPath $stage) {
    $stage = Join-Path $packageRoot ([guid]::NewGuid().ToString('N')) "OpenTRCC-Rust-$version"
}
New-Item -ItemType Directory -Force -Path $stage, (Join-Path $stage 'themes'), (Join-Path $stage 'assets\icon'), (Join-Path $stage 'third_party\presentmon'), (Join-Path $stage 'third_party\pawnio'), (Join-Path $stage 'docs') | Out-Null
Copy-Item target\release\OpenTRCC-Rust.exe, target\release\opentrcc-probe.exe $stage
Copy-Item themes\builtin\* (Join-Path $stage 'themes')
Copy-Item assets\icon\* (Join-Path $stage 'assets\icon')
Copy-Item third_party\presentmon\* (Join-Path $stage 'third_party\presentmon')
Copy-Item third_party\pawnio\AMDFamily17.bin, third_party\pawnio\COPYING, third_party\pawnio\PawnIO.Modules-0.2.12-source.zip (Join-Path $stage 'third_party\pawnio')
Copy-Item docs\* (Join-Path $stage 'docs') -Recurse
Copy-Item LICENSE (Join-Path $stage 'LICENSE')
Copy-Item README.md (Join-Path $stage 'README.md')
$zip = Join-Path $PWD "artifacts\OpenTRCC-Rust-$version-win64.zip"
New-Item -ItemType Directory -Force -Path (Split-Path -Parent $zip) | Out-Null
$tempZip = Join-Path $packageRoot ([guid]::NewGuid().ToString('N') + '.zip')
Compress-Archive -LiteralPath $stage -DestinationPath $tempZip -CompressionLevel Optimal
[IO.File]::Move($tempZip, $zip, $true)
Get-FileHash $zip -Algorithm SHA256 | Format-List | Tee-Object -FilePath (Join-Path $PWD "artifacts\OpenTRCC-Rust-$version-win64.sha256.txt")
Write-Host "Package created at $zip"
