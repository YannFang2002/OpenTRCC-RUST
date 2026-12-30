#requires -Version 7.0
# Runs the original .NET desktop assemblies in an isolated test host. No USB requests.
param(
    [string]$LegacyRoot = (Join-Path $PSScriptRoot '../../../../OpenTRCC'),
    [string]$Output = '',
    [ValidateRange(1,50)][int]$Rounds = 5,
    [ValidateRange(100,100000)][int]$Frames = 1000,
    [ValidateRange(0,10000)][int]$Warmup = 100,
    [ValidateRange(3,600)][int]$PhaseSeconds = 8,
    [ValidateRange(5,3600)][int]$AnimationSeconds = 40,
    [ValidateSet('All','Desktop','Frames','Screens','Pixels')][string]$Mode = 'All',
    [string]$FrameSource = ''
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$legacy = (Resolve-Path -LiteralPath $LegacyRoot).Path
$src = (Resolve-Path (Join-Path $legacy 'src/OpenTRCC.App/bin/Release/net9.0-windows')).Path
$dotnet = Join-Path $legacy '.dotnet/dotnet.exe'
$probe = Join-Path $root 'target/release/opentrcc-probe.exe'
$rust = Join-Path $root 'target/release/OpenTRCC-Rust.exe'
if (!(Test-Path $rust) -or !(Test-Path $probe)) { throw 'Build first with scripts/build.ps1' }
if (!$Output) { $Output = Join-Path $root ('target/compare-' + (Get-Date -Format 'yyyyMMdd-HHmmss')) }
if ($Mode -eq 'Pixels' -and !$FrameSource) { throw 'Provide -FrameSource with the previous Frames output' }
$work = (New-Item -ItemType Directory -Path $Output).FullName
$bin = Join-Path $work 'legacy-bin'
$version = (Get-Item "$src/OpenTRCC.dll").VersionInfo.ProductVersion
Write-Host "C# $version / $(& $probe --version)"
& $dotnet build "$PSScriptRoot/compare/Legacy.csproj" -c Release -p:LegacyBin="$src" --artifacts-path "$work/build" -o $bin --nologo
if ($LASTEXITCODE) { throw 'Legacy measurement adapter did not compile' }
Copy-Item "$src/*.dll","$src/OpenTRCC.*.json","$src/runtimes" -Destination $bin -Recurse -Force
$hostArgs = @('exec','--depsfile',"$bin/OpenTRCC.deps.json",'--runtimeconfig',"$bin/OpenTRCC.runtimeconfig.json","$bin/Legacy.dll")
$manifest = [ordered]@{
    measured=(Get-Date -Format o); mode=$Mode; legacy=$version; rust=(& $probe --version)
    os=[Environment]::OSVersion.VersionString; logicalProcessors=[Environment]::ProcessorCount
    phaseSeconds=$PhaseSeconds; animationSeconds=$AnimationSeconds; frames=$Frames; warmup=$Warmup; rounds=$Rounds
    binaries=@(Get-FileHash "$bin/OpenTRCC.dll","$bin/OpenTRCC.Core.dll",$rust,$probe | ForEach-Object { @{file=(Split-Path $_.Path -Leaf);sha256=$_.Hash} })
}
$manifest | ConvertTo-Json -Depth 4 | Set-Content "$work/manifest.json" -Encoding utf8NoBOM
function Invoke-ComparisonProcess([string]$Exe,[string[]]$Arguments,[bool]$Reference) {
    $start = [Diagnostics.ProcessStartInfo]::new($Exe)
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.WorkingDirectory = $work
    $start.Environment['OPENTRCC_DATA_DIRECTORY'] = "$work/isolated-data"
    # Scope the WPF page driver to this single copy of OpenTRCC only.
    if ($Reference) { $start.Environment['DOTNET_STARTUP_HOOKS'] = "$bin/Legacy.dll" }
    foreach ($arg in $Arguments) { $start.ArgumentList.Add($arg) }
    $proc = [Diagnostics.Process]::Start($start)
    try {
        if (!$proc.WaitForExit((120 + $PhaseSeconds * 8 + $AnimationSeconds)*1000)) {
            $proc.Kill(); throw "Isolated process timed out: $Exe"
        }
        if ($proc.ExitCode -ne 0) { throw "$Exe failed ($($proc.ExitCode))" }
    } finally { $proc.Dispose() }
}
if ($Mode -in 'All','Desktop') {
    Invoke-ComparisonProcess $dotnet @("$bin/OpenTRCC.dll",'--no-display','--tray','profile',"$work/csharp",$PhaseSeconds) $true
    Invoke-ComparisonProcess $rust @('--profile-run',"$work/rust",'--profile-sensors','--phase-seconds',$PhaseSeconds,'--seconds',$AnimationSeconds) $false
    foreach ($client in 'csharp','rust') {
        $groups=Import-Csv "$work/$client/samples.csv" | Group-Object phase
        foreach ($phase in 'cold-tray','overview','editor','hidden') {
            if ($phase -notin $groups.Name) { throw "Missing $client phase $phase" }
        }
        Write-Host $client
        $groups | ForEach-Object {$_.Group[-1]} | Format-Table phase,seconds,ws_mib,private_mib,cpu_ms,handles,frame_p95_ms,ui_p95_ms
    }
}
if ($Mode -in 'All','Frames') {
    $rows = foreach ($round in 1..$Rounds) {
        $engines = if ($round % 2) { 'csharp','rust' } else { 'rust','csharp' }
        foreach ($file in Get-ChildItem "$root/themes/builtin/*.json") {
            $hash = (Get-FileHash $file.FullName).Hash
            if ($hash -ne (Get-FileHash "$legacy/themes/$($file.Name)").Hash) { throw "Theme mismatch: $($file.Name)" }
            $id = $file.BaseName
            foreach ($engine in $engines) {
                if ($engine -eq 'rust') {
                    $result = & $probe bench --theme $file.FullName --warmup $Warmup --frames $Frames | ConvertFrom-Json
                } else {
                    $result = & $dotnet @hostArgs bench $file.FullName $Frames $Warmup "$work/$id-csharp.png" | ConvertFrom-Json
                }
                if ($LASTEXITCODE -or $result.frames -ne $Frames -or $result.packet_bytes -ne 154112 -or $result.theme -ne $id -or $result.p95_ms -le 0) { throw "Invalid result $engine $id" }
                [PSCustomObject]@{round=$round;engine=$engine;theme=$id;warmup=$Warmup;frames=$Frames;mean_ms=$result.mean_ms;p95_ms=$result.p95_ms;packet_bytes=$result.packet_bytes;sha256=$hash}
            }
            if ($round -eq 1) {
                & $probe render $file.FullName --ms (($Frames-1)*50) --png "$work/$id-rust.png" | Out-Null
                if ($LASTEXITCODE) { throw 'PNG failed' }
            }
        }
    }
    $rows | Export-Csv "$work/frames.csv" -Encoding utf8NoBOM
    $rows | Format-Table round,engine,theme,mean_ms,p95_ms
}
if ($Mode -in 'All','Frames','Pixels') {
    $source = if ($Mode -eq 'Pixels') { (Resolve-Path -LiteralPath $FrameSource).Path } else { $work }
    $baseRun = Get-Content -Raw "$source/manifest.json" | ConvertFrom-Json
    foreach ($binary in $manifest.binaries) {
        if ($binary.sha256 -notin $baseRun.binaries.sha256) { throw 'Use the same binaries as in the frame run' }
    }
    $compare = foreach ($file in Get-ChildItem "$root/themes/builtin/*.json") {
        $id = $file.BaseName
        $render = & $probe render $file.FullName --ms (($baseRun.frames-1)*50) --png "$work/$id-check.png" --packet "$work/$id.bin" | ConvertFrom-Json
        if ($LASTEXITCODE -or $render.width -ne 320 -or $render.height -ne 240) { throw "Render failed $id" }
        if ((Get-FileHash "$work/$id-check.png").Hash -ne (Get-FileHash "$source/$id-rust.png").Hash) { throw "Different PNG $id" }
        $diff = & $dotnet @hostArgs pixels "$source/$id-csharp.png" "$work/$id-check.png" "$work/$id.bin" | ConvertFrom-Json
        if ($LASTEXITCODE -or $diff.pixels -ne 76800 -or $diff.bytes -ne 154112) { throw "Check failed $id" }
        $diff | Select-Object @{n='theme';e={$id}},*
    }
    $compare | Export-Csv "$work/pixels.csv" -Encoding utf8NoBOM
    $compare | Format-Table theme,pixels,changed,over16,mae,bytes,equal
    if ($false -in $compare.equal) { throw 'Encoder output differs on identical pixels' }
}
if ($Mode -in 'All','Screens') {
    Invoke-ComparisonProcess $dotnet @("$bin/OpenTRCC.dll",'--no-display','--tray','screens',"$work/wpf",5) $true
    Invoke-ComparisonProcess $rust @('--smoke-test',"$work/rust-screen",'--smoke-sensors') $false
    Invoke-ComparisonProcess $rust @('--smoke-test',"$work/compact",'--compact') $false
    foreach ($dir in 'wpf','rust-screen','compact') {
        $inventory = Get-Content -Raw "$work/$dir/sensor-ids.json" | ConvertFrom-Json
        if (!$inventory.ids.Count) { throw "No sensors for $dir" }
        Write-Host "$dir $($inventory.available.Count) / $($inventory.ids.Count)"
    }
}
Write-Host "Results in $work"
