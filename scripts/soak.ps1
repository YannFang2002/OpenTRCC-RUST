param([int]$Seconds = 1800, [switch]$Profile)
$ErrorActionPreference = 'Stop'
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
Set-Location (Split-Path -Parent $PSScriptRoot)
$env:OPENTRCC_DATA_DIRECTORY = Join-Path $PWD 'target\soak-data'
$probe = Join-Path $PWD 'target\release\opentrcc-probe.exe'
if ($Profile) {
  $out = Join-Path $PWD ("target\profile-" + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
  $profileProcess = Start-Process -WindowStyle Hidden -FilePath (Join-Path $PWD 'target\release\OpenTRCC-Rust.exe') -ArgumentList @('--profile-run',$out,'--phase-seconds',[Math]::Max(2,[Math]::Min(60,[int]($Seconds / 9))),'--seconds',$Seconds) -Wait -PassThru
  if ($profileProcess.ExitCode -ne 0) { throw "profile failed ($($profileProcess.ExitCode))" }
  Get-Content (Join-Path $out 'samples.csv')
  exit 0
}
$deadline = [DateTime]::UtcNow.AddSeconds($Seconds)
while ([DateTime]::UtcNow -lt $deadline) {
  & $probe doctor | Out-Host
  if ($LASTEXITCODE -ne 0) { throw "probe doctor failed ($LASTEXITCODE)" }
  Start-Sleep -Seconds 30
}
