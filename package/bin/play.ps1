# larp-x3d: prepares the shaders and starts the game with the program in this folder, without the launcher. Started
# by play.cmd, which hands on its arguments:
#
#   play.cmd                  the game as an Xbox Series X, intro skipped
#   play.cmd -SeriesS         as an Xbox Series S (smaller cards)
#   play.cmd -Intro           keeps the game's intro video
#   play.cmd -NoPrecompile    starts at once (the game then makes missing shaders while it runs: stutter)
#
# The game's folder is read from game-dir.txt (configure.cmd writes it; asked here the first time). Switches come
# from switches.txt (NAME=value lines) beside play.cmd; nothing is taken over from the shell. The shader cache, the
# game's saves and settings, and the logs stay in this folder: cache\, data\, logs\.
param([switch]$SeriesS, [switch]$Intro, [switch]$NoPrecompile)
$ErrorActionPreference = 'Stop'
$bin = $PSScriptRoot
$here = Split-Path -Parent $bin
$larp = Join-Path $bin 'larp.exe'

$gameFile = Join-Path $here 'game-dir.txt'
if (-not (Test-Path $gameFile)) {
    Write-Host 'First start: name the game''s folder (configure.cmd can change it later).'
    & (Join-Path $bin 'configure.ps1')
}
$gameDir = (Get-Content $gameFile -TotalCount 1).Trim()
$title = Join-Path $gameDir 'game_scarlett_master.exe'
if (-not (Test-Path $title)) { throw "no game at ${title}: run configure.cmd again" }

# Only these switches: none taken over from the shell this is started in.
Get-ChildItem env:LARP_* | ForEach-Object { Remove-Item "env:$($_.Name)" }
Remove-Item env:VISE_* -ErrorAction SilentlyContinue
$env:LARP_CACHE_DIR = Join-Path $here 'cache'
$env:LARP_DATA_DIR = Join-Path $here 'data'
$env:LARP_LOG_DIR = Join-Path $here 'logs'
$env:LARP_DLSS_PATH = Join-Path $bin 'dlss'
$env:LARP_FSR_PATH = Join-Path $bin 'fsr'
$env:LARP_VERSION = 'x3d-2026.12.13'
# As the launcher runs it: borderless on the primary screen, the NIS sharpener for DLSS, no extra sharpening or
# vibrance, the VISE scripting add-on off.
$env:LARP_DISPLAY_MODE = 'borderless'
$env:LARP_MONITOR = 'primary'
$env:LARP_SHARPEN_MODE = 'nis'
$env:LARP_LUMASHARPEN = '0'
$env:LARP_VIBRANCE = '0'
$env:VISE_DISABLE_BOOTSTRAP = '1'

# switches.txt: NAME=value lines, '#' starts a comment; they win over the lines above.
$switches = Join-Path $here 'switches.txt'
if (Test-Path $switches) {
    foreach ($line in Get-Content $switches) {
        $t = ($line -replace '#.*$', '').Trim()
        if (-not $t) { continue }
        $k, $v = $t -split '=', 2 | ForEach-Object { $_.Trim() }
        if ($null -eq $v -or $k -notmatch '^(LARP|VISE)_[A-Z0-9_]+$') { throw "${switches}: not NAME=value: $line" }
        Set-Item "env:$k" $v
    }
}
New-Item -ItemType Directory -Force $env:LARP_CACHE_DIR, $env:LARP_DATA_DIR, $env:LARP_LOG_DIR | Out-Null
Set-Location $here

# The game's shaders, translated before play with the same switches as the run (the cache is keyed by them).
if (-not $NoPrecompile) {
    $files = foreach ($name in 'shaders.rpf', 'game_scarlett_master.exe', 'XboxBvhBuilder.dll', 'amd_fidelityfx_upscaler_xbox.dll') {
        $f = Join-Path $gameDir $name
        if (Test-Path $f) { "`"$f`"" }
    }
    $plog = Join-Path $env:LARP_LOG_DIR 'precompile.log'
    Write-Host 'Preparing shaders (the first time: many minutes; later: seconds)...'
    $p = Start-Process -FilePath $larp -ArgumentList (@('precompile', '--if-needed', '--progress') + $files) -NoNewWindow -PassThru `
        -RedirectStandardOutput $plog -RedirectStandardError "$plog.err"
    $null = $p.Handle
    while (-not $p.WaitForExit(2000)) {
        $last = Get-Content $plog -Tail 20 -ErrorAction SilentlyContinue | Where-Object { $_ -like 'progress *' } | Select-Object -Last 1
        if ($last -match '^progress (\d+)/(\d+) (\S+) (\S+)') {
            $pct = if ([int]$Matches[2] -gt 0) { [int](100 * [int]$Matches[1] / [int]$Matches[2]) } else { 0 }
            Write-Progress -Activity 'Preparing shaders' -Status "$($Matches[1]) / $($Matches[2]) $($Matches[3]), about $($Matches[4]) s left" -PercentComplete $pct
        }
    }
    Write-Progress -Activity 'Preparing shaders' -Completed
    Get-Content "$plog.err" -ErrorAction SilentlyContinue | Add-Content $plog
    Remove-Item -LiteralPath "$plog.err" -ErrorAction SilentlyContinue
    if ($p.ExitCode -ne 0) { Write-Host "Preparing shaders ended with code $($p.ExitCode) (logs\precompile.log); the game makes what is missing itself." }
}

$log = Join-Path $env:LARP_LOG_DIR ('larp-{0:yyyyMMdd-HHmmss}.log' -f (Get-Date))
$args_ = @('run', "`"$title`"", '--execute', '--console', $(if ($SeriesS) { 'series-s' } else { 'series-x' }), '--')
if (-not $Intro) { $args_ += '-skipToIIS' }
Write-Host "game: $title, as an Xbox Series $(if ($SeriesS) { 'S' } else { 'X' })"
Write-Host "log:  $log"
$p = Start-Process -FilePath $larp -ArgumentList $args_ -NoNewWindow -PassThru -RedirectStandardOutput $log -RedirectStandardError "$log.err"
$null = $p.Handle
try { $p.PriorityClass = 'High' } catch { }
$p.WaitForExit()
Get-Content "$log.err" -ErrorAction SilentlyContinue | Add-Content $log
Remove-Item -LiteralPath "$log.err" -ErrorAction SilentlyContinue
Write-Host "exit $($p.ExitCode)"
exit $p.ExitCode
