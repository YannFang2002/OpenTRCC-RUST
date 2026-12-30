param(
  [int]$PhaseSeconds = 10,
  [int]$AnimationSeconds = 20,
  [string]$Output = ''
)
$ErrorActionPreference = 'Stop'
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
Set-Location (Split-Path -Parent $PSScriptRoot)
if ([string]::IsNullOrWhiteSpace($Output)) {
  $Output = Join-Path $PWD ("target\profile-" + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
& $PSScriptRoot\build.ps1
if ($LASTEXITCODE -ne 0) { throw "build failed ($LASTEXITCODE)" }
$arguments = @('--profile-run', $Output, '--phase-seconds', $PhaseSeconds, '--seconds', $AnimationSeconds)
if ($env:OPENTRCC_PROFILE_SENSORS -eq '1') { $arguments += '--profile-sensors' }
if ($env:OPENTRCC_PROFILE_THEME) { $arguments += @('--theme', $env:OPENTRCC_PROFILE_THEME) }
$profileProcess = Start-Process -WindowStyle Hidden -FilePath (Resolve-Path 'target\release\OpenTRCC-Rust.exe') -ArgumentList $arguments -Wait -PassThru
if ($profileProcess.ExitCode -ne 0) { throw "profile failed ($($profileProcess.ExitCode))" }
Import-Csv (Join-Path $Output 'samples.csv') | Group-Object phase | ForEach-Object {
  $last = $_.Group[-1]
  [PSCustomObject]@{ phase=$_.Name; workingSetMiB=$last.ws_mib; privateMiB=$last.private_mib; cpuMs=$last.cpu_ms; frameP95Ms=$last.frame_p95_ms; uiP95Ms=$last.ui_p95_ms; rendered=$last.rendered; sent=$last.sent; handles=$last.handles }
} | Format-Table
Write-Host "Raw samples: $Output\samples.csv"
