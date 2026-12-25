# Run from the repository root. Times include process startup and a final readback.
param(
    [Parameter(Mandatory)][string]$Baseline,
    [string]$Candidate = 'target/release/topbar.exe',
    [ValidateRange(3, 51)][int]$Runs = 7,
    [ValidateSet('All', 'Ultrawide', 'Launcher')][string]$Scenario = 'All'
)
$ErrorActionPreference = 'Stop'
if ($Runs % 2 -eq 0) { throw 'Use an odd number of runs for the median' }
$builds = @{
    Before = (Resolve-Path -LiteralPath $Baseline).Path
    After = (Resolve-Path -LiteralPath $Candidate).Path
}
$cases = [ordered]@{
    Ultrawide = 'size 5120 1440; scale 1; media on; wait 0.55; cpu 0.23; wait 0.5; open media; wait 0.65; close; wait 0.55'
    Launcher = 'size 1920 1080; scale 1.5; media off; now 13:30; wait 0.3; open launcher; wait 0.6; type 18% of 240; wait 0.3; open settings; wait 1.5; key esc; wait 0.5'
}
New-Item -Path shots -ItemType Directory -Force | Out-Null
foreach ($case in $cases.Keys) {
    if ($Scenario -ne 'All' -and $Scenario -ne $case) { continue }
    $times = @{ Before = @(); After = @() }
    foreach ($i in 0..$Runs) {
        $order = if ($i % 2) { 'After', 'Before' } else { 'Before', 'After' }
        foreach ($name in $order) {
            $script = $cases[$case] + "; shot shots/bench-$case-$name.png 0 0 1920 144"
            $timer = [Diagnostics.Stopwatch]::StartNew()
            & $builds[$name] sim $script | Out-Null
            $timer.Stop()
            if ($LASTEXITCODE) { throw "Simulator failed for $name in $case" }
            if ($i -gt 0) { $times[$name] += $timer.Elapsed.TotalMilliseconds }
        }
    }
    $mid = [int](($Runs - 1) / 2)
    $before = ($times.Before | Sort-Object)[$mid]
    $after = ($times.After | Sort-Object)[$mid]
    [pscustomobject]@{
        Scenario = $case
        RunsPerBuild = $Runs
        BeforeMedianMs = [math]::Round($before, 1)
        AfterMedianMs = [math]::Round($after, 1)
        TimeSavedPercent = [math]::Round(100 * (1 - $after / $before), 1)
    }
}
