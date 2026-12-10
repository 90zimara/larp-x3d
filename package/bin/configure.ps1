# Names the game's folder (the one holding game_scarlett_master.exe) in game-dir.txt, in the package's
# folder, then sets the NVIDIA driver's shader heap for larp (`larp nvprofile`; at the driver's 512 MiB
# default the game is reported to crash with "device removed"). Writing that setting needs administrator
# rights: when larp says so (exit code 2), it is run once more as administrator (one Windows prompt).
# Started by configure.cmd.
#
#   configure.cmd                 asks for the folder (Enter keeps the one game-dir.txt names)
#   configure.cmd -GameDir D:\Games\TheGame
param([string]$GameDir)
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $PSScriptRoot
$file = Join-Path $here 'game-dir.txt'

if (-not $GameDir) {
    $old = if (Test-Path $file) { (Get-Content $file -TotalCount 1).Trim() } else { '' }
    if ($old) { $GameDir = Read-Host "Folder of the game (the one with game_scarlett_master.exe; Enter keeps $old)" }
    else { $GameDir = Read-Host 'Folder of the game (the one with game_scarlett_master.exe)' }
    if (-not $GameDir.Trim()) { $GameDir = $old }
}
$GameDir = $GameDir.Trim().Trim('"')
if (-not (Test-Path (Join-Path $GameDir 'game_scarlett_master.exe'))) {
    throw "no game_scarlett_master.exe in $GameDir"
}
$GameDir = (Resolve-Path $GameDir).Path

$GameDir | Set-Content -Encoding utf8 $file
Write-Host "game folder: $GameDir"
Write-Host 'now start series-x.cmd or series-s.cmd'

# NVIDIA driver profile: the shader heap setting (larp-gpu nvprofile.rs). Exit codes: 0 set, 1 failed,
# 2 needs administrator rights, 3 nothing to set here (no NVIDIA driver).
$larp = Join-Path $PSScriptRoot 'larp.exe'
if (Test-Path $larp) {
    & $larp nvprofile
    $code = $LASTEXITCODE
    if ($code -eq 2) {
        Write-Host 'NVIDIA shader heap: asking Windows for administrator rights once (it is a driver setting)...'
        $declined = $false
        try {
            $p = Start-Process -FilePath $larp -ArgumentList 'nvprofile' -WorkingDirectory $PSScriptRoot -Verb RunAs -Wait -PassThru
            $code = $p.ExitCode
        } catch {
            Write-Host 'NVIDIA shader heap: not set (the administrator prompt was declined). Run configure.cmd again to set it.'
            $declined = $true
        }
        if ($declined) { }
        elseif ($code -eq 0) { Write-Host 'NVIDIA shader heap: set.' }
        elseif ($code -eq 2) { Write-Host 'NVIDIA shader heap: not set (Windows did not give administrator rights; is this account an administrator?). Run configure.cmd again to set it.' }
        else { Write-Host "NVIDIA shader heap: not set (larp nvprofile exit code $code); see the game's log." }
    } elseif ($code -eq 1) {
        Write-Host "NVIDIA shader heap: not set (larp nvprofile exit code 1); see the game's log."
    }
}
