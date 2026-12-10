<#
Paired fixed-spot bench for the play folder. Nobody plays: every run starts from the same save snapshot,
loads where the save loads, and is scored only on a fixed window after the scene has settled. Arms go in
rounds, the first round in order and the next reversed (A B, B A, ... ; with more arms base c1..ck, then
ck..c1 base), so drift (heat, time of day in the title) falls on every arm alike.

  powershell -NoProfile -ExecutionPolicy Bypass -File bench-ab.ps1 -Play <play folder> -GameExe <game exe>
      [-Experiment <name> | -ArmsFile <arms.json>] [-Pairs 3] [-MeasureS 120] [-Scene still|pan]

The play folder is -Play, else $env:LARP_PLAY_DIR, else the current folder (it must hold bin\larp.exe). The
game is -GameExe, else $env:LARP_GAME_EXE, else the `run "<exe>"` argument of the play folder's
run-bench.cmd. Read the result with bench-read.ps1 (run automatically at the end).

Launched as the launcher launches it (launcher\Launcher.cs: Launch, Start, Settings.Arguments,
Settings.Environment_, HeapOnce): `larp.exe run "<exe>" --console series-x --execute -- -skipToIIS` from the
play folder, with only the run's LARP_* variables (none inherited), the launcher's defaults for the player's
rows ($LauncherEnv, as the owner's launcher.ini gives them), process priority high, `larp nvprofile` first,
and the log written as the launcher writes it (line 1: the variables; line 2: the command; then the shader
heap line). Differences, all on purpose: the window is placed borderless on -Monitor by LARP_DISPLAY_MODE and
LARP_MONITOR instead of a posted Alt+Enter; the data folder is a per-run copy (LARP_DATA_DIR) with
frame_rate set to -FrameRate (settings.ini's frame_rate wins over LARP_FRAME_RATE); LARP_LOG_DIR is the
bench's output folder; LARP_CACHE_PRUNE=0 (the cache cleaner would delete another arm's translated shaders); the post-load screen is passed by LARP_INPUT_SCRIPT (no key presses into the
desktop, no focus taken).

Arms: -ArmsFile is a JSON object, arm name -> { "Env": { NAME: value, ... }, "Exe": "path", "Priority": "high",
"Profile": true }, in run order,
the first being the base every other arm is compared with. NAME without LARP_ gets it (as the launcher's
Further switches); a null value removes a variable the bench sets by default. Exe (optional) is copied over
bin\larp.exe for the arm's runs (absolute, or relative to the play folder), so the NVIDIA profile keyed on
that path applies to every arm. Priority (optional): the process class, high (the launcher's priority=high, the
default), above or normal; the log's 5 s "record side ... process class base N" line must say 13, 10 or 8.
Profile (optional, true): a CPU-sampling run (LARP_CPU_SAMPLE=250 for 60 s, crates/larp-gpu/src/cpusample.rs),
its output in <play>\logs\perfil\<tag>\<run>-<arm>\cpu-sample.txt; the sampler starts when the bench makes
start.flag there, at the start of the scored window. A sampling run's fps are not comparable with a plain run's.
Settings (optional): settings.ini values for the arm, written in each run's data copy only. A
picture setting (resolution, upscaler, upscaler_mode, texture_detail, frame_rate) is refused unless the arm is
also "Diagnostic": true, which drops the DLSS render check for it and marks its runs (runs.json, the banco
history) as a diagnosis, never a gain. An arms file may hold a single arm (an unscored look, e.g. LARP_CARD_TIMES).
Hooks (optional, command lines run by cmd /c in the play folder): Antes just before each launch of the arm,
Durante 5 s into the scored window, Despues after the game is stopped; -AlTerminar once in the series' finally.
Antes or Despues ending with a code other than 0 marks the run invalid and stops the series (restoring as
always); Durante's code other than 0 marks the run invalid and the series goes on. Their output is in runs.json.
Without -ArmsFile, -Experiment names one of $Experiments below.

  { "A-base": { "Env": {} },
    "B-spread": { "Env": { "CORES": "spread" } },
    "C-cand": { "Env": { "LARP_QOS": "high" }, "Exe": "cand\\foo\\larp.exe", "Priority": "above" } }

Scenes: still (S1) leaves the pad alone after the presses that pass the post-load screen; pan (S2) holds
the right stick at (PanX, 0) from warm+PanFromS on (1.0: one turn in ~31 s; a scored window of about a whole number of turns keeps the arms on the same views), so the camera turns at a constant speed through the scored
window.

A run counts only if its log shows the window at -Resolution, the DLSS render at -ExpectRender for it, the
settings line with frame_rate=-FrameRate and the priority class asked for; otherwise it is marked invalid in
runs.json and bench-read leaves it out. With -CaptureExe (the larp-tools captura.exe, kept out of this
repository) two pictures of -Monitor are taken at fixed points of the scored window (-CaptureAt) and kept as
JPEG beside the logs.

From uwutaube's PR #272 (public repo); adapted for 1.3: the arms below price PR #272's switches
(all off by default) against the build as it ships, and leave out everything ruled out
(LARP_VRS lowers the shading rate; LARP_RT_FAST_TRACE 3/4 and the shader clamp switches are on
the breaking list). A switch that changes translated shaders (LARP_DXIL_EXACT, LARP_F16_NATIVE,
LARP_MINMAX_NONZERO, LARP_BFE_NATIVE) translates every shader again on its first run: warm the
cache for each arm before a measured series.

Safety: the play folder's data folder is never given to the game: each run gets a fresh copy of a snapshot
taken before the first run, and at the end the data folder is checked file by file against that snapshot
(and put back from it if anything differs). The game is stopped by its exact path only, never by image name
(larp.exe is also the name of the offline translate harness).
#>
param(
    [string]$Experiment = 'pr272',
    [string]$ArmsFile = '',
    [string]$Play = '',
    [string]$GameExe = '',
    [int]$Pairs = 3,         # rounds: each arm once a round
    [int]$SettleS = 30,      # after gameplay is first seen
    [int]$MeasureS = 120,    # the scored window
    [int]$BootTimeoutS = 240,
    [ValidateSet('still', 'pan')][string]$Scene = 'still',
    [double]$PanX = 1.0,     # right stick x held through the scored window (pan): 1.0 turns once in ~31 s (calibrated 2026-12-10)
    [int]$PanFromS = 0,      # seconds after the pipelines' hold (warm+); 0: 4 s after the last press
    [int]$FrameRate = 300,   # written as frame_rate in the run's settings.ini
    [string]$Resolution = '3840x2160',
    [string]$Upscaler = 'dlss',
    [string]$UpscalerMode = 'quality',
    [string]$ExpectRender = '2560x1440',
    [string]$Monitor = '\\.\DISPLAY2',
    [ValidateSet('high', 'above', 'normal')][string]$Priority = 'high',
    [string]$ConsoleKind = 'series-x',
    [switch]$SubmitTimes,    # LARP_SUBMIT_TIMES=1 (the submit-zone lines; not in the launcher's runs)
    [string]$CaptureExe = '',
    [double[]]$CaptureAt = @(),   # fractions of the scored window; default still 0.25 0.75, pan 0.25, +8 s, 0.95
    [string]$OutRoot = '',
    [string]$AlTerminar = '', # command line run in the series' finally, always (after the game is stopped)
    # Past the title's "press a button" screen: pad A (Cross) through LARP_INPUT_SCRIPT, every
    # PressEveryS from PressFromS to PressUntilS after the title gets its input back (the script's
    # warm+<s> steps: after "pipelines: every queued one is made, the title gets its input"; the
    # hold took 4 s with a warm driver cache and 90 s with a cold one, so seconds from the process
    # start miss the screen). The script is merged into pad slot 0 whether or not the window has
    # focus (keyboard input needs focus, so a SendKeys nudge fails when nobody is at the PC).
    # Scoring starts after the last press. Probed 2026-12-09: gameplay follows ~25 s after the
    # press. Presses must end before gameplay: in-game A acts (a 120 s window let them land in play
    # and the scene swung 2.4k-10k draws within runs).
    [int]$PressFromS = 1,
    [int]$PressUntilS = 15,
    [int]$PressEveryS = 2,
    [switch]$Warmup,         # one unscored run per arm first (gameplay + 30 s): warms the caches
    [string]$Tag = (Get-Date -Format 'yyyy-MM-dd_HH-mm')
)
$ErrorActionPreference = 'Stop'
$Inv = [System.Globalization.CultureInfo]::InvariantCulture

if (-not $Play) { $Play = if ($env:LARP_PLAY_DIR) { $env:LARP_PLAY_DIR } else { (Get-Location).Path } }
$Play = (Resolve-Path $Play).Path.TrimEnd('\')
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
# The launcher's variables for the owner's launcher.ini (2026-12-10 log, line 1): the rows that set a
# variable, at the values chosen there. The folders and the bench's own variables are added below.
$LauncherEnv = [ordered]@{
    LARP_LUMASHARPEN       = '0'
    LARP_MFG_UNLOCKER      = '0'
    LARP_NO_DOF            = '1'
    LARP_NO_VIGNETTE       = '1'
    LARP_PROMPTS           = 'keys'
    LARP_SHARPEN_MODE      = 'nis'
    LARP_VERSION           = '1.3.0'
    LARP_VIBRANCE          = '0'
    VISE_DISABLE_BOOTSTRAP = '1'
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

$PrioBases = @{ high = 13; above = 10; normal = 8 }
$PrioFlags = @{ high = '/HIGH'; above = '/ABOVENORMAL'; normal = '/NORMAL' }
$Experiments = @{
    # Two identical arms: the bench's own noise.
    'aa'           = [ordered]@{
        'A1-base' = @{ Env = @{} }
        'A2-base' = @{ Env = @{} }
    }
    # The process class: the launcher's high against above and normal.
    'priority'     = [ordered]@{
        'A-high'   = @{ Env = @{}; Priority = 'high' }
        'B-above'  = @{ Env = @{}; Priority = 'above' }
        'C-normal' = @{ Env = @{}; Priority = 'normal' }
    }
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

function Read-ArmsFile([string]$path) {
    $j = Get-Content -Raw -Encoding utf8 $path | ConvertFrom-Json
    $arms = [ordered]@{}
    foreach ($p in $j.PSObject.Properties) {
        $env = [ordered]@{}
        if ($p.Value.Env) {
            foreach ($e in $p.Value.Env.PSObject.Properties) {
                $name = $e.Name.Trim().ToUpperInvariant()
                if (-not $name.StartsWith('LARP_') -and -not $name.StartsWith('VISE_')) { $name = 'LARP_' + $name }
                $env[$name] = if ($null -eq $e.Value) { $null } else { [string]$e.Value }
            }
        }
        $arm = @{ Env = $env }
        if ($p.Value.Exe) { $arm.Exe = [string]$p.Value.Exe }
        if ($p.Value.Priority) { $arm.Priority = ([string]$p.Value.Priority).ToLowerInvariant() }
        if ($p.Value.Profile) { $arm.Profile = $true }
        if ($p.Value.Diagnostic) { $arm.Diagnostic = $true }
        foreach ($h in @('Antes', 'Durante', 'Despues')) { if ($p.Value.$h) { $arm[$h] = [string]$p.Value.$h } }
        if ($p.Value.Settings) {
            $set = [ordered]@{}
            foreach ($e in $p.Value.Settings.PSObject.Properties) { $set[$e.Name.Trim()] = [string]$e.Value }
            $arm.Settings = $set
        }
        $arms[$p.Name] = $arm
    }
    if ($arms.Count -lt 1) { throw "arms file ${path}: no arms" }
    $arms
}
if ($ArmsFile) {
    $Arms = Read-ArmsFile $ArmsFile
    $Experiment = [IO.Path]::GetFileNameWithoutExtension($ArmsFile)
} else {
    if (-not $Experiments.ContainsKey($Experiment)) { throw "unknown experiment '$Experiment'; one of: $($Experiments.Keys -join ', ')" }
    $Arms = $Experiments[$Experiment]
}
foreach ($a in $Arms.Keys) {
    if ($Arms[$a].Settings -and -not $Arms[$a].Diagnostic) {
        foreach ($k in $Arms[$a].Settings.Keys) {
            if (@('resolution', 'upscaler', 'upscaler_mode', 'texture_detail', 'frame_rate') -contains $k) { throw "arm ${a}: Settings changes $k, which only a Diagnostic arm may do" }
        }
    }
    $pr = if ($Arms[$a].Priority) { $Arms[$a].Priority } else { $Priority }
    if (-not $PrioBases.ContainsKey($pr)) { throw "arm ${a}: Priority '$pr' is not high, above or normal" }
}
# -----------------------------------------------------------------------------------------

$Larp = Join-Path $Play 'bin\larp.exe'
$Data = Join-Path $Play 'data'
if (-not $OutRoot) { $OutRoot = Join-Path $Play 'logs\ab' }
$Out = Join-Path $OutRoot "$Tag-$Experiment-$Scene"
$Snap = Join-Path $Out 'data-snapshot'
$BenchData = Join-Path $Out 'data-bench'
$RunData = Join-Path $Out 'data-run'
New-Item -ItemType Directory -Force $Out | Out-Null
$CapDir = Join-Path $Out 'captures'

function Stop-AfterHook($cfg, [ref]$hooks) {
    $hk = Invoke-Hook 'Despues' $cfg.Despues
    if ($hk) { $hooks.Value += $hk; return $hk.code }
    0
}

function Get-Game { Get-Process -Name larp -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $Larp } }

function Stop-Game {
    $p = Get-Game
    if ($p) { $p | Stop-Process -Force; $p | ForEach-Object { $_.WaitForExit(15000) | Out-Null } }
}

function Get-Hashes([string]$dir) {
    $h = @{}
    if (Test-Path $dir) {
        foreach ($f in Get-ChildItem -Recurse -File $dir) { $h[$f.FullName.Substring($dir.Length)] = (Get-FileHash -Algorithm SHA256 $f.FullName).Hash }
    }
    $h
}
function Compare-Hashes($a, $b) {
    $diff = @()
    foreach ($k in $a.Keys) { if (-not $b.ContainsKey($k)) { $diff += "missing $k" } elseif ($a[$k] -ne $b[$k]) { $diff += "changed $k" } }
    foreach ($k in $b.Keys) { if (-not $a.ContainsKey($k)) { $diff += "added $k" } }
    $diff
}

function Wait-Until([datetime]$when) {
    $s = ($when - (Get-Date)).TotalSeconds
    if ($s -gt 0) { Start-Sleep -Milliseconds ([int][math]::Ceiling($s * 1000)) }
}

# What the log says against what the run asked for: the reasons it does not count (none: valid).
function Test-RunLog([string]$log, [int]$PrioBase, [bool]$Diagnostic) {
    $why = @()
    if (-not (Test-Path $log)) { return @('no log') }
    $txt = [regex]::Replace([IO.File]::ReadAllText($log), '\x1b\[[0-9;]*m', '')
    if ($txt -notmatch "the window $Resolution\b") { $why += "no 'the window $Resolution'" }
    if (-not $Diagnostic -and $txt -notmatch "DLSS render $ExpectRender for $Resolution") { $why += "no 'DLSS render $ExpectRender for $Resolution'" }
    if ($txt -notmatch "(?m)^settings\s+\S+settings\.ini: .*\bframe_rate=$FrameRate\b") { $why += "settings line without frame_rate=$FrameRate" }
    if ($txt -notmatch "process class base $PrioBase\b") { $why += "no 'process class base $PrioBase'" }
    $why
}

function Invoke-Hook([string]$what, [string]$cmd) {
    if (-not $cmd) { return $null }
    $ErrorActionPreference = 'Continue'
    Push-Location $Play
    $said = ((& cmd.exe /d /c $cmd 2>&1 | ForEach-Object { "$_" }) -join ' | ').Trim()
    $code = $LASTEXITCODE
    Pop-Location
    $ErrorActionPreference = 'Stop'
    Write-Host "    hook ${what} (code $code): $said"
    [pscustomobject]@{ hook = $what; command = $cmd; code = $code; said = $said }
}

function Save-Capture([string]$file, $game) {
    if (-not $CaptureExe) { return $null }
    $r = [ordered]@{ file = $file; how = 'screen'; luma = $null; said = '' }
    $ErrorActionPreference = 'Continue'
    $said = (& $CaptureExe --screen $Monitor $file 1920 2>&1 | Out-String).Trim()
    if ($said -match 'luma=([\d.,]+)') { $r.luma = [double]::Parse($Matches[1].Replace(',', '.'), $Inv) }
    if (($null -eq $r.luma -or $r.luma -lt 3) -and $game) {
        # A black or failed screen copy: the window's own picture instead.
        $said2 = (& $CaptureExe --window $game.Id $file 1920 2>&1 | Out-String).Trim()
        $r.how = 'window'; $said = "$said | $said2"
        if ($said2 -match 'luma=([\d.,]+)') { $r.luma = [double]::Parse($Matches[1].Replace(',', '.'), $Inv) }
    }
    $ErrorActionPreference = 'Stop'
    $r.said = $said
    [pscustomobject]$r
}

if (Get-Game) { throw "The game is already running from $Larp. Close it first." }
if (-not (Test-Path -PathType Leaf $GameExe)) { throw "game executable not found: $GameExe" }
function Resolve-Exe([string]$exe) { if ([IO.Path]::IsPathRooted($exe)) { $exe } else { Join-Path $Play $exe } }
foreach ($a in $Arms.Values) { if ($a.Exe -and -not (Test-Path (Resolve-Exe $a.Exe))) { throw "missing $($a.Exe)" } }
if ($CaptureExe -and -not (Test-Path -PathType Leaf $CaptureExe)) { throw "capture tool not found: $CaptureExe" }
if ($CaptureExe) { New-Item -ItemType Directory -Force $CapDir | Out-Null }
if (-not $CaptureAt.Count) {
    # Pan: two pictures a quarter turn apart (not a whole turn: they would look alike) and one near the end,
    # so the pictures show the camera still turning.
    $CaptureAt = if ($Scene -eq 'pan') { @(0.25, [Math]::Min(0.9, 0.25 + 8.0 / $MeasureS), 0.95) } else { @(0.25, 0.75) }
}

# The data folder: a snapshot (the check at the end), and the bench's copy with the cap raised.
Copy-Item -Recurse $Data $Snap
$DataHashes = Get-Hashes $Data
$diff = Compare-Hashes $DataHashes (Get-Hashes $Snap)
if ($diff.Count) { throw "data snapshot does not match ($($diff -join '; ')); nothing was touched" }
Copy-Item -Recurse $Snap $BenchData
$ini = Join-Path $BenchData '7952987A\settings.ini'
if (-not (Test-Path $ini)) { throw "no settings.ini in the data folder: $ini" }
$iniLines = @(Get-Content -Encoding utf8 $ini)
foreach ($want in @(@('resolution', $Resolution), @('upscaler', $Upscaler), @('upscaler_mode', $UpscalerMode))) {
    $line = $iniLines | Where-Object { $_ -match "^\s*$($want[0])\s*=" } | Select-Object -First 1
    $have = if ($line) { ($line -split '=', 2)[1].Trim() } else { '(unset)' }
    if ($have -ne $want[1]) { throw "settings.ini has $($want[0]) = $have, the bench expects $($want[1]); not changed by the bench (picture settings stay the player's)" }
}
$hasRate = $false
$iniLines = @($iniLines | ForEach-Object { if ($_ -match '^\s*frame_rate\s*=') { $hasRate = $true; "frame_rate = $FrameRate" } else { $_ } })
if (-not $hasRate) { $iniLines += "frame_rate = $FrameRate" }
[IO.File]::WriteAllLines($ini, [string[]]$iniLines, (New-Object System.Text.UTF8Encoding($false)))

$keep = Join-Path $Out 'larp.exe.before-bench'
Copy-Item $Larp $keep

$pressFile = Join-Path $Out 'input.txt'
$press = @("# bench-ab.ps1: past the `"press a button`" screen, pad A on slot 0; scene $Scene")
for ($s = $PressFromS; $s -le $PressUntilS; $s += $PressEveryS) { $press += "warm+${s}s press A 150" }
if ($Scene -eq 'pan') {
    if ($PanFromS -le 0) { $PanFromS = $PressUntilS + 4 }
    $press += "warm+${PanFromS}s stick r $($PanX.ToString($Inv)) 0"
}
Set-Content -Encoding ascii -Path $pressFile -Value $press

# Every arm: the launcher's folders and rows, then the bench's own.
$BaseEnv = [ordered]@{
    LARP_CACHE_DIR = "$Play\cache"
    LARP_DATA_DIR  = $RunData
    LARP_LOG_DIR   = $Out
    LARP_CACHE_PRUNE = '0'
}
if (Test-Path (Join-Path $Play 'bin\dlss')) { $BaseEnv['LARP_DLSS_PATH'] = "$Play\bin\dlss" }
if (Test-Path (Join-Path $Play 'bin\fsr')) { $BaseEnv['LARP_FSR_PATH'] = "$Play\bin\fsr" }
foreach ($k in $LauncherEnv.Keys) { $BaseEnv[$k] = $LauncherEnv[$k] }
$BaseEnv['LARP_DISPLAY_MODE'] = 'borderless'
$BaseEnv['LARP_MONITOR'] = $Monitor
$BaseEnv['LARP_FRAME_RATE'] = "$FrameRate"
$BaseEnv['LARP_INPUT_SCRIPT'] = $pressFile
if ($SubmitTimes) { $BaseEnv['LARP_SUBMIT_TIMES'] = '1' }

$Arguments = "run `"$GameExe`" --console $ConsoleKind --execute -- -skipToIIS"
$names = @($Arms.Keys)
$order = @()
for ($i = 0; $i -lt $Pairs; $i++) { if ($i % 2 -eq 0) { $order += $names } else { $order += $names[($names.Count - 1)..0] } }
Write-Host "bench $Tag (${Experiment}, scene ${Scene}: $($names -join ' vs ')) : $Pairs rounds ($($order.Count) runs), settle $SettleS s, measure $MeasureS s, cap $FrameRate; out $Out"

$results = @()
try {
    $n = 0
    $queue = [System.Collections.Generic.Queue[object]]::new()
    $slot = 0
    if ($Warmup) { foreach ($arm in $names) { $queue.Enqueue(@{ arm = $arm; slot = 0; retry = $true; warmup = $true }) } }
    foreach ($arm in $order) { $slot++; $queue.Enqueue(@{ arm = $arm; slot = $slot; retry = $false; warmup = $false }) }
    while ($queue.Count -gt 0) {
        $job = $queue.Dequeue()
        $arm = $job.arm
        $n++
        $cfg = $Arms[$arm]
        $log = Join-Path $Out ('{0:D2}-{1}.log' -f $n, $arm)
        if (Test-Path $RunData) { Remove-Item -Recurse -Force $RunData }
        Copy-Item -Recurse $BenchData $RunData
        if ($cfg.Settings) {
            # The arm's own settings.ini values, in this run's copy only.
            $rini = Join-Path $RunData '7952987A\settings.ini'
            $rl = @(Get-Content -Encoding utf8 $rini)
            foreach ($k in $cfg.Settings.Keys) {
                $hit = $false
                $rl = @($rl | ForEach-Object { if ($_ -match "^\s*$([regex]::Escape($k))\s*=") { $hit = $true; "$k = $($cfg.Settings[$k])" } else { $_ } })
                if (-not $hit) { $rl += "$k = $($cfg.Settings[$k])" }
            }
            [IO.File]::WriteAllLines($rini, [string[]]$rl, (New-Object System.Text.UTF8Encoding($false)))
        }
        if ($cfg.Exe) { Copy-Item -Force (Resolve-Exe $cfg.Exe) $Larp } else { Copy-Item -Force $keep $Larp }

        $envAll = [ordered]@{}
        foreach ($k in $BaseEnv.Keys) { $envAll[$k] = $BaseEnv[$k] }
        foreach ($k in $cfg.Env.Keys) { if ($null -eq $cfg.Env[$k]) { $envAll.Remove($k) } else { $envAll[$k] = $cfg.Env[$k] } }
        $prio = if ($cfg.Priority) { $cfg.Priority } else { $Priority }
        $profDir = $null; $flag = $null
        if ($cfg.Profile) {
            $profDir = Join-Path $Play ('logs\perfil\{0}-{1}-{2}\{3:D2}-{4}' -f $Tag, $Experiment, $Scene, $n, $arm)
            New-Item -ItemType Directory -Force $profDir | Out-Null
            $flag = Join-Path $profDir 'start.flag'
            if (Test-Path $flag) { Remove-Item -Force $flag }
            $envAll['LARP_CPU_SAMPLE'] = '250'
            $envAll['LARP_CPU_SAMPLE_SECONDS'] = '60'
            $envAll['LARP_CPU_SAMPLE_OUT'] = Join-Path $profDir 'cpu-sample.txt'
            $envAll['LARP_CPU_SAMPLE_START'] = $flag
            # cpu-report needs the sampled build's .pdb: name the exe it came from (cand\<build>\larp.exe beside its larp.pdb).
            $src = if ($cfg.Exe) { Resolve-Exe $cfg.Exe } else { "$Larp (as before the bench; no .pdb beside it unless copied)" }
            Set-Content -Encoding utf8 -Path (Join-Path $profDir 'exe.txt') -Value $src
        }

        # The launcher's shader heap step, then its log head (line 1: the variables, sorted).
        $ErrorActionPreference = 'Continue'   # (larp writes its log lines to stderr)
        $nvSaid = ((& $Larp nvprofile 2>&1 | ForEach-Object { [regex]::Replace("$_", '\x1b\[[0-9;]*m', '') } | Where-Object { $_ -match 'NVIDIA driver profile' }) -join ' ').Trim()
        $nvCode = $LASTEXITCODE
        $ErrorActionPreference = 'Stop'
        $heap = if ($nvCode -eq 0) { 'set' } elseif ($nvCode -eq 3) { 'nothing to do here' } else { 'NOT set' }
        $parts = [string[]]($envAll.Keys | ForEach-Object { "$_=$($envAll[$_])" })
        [Array]::Sort($parts, [StringComparer]::Ordinal)
        $head = @(
            ("# bench-ab $Tag $Experiment/$arm scene=$Scene priority=$prio; display=$Monitor borderless; " + ($parts -join ' ')),
            "> larp.exe $Arguments",
            "# NVIDIA shader heap: larp nvprofile code $nvCode; $heap ($nvSaid)"
        )
        [IO.File]::WriteAllLines($log, [string[]]$head, (New-Object System.Text.UTF8Encoding($false)))

        $lines = @('@echo off', "cd /d `"$Play`"")
        # Only the run's LARP_* variables, none inherited (as the launcher's Start).
        $lines += 'for /f "delims==" %%v in (''set LARP_ 2^>nul'') do set "%%v="'
        $lines += $envAll.Keys | ForEach-Object { "set `"$_=$($envAll[$_])`"" }
        $lines += "start `"`" /b /wait $($PrioFlags[$prio]) `"$Larp`" $Arguments >> `"$log`" 2>&1"
        $runCmd = Join-Path $Out ('{0:D2}-{1}.cmd' -f $n, $arm)
        Set-Content -Encoding ascii -Path $runCmd -Value $lines

        $hooks = @()
        $hk = Invoke-Hook 'Antes' $cfg.Antes
        if ($hk) {
            $hooks += $hk
            if ($hk.code -ne 0) {
                $results += [pscustomobject]@{ run = $n; slot = $job.slot; arm = $arm; log = $log; valid = $false; invalid = "hook Antes code $($hk.code)"; hooks = @($hooks) }
                throw "hook Antes of $arm ended with code $($hk.code): $($hk.said); series stopped"
            }
        }
        Write-Host ("[slot {0}/{1}, run {2}] {3}: starting{4}" -f $job.slot, $order.Count, $n, $arm, $(if ($job.retry) { ' (retry)' } else { '' }))
        $start = Get-Date
        Start-Process -FilePath cmd.exe -ArgumentList '/d', '/c', "`"$runCmd`"" -WindowStyle Minimized | Out-Null

        # Wait for gameplay: a meter line with at least 1500 draws a frame (the title's "press a
        # button" screen is passed by the input script).
        $seen = $null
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
            if ((Stop-AfterHook $cfg ([ref]$hooks)) -ne 0) { throw "hook Despues of $arm failed; series stopped" }
            if (((Get-Date) - $start).TotalSeconds -lt 40) {
                # Died at launch: a broken setup, not a flaky boot. Retrying would only burn time.
                $tail = if (Test-Path $log) { (Get-Content $log -Tail 5) -join "`n" } else { '(no log)' }
                throw "the game exited right after launch (run $n, $arm); bench stopped. Log tail:`n$tail"
            }
            if ($job.warmup) {
                Write-Warning "$arm (warm-up): no gameplay within $BootTimeoutS s."
            } elseif (-not $job.retry) {
                Write-Warning "$arm (slot $($job.slot)): no gameplay within $BootTimeoutS s. Retrying once at the end."
                $queue.Enqueue(@{ arm = $arm; slot = $job.slot; retry = $true; warmup = $false })
            } else {
                Write-Warning "$arm (slot $($job.slot)): no gameplay on the retry either. Slot dropped."
            }
            continue
        }
        if ($job.warmup) {
            Write-Host ("    warm-up: gameplay after {0:N0} s; 30 s more, not scored" -f ($seen - $start).TotalSeconds)
            Start-Sleep -Seconds 30
            Stop-Game
            if ((Stop-AfterHook $cfg ([ref]$hooks)) -ne 0) { throw "hook Despues of $arm failed; series stopped" }
            Start-Sleep -Seconds 5
            continue
        }
        # When the title got its input back (the script's warm+ clock), from the log's UTC stamp.
        $warm = $start
        $wl = Select-String -Path $log -Pattern '^(?:\x1b\[\d+m)?(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d+)Z.*every queued one is made, the title gets its input' | Select-Object -First 1
        if ($wl) { $warm = [datetime]::Parse($wl.Matches[0].Groups[1].Value, $Inv, [System.Globalization.DateTimeStyles]::AssumeUniversal).ToLocalTime() }
        else { Write-Warning "    no 'every queued one is made' line: the presses' clock is unknown (taken as the start)" }
        if (($seen - $warm).TotalSeconds -lt $PressUntilS + 2) {
            Write-Warning "gameplay $([int]($seen - $warm).TotalSeconds) s after the hold, before the scripted presses ended (warm+$PressUntilS s): some may have landed in play"
        }
        Write-Host ("    hold over after {0:N0} s, gameplay after {1:N0} s; settling {2} s, measuring {3} s" -f ($warm - $start).TotalSeconds, ($seen - $start).TotalSeconds, $SettleS, $MeasureS)
        $from = $seen.AddSeconds($SettleS)
        $afterPresses = $warm.AddSeconds($PressUntilS + 10)
        if ($afterPresses -gt $from) { $from = $afterPresses }
        if ($Scene -eq 'pan' -and $warm.AddSeconds($PanFromS + 5) -gt $from) { $from = $warm.AddSeconds($PanFromS + 5) }
        if ($flag) {
            Wait-Until $from
            Set-Content -Encoding ascii -Path $flag -Value (Get-Date).ToUniversalTime().ToString('o')
            Write-Host "    CPU sampling started ($profDir)"
        }
        $durante = $null
        if ($cfg.Durante) {
            Wait-Until $from.AddSeconds(5)
            $durante = Invoke-Hook 'Durante' $cfg.Durante
            $hooks += $durante
        }
        $caps = @()
        $k = 0
        foreach ($at in ($CaptureAt | Sort-Object)) {
            $k++
            Wait-Until $from.AddSeconds($MeasureS * $at)
            $g = Get-Game
            if (-not $g) { break }
            $c = Save-Capture (Join-Path $CapDir ('{0:D2}-{1}-{2}.jpg' -f $n, $arm, $k)) $g
            if ($c) { $caps += $c; Write-Host ("    capture {0}: {1} luma {2}" -f $k, $c.how, $c.luma) }
        }
        Wait-Until $from.AddSeconds($MeasureS)
        $to = Get-Date
        $alive = [bool](Get-Game)
        Stop-Game
        $despuesCode = Stop-AfterHook $cfg ([ref]$hooks)
        Start-Sleep -Seconds 2   # the log's last lines
        $why = @(Test-RunLog $log $PrioBases[$prio] ([bool]($cfg.Diagnostic -and $cfg.Settings)))
        $render = ''
        $rm = Select-String -Path $log -Pattern 'DLSS render (\d+x\d+) for' | Select-Object -Last 1
        if ($rm) { $render = $rm.Matches[0].Groups[1].Value }
        if (-not $alive) { $why += 'the game ended before the window closed' }
        # The game's window lost the focus between the launch and the end of the window (someone clicked
        # elsewhere): the title runs slower then. Not scored; retried once at the end. Never taken back by force.
        $lost = @(Select-String -Path $log -Pattern '^(?:\x1b\[\d+m)?(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d)(?:\.\d+)?Z.*input: focus lost' |
            Where-Object { [datetime]::Parse($_.Matches[0].Groups[1].Value, $Inv, [System.Globalization.DateTimeStyles]::AssumeUniversal).ToUniversalTime() -le $to.ToUniversalTime() })
        if ($lost.Count) { $why += "focus lost ($($lost.Count)x, first at $($lost[0].Matches[0].Groups[1].Value)Z)" }
        if ($durante -and $durante.code -ne 0) { $why += "hook Durante code $($durante.code): $($durante.said)" }
        if ($despuesCode -ne 0) { $why += "hook Despues code $despuesCode" }
        if ($CaptureExe -and @($caps | Where-Object { $null -ne $_.luma -and $_.luma -ge 3 }).Count -lt $CaptureAt.Count) { Write-Warning "    run ${n}: some captures are missing or black" }
        if ($why.Count) { Write-Warning ("    run {0} INVALID: {1}" -f $n, ($why -join '; ')) }
        $results += [pscustomobject]@{
            run = $n; slot = $job.slot; round = [int][Math]::Floor(($job.slot - 1) / $names.Count); arms = $names.Count; arm = $arm
            boot_s = [int]($seen - $start).TotalSeconds; hold_s = [int]($warm - $start).TotalSeconds; log = $log
            from = $from.ToUniversalTime().ToString('o'); to = $to.ToUniversalTime().ToString('o')
            scene = $Scene; cap = $FrameRate; priority = $prio; render = $render; diagnostic = [bool]$cfg.Diagnostic
            settings = $(if ($cfg.Settings) { ($cfg.Settings.Keys | ForEach-Object { "$_=$($cfg.Settings[$_])" }) -join ' ' } else { '' }); exe = $(if ($cfg.Exe) { Resolve-Exe $cfg.Exe } else { '' }); profile = $profDir; valid = ($why.Count -eq 0); invalid = ($why -join '; '); focus_lost = [bool]$lost.Count; retry = [bool]$job.retry; captures = @($caps); hooks = @($hooks)
        }
        if ($despuesCode -ne 0) { throw "hook Despues of $arm ended with code $despuesCode; series stopped" }
        if ($lost.Count) {
            if (-not $job.retry) {
                Write-Warning "$arm (slot $($job.slot)): the window lost the focus; retrying once at the end."
                $queue.Enqueue(@{ arm = $arm; slot = $job.slot; retry = $true; warmup = $false })
            } else { Write-Warning "$arm (slot $($job.slot)): the window lost the focus on the retry too. Slot dropped." }
        }
        Start-Sleep -Seconds 5
    }
}
finally {
    Stop-Game
    if ($AlTerminar) { $hk = Invoke-Hook 'AlTerminar' $AlTerminar; if ($hk.code -ne 0) { Write-Warning "the series' AlTerminar ended with code $($hk.code): $($hk.said)" } }
    Copy-Item -Force $keep $Larp
    if (Test-Path $RunData) { Remove-Item -Recurse -Force $RunData -ErrorAction SilentlyContinue }
    $diff = @(Compare-Hashes $DataHashes (Get-Hashes $Data))
    if ($diff.Count) {
        Write-Warning "the play folder's data changed during the bench ($($diff -join '; ')); put back from the snapshot"
        Remove-Item -Recurse -Force $Data
        Copy-Item -Recurse $Snap $Data
    }
    ConvertTo-Json -Depth 5 -InputObject @($results) | Set-Content -Encoding utf8 (Join-Path $Out 'runs.json')
    Write-Host "data folder checked against the snapshot, bin\larp.exe restored."
}

$reader = Join-Path $PSScriptRoot 'bench-read.ps1'
if (Test-Path $reader) {
    $summary = & $reader (Join-Path $Out 'runs.json')
    $summary | Out-File -Encoding utf8 (Join-Path $Out 'summary.txt')
    $summary | ForEach-Object { Write-Host $_ }
}
