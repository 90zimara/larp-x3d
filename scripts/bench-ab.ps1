<#
Paired fixed-spot A/B bench for the play folder. Nobody plays: every run starts from the same
save snapshot, stands still where the save loads, and is scored only on a fixed window after
the scene has settled. Arms alternate A B B A A B ... so drift (heat, time of day in the title)
falls on both arms alike.

  cd <play folder>
  powershell -NoProfile -ExecutionPolicy Bypass -File bench-ab.ps1 -Experiment <name> [-Pairs 3] [-MeasureS 120]

The play folder is -Play, else $env:LARP_PLAY_DIR, else the current folder (it must hold
bin\larp.exe). The game is -GameExe, else $env:LARP_GAME_EXE, else the `run "<exe>"` argument of
the play folder's run-bench.cmd. Read the result with bench-read.ps1 (run automatically at the end).

Arms are defined in $Experiments below: switches added on top of $BaseEnv, and optionally an exe
(Exe) copied over bin\larp.exe for the run (so the NVIDIA profile keyed on that path applies to
every arm); without Exe the play folder's own bin\larp.exe runs.

The game is never driven by real input: the post-load screen is passed by LARP_INPUT_SCRIPT
alone (no key presses into the desktop).

From uwutaube's PR #272 (public repo); adapted for 1.3: the arms below price PR #272's switches
(all off by default) against the build as it ships, and leave out everything ruled out
(LARP_VRS lowers the shading rate; LARP_RT_FAST_TRACE 3/4 and the shader clamp switches are on
the breaking list). A switch that changes translated shaders (LARP_DXIL_EXACT, LARP_F16_NATIVE,
LARP_MINMAX_NONZERO, LARP_BFE_NATIVE) translates every shader again on its first run: warm the
cache for each arm before a measured series.

Safety: the data folder (saves, settings) is snapshotted before the first run, restored before
every run and again at the end, so killing the game never leaves a half-written save behind.
The game is stopped by its exact path only, never by image name (larp.exe is also the name of
the offline translate harness).
#>
param(
    [string]$Experiment = 'pr272',
    [string]$Play = '',
    [string]$GameExe = '',
    [int]$Pairs = 3,
    [int]$SettleS = 30,      # after gameplay is first seen
    [int]$MeasureS = 120,    # the scored window
    [int]$BootTimeoutS = 240,
    # Past the title's "press a button" screen: pad A (Cross) through LARP_INPUT_SCRIPT, every
    # PressEveryS from PressFromS to PressUntilS after the process starts. The script is merged
    # into pad slot 0 whether or not the window has focus (keyboard input needs focus, so a
    # SendKeys nudge fails when nobody is at the PC). Scoring starts after the last press.
    # Probed 2026-12-09: the screen (blank, 12 draws) is up by ~24 s; gameplay follows ~25 s
    # after the press (45-53 s from start). Presses must end before gameplay: in-game A acts
    # (a 120 s window let them land in play and the scene swung 2.4k-10k draws within runs).
    [int]$PressFromS = 20,
    [int]$PressUntilS = 36,
    [int]$PressEveryS = 2,
    [string]$Tag = (Get-Date -Format 'yyyy-MM-dd_HH-mm')
)
$ErrorActionPreference = 'Stop'

if (-not $Play) { $Play = if ($env:LARP_PLAY_DIR) { $env:LARP_PLAY_DIR } else { (Get-Location).Path } }
if (-not (Test-Path -PathType Leaf (Join-Path $Play 'bin\larp.exe'))) { throw "not a play folder (no bin\larp.exe): $Play. Pass -Play or run from the play folder." }
if (-not $GameExe) {
    if ($env:LARP_GAME_EXE) { $GameExe = $env:LARP_GAME_EXE }
    else {
        $bench = Join-Path $Play 'run-bench.cmd'
        $m = if (Test-Path $bench) { Select-String -Path $bench -Pattern 'larp[^"]*\.exe"?\s+run\s+"([^"]+)"' | Select-Object -First 1 }
        if ($m) { $GameExe = $m.Matches[0].Groups[1].Value } else { throw 'no game executable: pass -GameExe or set LARP_GAME_EXE' }
    }
}

# ---- the experiment ---------------------------------------------------------------------
# Every arm: where things live, the cap, the meter's submit-path lines.
$BaseEnv = [ordered]@{
    LARP_CACHE_DIR    = "$Play\cache"
    LARP_DATA_DIR     = "$Play\data"
    LARP_FRAME_RATE   = '60'
    LARP_DLSS_PATH    = "$Play\bin\dlss"
    LARP_FSR_PATH     = "$Play\bin\fsr"
    LARP_SUBMIT_TIMES = '1'
}
# PR #272's switches, by group (README "PR #272"). All off by default; LARP_VRS (quality-reducing)
# and the breaking-list values are left out.
$Shader = @{
    LARP_DXIL_EXACT     = '1'
    LARP_F16_NATIVE     = '1'
    LARP_MINMAX_NONZERO = '1'
    LARP_BFE_NATIVE     = '1'
}
$Rt = @{
    LARP_RT_FAST_TRACE       = '2'
    LARP_RT_TOP_BATCH        = '1'
    LARP_RT_NARROW_BARRIERS  = '1'
    LARP_RT_FEWER_BARRIERS   = '1'
    LARP_BARRIER_SUBSUME     = '1'
    LARP_BARRIER_DEDUP       = '1'
    LARP_SCOPED_COPY_BARRIER = '1'
    LARP_BATCH_TRANSITIONS   = '1'
}
$Submit = @{
    LARP_SUBMIT_TRIMS             = '1'
    LARP_COPY_PARALLEL            = '1'
    LARP_OPT_SKIP_UNTOUCHED_LISTS = '1'
    LARP_EARLY_COPY_SIGNAL        = '1'
    LARP_UNMAP_AFTER_COPIES       = '1'
    LARP_DRAW_DEDUP               = '1'
    LARP_INDIRECT_CLAMP_FAST      = '1'
    LARP_BIND_FAST                = '1'
}
$Rest = @{
    LARP_KEPT_MAX_MB        = '5120'
    LARP_BIG_CARD_COPIES    = '1'
    LARP_RESIDENCY_PRIORITY = '1'
    LARP_DETILE_LUT         = '1'
    LARP_DSP_REAL_FFT       = '1'
    LARP_FILES_FAST_DRIVES  = '1'
    LARP_DEFER_UNUSED_COMPUTE = '1'
}
function With([hashtable[]]$groups) { $h = @{}; foreach ($g in $groups) { foreach ($k in $g.Keys) { $h[$k] = $g[$k] } }; $h }

$Experiments = @{
    # The whole PR #272 stack against the build as it ships.
    'pr272'        = [ordered]@{
        'A-rc'    = @{ Env = @{} }
        'B-pr272' = @{ Env = (With @($Shader, $Rt, $Submit, $Rest)) }
    }
    # One group at a time, to see where a difference comes from.
    'pr272-shader' = [ordered]@{
        'A-rc'     = @{ Env = @{} }
        'B-shader' = @{ Env = (With @($Shader)) }
    }
    'pr272-rt'     = [ordered]@{
        'A-rc'  = @{ Env = @{} }
        'B-rt'  = @{ Env = (With @($Rt)) }
    }
    'pr272-submit' = [ordered]@{
        'A-rc'     = @{ Env = @{} }
        'B-submit' = @{ Env = (With @($Submit)) }
    }
}
if (-not $Experiments.ContainsKey($Experiment)) { throw "unknown experiment '$Experiment'; one of: $($Experiments.Keys -join ', ')" }
$Arms = $Experiments[$Experiment]
# -----------------------------------------------------------------------------------------

$Larp = Join-Path $Play 'bin\larp.exe'
$Data = Join-Path $Play 'data'
$Out = Join-Path $Play "logs\ab\$Tag-$Experiment"
$Snap = Join-Path $Out 'data-snapshot'
New-Item -ItemType Directory -Force $Out | Out-Null

function Get-Game { Get-Process -Name larp -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $Larp } }

function Stop-Game {
    $p = Get-Game
    if ($p) { $p | Stop-Process -Force; $p | ForEach-Object { $_.WaitForExit(15000) | Out-Null } }
}

function Restore-Data {
    Remove-Item -Recurse -Force $Data
    Copy-Item -Recurse $Snap $Data
}

if (Get-Game) { throw "The game is already running from $Larp. Close it first." }
if (-not (Test-Path -PathType Leaf $GameExe)) { throw "game executable not found: $GameExe" }
foreach ($a in $Arms.Values) { if ($a.Exe -and -not (Test-Path (Join-Path $Play $a.Exe))) { throw "missing $($a.Exe)" } }

Copy-Item -Recurse $Data $Snap
$count = { param($d) (Get-ChildItem -Recurse -File $d | Measure-Object -Sum Length) }
$a = & $count $Data; $b = & $count $Snap
if ($a.Count -ne $b.Count -or $a.Sum -ne $b.Sum) { throw "data snapshot does not match ($($a.Count)/$($a.Sum) vs $($b.Count)/$($b.Sum)); nothing was touched" }
$keep = Join-Path $Out 'larp.exe.before-bench'
Copy-Item $Larp $keep
Write-Host "bench $Tag (${Experiment}: $($Arms.Keys -join ' vs ')) : $Pairs pairs, settle $SettleS s, measure $MeasureS s; out $Out"

$pressFile = Join-Path $Out 'press-a.txt'
$press = @('# bench-ab.ps1: past the "press a button" screen, pad A on slot 0')
for ($s = $PressFromS; $s -le $PressUntilS; $s += $PressEveryS) { $press += "${s}s press A 150" }
Set-Content -Encoding ascii -Path $pressFile -Value $press
$BaseEnv['LARP_INPUT_SCRIPT'] = $pressFile

$names = @($Arms.Keys)
$order = @()
for ($i = 0; $i -lt $Pairs; $i++) { if ($i % 2 -eq 0) { $order += $names[0], $names[1] } else { $order += $names[1], $names[0] } }

$results = @()
try {
    $n = 0
    $queue = [System.Collections.Generic.Queue[object]]::new()
    $slot = 0
    foreach ($arm in $order) { $slot++; $queue.Enqueue(@{ arm = $arm; slot = $slot; retry = $false }) }
    while ($queue.Count -gt 0) {
        $job = $queue.Dequeue()
        $arm = $job.arm
        $n++
        $cfg = $Arms[$arm]
        $log = Join-Path $Out ('{0:D2}-{1}.log' -f $n, $arm)
        Restore-Data
        if ($cfg.Exe) { Copy-Item -Force (Join-Path $Play $cfg.Exe) $Larp } else { Copy-Item -Force $keep $Larp }

        $envAll = [ordered]@{}
        foreach ($k in $BaseEnv.Keys) { $envAll[$k] = $BaseEnv[$k] }
        foreach ($k in $cfg.Env.Keys) { $envAll[$k] = $cfg.Env[$k] }
        $lines = @('@echo off', "cd /d `"$Play`"")
        $lines += $envAll.Keys | ForEach-Object { "set `"$_=$($envAll[$_])`"" }
        $lines += "`"$Larp`" run `"$GameExe`" --execute -- -skipToIIS > `"$log`" 2>&1"
        $runCmd = Join-Path $Out ('{0:D2}-{1}.cmd' -f $n, $arm)
        Set-Content -Encoding ascii -Path $runCmd -Value $lines

        Write-Host ("[slot {0}/{1}, run {2}] {3}: starting{4}" -f $job.slot, $order.Count, $n, $arm, $(if ($job.retry) { ' (retry)' } else { '' }))
        $start = Get-Date
        Start-Process -FilePath cmd.exe -ArgumentList '/c', "`"$runCmd`"" -WindowStyle Minimized | Out-Null

        # Wait for gameplay: a meter line with at least 1500 draws a frame (the title's "press a
        # button" screen is passed by the input script).
        $seen = $null; $nudges = 0
        while (-not $seen -and ((Get-Date) - $start).TotalSeconds -lt $BootTimeoutS) {
            Start-Sleep -Seconds 2
            if (Test-Path $log) {
                $hit = Select-String -Path $log -Pattern '(\d+) draws/frame' -AllMatches |
                    Where-Object { [int]$_.Matches[0].Groups[1].Value -ge 1500 } | Select-Object -First 1
                if ($hit) { $seen = Get-Date; break }
            }
            if (((Get-Date) - $start).TotalSeconds -gt 20 -and -not (Get-Game)) { break }
        }
        if (-not $seen) {
            Stop-Game
            if (((Get-Date) - $start).TotalSeconds -lt 40) {
                # Died at launch: a broken setup, not a flaky boot. Retrying would only burn time.
                $tail = if (Test-Path $log) { (Get-Content $log -Tail 5) -join "`n" } else { '(no log)' }
                throw "the game exited right after launch (run $n, $arm); bench stopped. Log tail:`n$tail"
            }
            if (-not $job.retry) {
                Write-Warning "$arm (slot $($job.slot)): no gameplay within $BootTimeoutS s. Retrying once at the end."
                $queue.Enqueue(@{ arm = $arm; slot = $job.slot; retry = $true })
            } else {
                Write-Warning "$arm (slot $($job.slot)): no gameplay on the retry either. Slot dropped."
            }
            continue
        }
        if (($seen - $start).TotalSeconds -lt $PressUntilS + 2) {
            Write-Warning "gameplay at $([int]($seen - $start).TotalSeconds) s, before the scripted presses ended ($PressUntilS s): some may have landed in play"
        }
        Write-Host ("    gameplay after {0:N0} s; settling {1} s, measuring {2} s" -f ($seen - $start).TotalSeconds, $SettleS, $MeasureS)
        $from = $seen.AddSeconds($SettleS)
        $afterPresses = $start.AddSeconds($PressUntilS + 10)
        if ($afterPresses -gt $from) { $from = $afterPresses }
        $wait = ($from - (Get-Date)).TotalSeconds + $MeasureS
        if ($wait -gt 0) { Start-Sleep -Seconds ([int][math]::Ceiling($wait)) }
        $to = Get-Date
        Stop-Game
        $results += [pscustomobject]@{ run = $n; slot = $job.slot; arm = $arm; nudges = $nudges; boot_s = [int]($seen - $start).TotalSeconds; log = $log; from = $from.ToUniversalTime().ToString('o'); to = $to.ToUniversalTime().ToString('o') }
        Start-Sleep -Seconds 5
    }
}
finally {
    Stop-Game
    if (Test-Path $Snap) { Restore-Data }
    Copy-Item -Force $keep $Larp
    $results | ConvertTo-Json | Set-Content -Encoding utf8 (Join-Path $Out 'runs.json')
    Write-Host "data folder and bin\larp.exe restored."
}

$reader = Join-Path $PSScriptRoot 'bench-read.ps1'
if (Test-Path $reader) {
    $summary = & $reader (Join-Path $Out 'runs.json')
    $summary | Out-File -Encoding utf8 (Join-Path $Out 'summary.txt')
    $summary | ForEach-Object { Write-Host $_ }
}
