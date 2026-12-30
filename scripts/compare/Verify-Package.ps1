#requires -Version 7.0
# Verify an extracted archive in fresh data directories. Never send to a panel.
param(
    [Parameter(Mandatory)][string]$Archive,
    [Parameter(Mandatory)][string]$Output,
    [string]$SourceThemes
)
$ErrorActionPreference = 'Stop'
$work = (New-Item -ItemType Directory -Path $Output).FullName
Expand-Archive -LiteralPath $Archive -DestinationPath "$work/bin"
$app = Get-ChildItem "$work/bin" -Recurse -Filter 'OpenTRCC-Rust.exe' -File | Select-Object -First 1
$probe = Join-Path $app.DirectoryName 'opentrcc-probe.exe'
$oldData = $env:OPENTRCC_DATA_DIRECTORY
try {
    $env:OPENTRCC_DATA_DIRECTORY = "$work/data"
    $info = & $probe doctor | ConvertFrom-Json
    if ($LASTEXITCODE -or !$info.presentmon -or !$info.pawnio_module -or $info.errors.Count -or $info.themes.Count -ne 4) { throw 'doctor failed' }
    $render = & $probe render overview-320x240 --png "$work/overview.png" --packet "$work/overview.bin" | ConvertFrom-Json
    if ($LASTEXITCODE -or $render.width -ne 320 -or $render.height -ne 240 -or (Get-Item "$work/overview.bin").Length -ne 154112) { throw 'render failed' }
    $root = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
    $replay = & $probe fps-replay "$root/tests/fixtures/presentmon.csv" --freq 10000000 | ConvertFrom-Json
    if ($LASTEXITCODE -or !$replay.frames) { throw 'replay failed' }
    $start = [Diagnostics.ProcessStartInfo]::new($app.FullName)
    $start.WorkingDirectory = $app.DirectoryName
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.ArgumentList.Add('--smoke-test')
    $start.ArgumentList.Add("$work/pages")
    $process = [Diagnostics.Process]::Start($start)
    try {
        if (!$process.WaitForExit(90000)) { $process.Kill(); throw 'Smoke timeout' }
        $pages = @(Get-ChildItem "$work/pages" -Filter page-*.png).Count
        if ($process.ExitCode -ne 0 -or $pages -ne 6) { throw 'Missing smoke pages' }
    } finally { $process.Dispose() }
    $summary = [ordered]@{version=$info.version; builtins=$info.themes.Count; pages=$pages; packet_bytes=(Get-Item "$work/overview.bin").Length
        presentmon=$info.presentmon; pawnio_module=$info.pawnio_module; replay_frames=$replay.frames; replay_current=$replay.current; replay_low=$replay.low1
        archive_bytes=(Get-Item $Archive).Length; archive_sha256=(Get-FileHash $Archive).Hash
        client_sha256=(Get-FileHash $app.FullName).Hash; probe_sha256=(Get-FileHash $probe).Hash}
    if ($SourceThemes) {
        $env:OPENTRCC_DATA_DIRECTORY = "$work/migrated"
        $before = & $probe migrate $SourceThemes --dry-run | ConvertFrom-Json
        if ($LASTEXITCODE -or $before.errors.Count -or (Test-Path "$work/migrated/themes")) { throw 'Dry run failed' }
        $migration = & $probe migrate $SourceThemes | ConvertFrom-Json
        if ($LASTEXITCODE -or $migration.errors.Count -or $before.themes.Count -ne $migration.themes.Count) { throw 'Migration failed' }
        $after = & $probe doctor | ConvertFrom-Json
        if ($LASTEXITCODE -or $after.errors.Count) { throw 'Migrated catalog failed' }
        $index = 0
        $rows = foreach ($theme in $after.themes) {
            $index++
            $test = & $probe render $theme --png "$work/preview-$index.png" --packet "$work/packet-$index.bin" | ConvertFrom-Json
            if ($LASTEXITCODE -or $test.theme -ne $theme -or (Get-Item "$work/packet-$index.bin").Length -ne 154112) { throw "Packet test failed at $index" }
            [PSCustomObject]@{index=$index;success=$true;bytes=(Get-Item "$work/packet-$index.bin").Length;animated=$test.animated}
        }
        $rows | Export-Csv "$work/migration-check.csv" -Encoding utf8NoBOM
        $tokens = foreach ($item in Get-ChildItem -LiteralPath $SourceThemes -Filter *.json -File) {
            foreach ($layer in (Get-Content -Raw -LiteralPath $item.FullName | ConvertFrom-Json).layers) {
                foreach ($value in $layer.text,$layer.value,$layer.source) {
                    foreach ($match in [regex]::Matches([string]$value,'(?<!\{)\{([\w.\-]+)(?=[:}])')) { $match.Groups[1].Value }
                }
            }
        }
        $summary.migration = @{imported=$migration.themes.Count;skipped=$migration.skipped.Count;files=$migration.files;bytes=$migration.bytes;errors=$migration.errors.Count
            total=$index;animated=@($rows | Where-Object animated).Count;sequences=@(Get-ChildItem "$work/migrated/themes/assets" -Filter meta.json -Recurse).Count
            bindings=@($tokens | Sort-Object -Unique)}
    }
    $summary | ConvertTo-Json -Depth 5 | Tee-Object -FilePath "$work/package.json"
} finally { $env:OPENTRCC_DATA_DIRECTORY = $oldData }
