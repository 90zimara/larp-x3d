<#
The release build for the owner's machine only (Ryzen 7 7800X3D: Zen 4, AVX2, AVX-512, BMI2). The exe it makes
runs on no other CPU family and is not the project's portable build. -Cpu x86-64-v3 makes the generic build of the
public release instead: any CPU with AVX2 (x86-64-v3: AVX2, FMA, BMI1/2, F16C, LZCNT, MOVBE; /arch:AVX2 for C and
C++), with the same LTO and the same PGO profile (a profile is matched by function, not by CPU).

  powershell -NoProfile -ExecutionPolicy Bypass -File scripts\build-x3d.ps1 [-Variant cpu|fat|pgo-gen|pgo] [-Profdata <file>]
      [-TargetDir <dir>] [-Cpu znver4|x86-64-v3]

Variants (each adds to the previous one):
  cpu      -Ctarget-cpu=znver4 for Rust; /arch:AVX512 for the C and C++ that cc builds (D3D12MA, libdeflate).
  fat      cpu + lto = "fat" + codegen-units = 1.
  pgo-gen  fat + -Cprofile-generate: an instrumented exe that writes .profraw files to $env:LARP_PGO_RAW_DIR
           (or LLVM_PROFILE_FILE) at exit or when asked from outside (see below).
  pgo      fat + -Cprofile-use=<-Profdata, else $env:LARP_PGO_PROFDATA>, the merged profile of pgo-gen runs.
Profiles are made from the game and never live in the repository nor a worktree: they are named by path only.
The exe is <target dir>\release\larp.exe, with its .pdb (debug = "line-tables-only"). Cargo.toml's release
profile is left as it is (thin LTO, any target CPU): everything here is set by environment for this build only.

Training (the owner's, 10-Dec-2026; one unscored run of S1 and one of S2 with the pgo-gen exe):
  1. build-x3d.ps1 -Variant pgo-gen -RawDir E:\GTA\larp-tools\pgo\raw ; copy the exe and .pdb to
     larp-dev\cand\b3-gen\ ; delete the .profraw the build scripts left in the raw folder.
  2. LLVM_PROFILE_FILE=E:\GTA\larp-tools\pgo\raw\larp-%p.profraw (no %m: see pgo-dump.ps1) in the environment
     the bench is started from; arms file with "Exe": "cand\\b3-gen\\larp.exe" and "Durante" running
     pgo-dump.ps1 -Exe <play>\bin\larp.exe -Pdb <cand>\b3-gen\larp.pdb -Once -DelayS <window - 20>.
  3. llvm-profdata merge (rustup component llvm-tools of the pinned toolchain) of the non-empty .profraw
     -> E:\GTA\larp-tools\pgo\larp-s1s2.profdata.
A profile goes stale as the code changes (functions whose hash changed get no profile, the rest keep it):
train again after code that matters is merged.
#>
param(
    [ValidateSet('cpu', 'fat', 'pgo-gen', 'pgo')][string]$Variant = 'pgo',
    # The owner's merged profile lives outside the repository (larp-tools\pgo); $env:LARP_PGO_PROFDATA names another.
    [string]$Profdata = $(if ($env:LARP_PGO_PROFDATA) { $env:LARP_PGO_PROFDATA } else { 'E:\GTA\larp-tools\pgo\larp-s1s2.profdata' }),
    [string]$RawDir = $env:LARP_PGO_RAW_DIR,
    [string]$TargetDir = '',
    [ValidateSet('znver4', 'x86-64-v3')][string]$Cpu = 'znver4'
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent

$rust = @("-Ctarget-cpu=$Cpu")
# MSVC: /arch:AVX512 = AVX-512 F/CD/BW/DQ/VL, all in Zen 4; /arch:AVX2 for x86-64-v3. CFLAGS keeps
# .cargo\config.toml's /std:c11 (an environment value replaces the [env] one).
$arch = if ($Cpu -eq 'znver4') { '/arch:AVX512' } else { '/arch:AVX2' }
$env:CFLAGS_x86_64_pc_windows_msvc = "/std:c11 $arch"
$env:CXXFLAGS_x86_64_pc_windows_msvc = $arch
if ($Variant -ne 'cpu') {
    $env:CARGO_PROFILE_RELEASE_LTO = 'fat'
    $env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '1'
}
if ($Variant -eq 'pgo-gen') {
    if (-not $RawDir) { throw 'pgo-gen: -RawDir or $env:LARP_PGO_RAW_DIR (a folder outside the repository)' }
    # The runtime writes only at exit, and a run stopped by force never gets there (LLVM's continuous mode
    # leaves a truncated file on Windows): __llvm_profile_write_file is kept in the exe so that a helper can
    # call it from outside while the game runs (larp-tools\pgo\pgo-dump.ps1, kept out of this repository).
    $rust += @("-Cprofile-generate=$RawDir", '-Clink-arg=/INCLUDE:__llvm_profile_write_file')
}
if ($Variant -eq 'pgo') {
    if (-not $Profdata -or -not (Test-Path -PathType Leaf $Profdata)) { throw "pgo: no profile at '$Profdata' (-Profdata or `$env:LARP_PGO_PROFDATA)" }
    $rust += @("-Cprofile-use=$Profdata")
}
# Source paths in the program's messages: the checkout's as '.', the user profile's (the cargo registry, rustup) as
# '~', as scripts\package-testers.ps1 builds, so no path of this PC's user ends up in a shared exe.
$rust += @("--remap-path-prefix=$($env:USERPROFILE)=~", "--remap-path-prefix=$repo=.")
# RUSTFLAGS replaces any [build]/[target] rustflags of the configuration (there are none today).
$env:RUSTFLAGS = $rust -join ' '
Write-Host "build-x3d: $Variant; RUSTFLAGS=$env:RUSTFLAGS"
$cargoArgs = @('build', '--release', '-p', 'larp')
if ($TargetDir) { $cargoArgs += @('--target-dir', $TargetDir) }
Push-Location $repo
try {
    $t0 = Get-Date
    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) { throw "cargo $cargoArgs failed ($LASTEXITCODE)" }
    Write-Host ("build-x3d: {0} built in {1:N1} min" -f $Variant, ((Get-Date) - $t0).TotalMinutes)
} finally { Pop-Location }
