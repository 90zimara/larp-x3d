# larp-x3d: prepares the shaders and starts the game with the program in this folder, without the launcher. Started
# by play.cmd, which hands on its arguments:
#
#   play.cmd                  the game as an Xbox Series X, intro skipped
#   play.cmd -SeriesS         as an Xbox Series S (smaller cards)
#   play.cmd -Intro           keeps the game's intro video
#   play.cmd -NoPrecompile    starts at once (the game then makes missing shaders while it runs: stutter)
#   play.cmd -Exe generic     the program to run: auto (default), zen4 (bin\larp-zen4.exe) or generic (bin\larp.exe)
#
# Two builds of the same source: bin\larp-zen4.exe for AMD Zen 4 / Zen 5 (AVX-512, the tested and fastest one) and
# bin\larp.exe for any CPU with AVX2 (x86-64-v3). auto reads the CPU (CPUID) and picks; without AVX2 it stops.
#
# The game's folder is read from game-dir.txt (configure.cmd writes it; asked here the first time). Switches come
# from switches.txt (NAME=value lines) beside play.cmd; nothing is taken over from the shell. The shader cache, the
# game's saves and settings, and the logs stay in this folder: cache\, data\, logs\.
param([switch]$SeriesS, [switch]$Intro, [switch]$NoPrecompile, [ValidateSet('auto', 'zen4', 'generic')][string]$Exe = 'auto')
$ErrorActionPreference = 'Stop'
$bin = $PSScriptRoot
$here = Split-Path -Parent $bin

# Which larp.exe this CPU runs: 'zen4' (AMD family 19h/1Ah with AVX-512 the OS saves), 'generic' (x86-64-v3:
# AVX2, FMA, BMI1/2, F16C, LZCNT, MOVBE, with AVX state saved by the OS) or 'none'. CPUID and XGETBV are read
# directly (a few bytes of machine code), so the answer does not depend on the Windows version.
function Get-LarpCpu {
    if (-not ('LarpCpuId' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class LarpCpuId {
    [DllImport("kernel32.dll", SetLastError = true)] static extern IntPtr VirtualAlloc(IntPtr a, UIntPtr size, uint type, uint protect);
    [DllImport("kernel32.dll", SetLastError = true)] static extern bool VirtualFree(IntPtr a, UIntPtr size, uint type);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate void CpuIdFn(int leaf, int sub, IntPtr regs);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate ulong XgetbvFn();
    // push rbx; mov eax,ecx; mov ecx,edx; cpuid; mov [r8],eax; mov [r8+4],ebx; mov [r8+8],ecx; mov [r8+12],edx; pop rbx; ret
    static readonly byte[] CpuIdCode = { 0x53, 0x89, 0xC8, 0x89, 0xD1, 0x0F, 0xA2, 0x41, 0x89, 0x00, 0x41, 0x89, 0x58, 0x04,
        0x41, 0x89, 0x48, 0x08, 0x41, 0x89, 0x50, 0x0C, 0x5B, 0xC3 };
    // xor ecx,ecx; xgetbv; shl rdx,32; or rax,rdx; ret
    static readonly byte[] XgetbvCode = { 0x31, 0xC9, 0x0F, 0x01, 0xD0, 0x48, 0xC1, 0xE2, 0x20, 0x48, 0x09, 0xD0, 0xC3 };
    static IntPtr Code(byte[] code) {
        IntPtr p = VirtualAlloc(IntPtr.Zero, (UIntPtr)4096, 0x3000, 0x40);
        if (p == IntPtr.Zero) throw new InvalidOperationException("VirtualAlloc");
        Marshal.Copy(code, 0, p, code.Length);
        return p;
    }
    public static uint[] CpuId(int leaf, int sub) {
        IntPtr p = Code(CpuIdCode), regs = Marshal.AllocHGlobal(16);
        try {
            ((CpuIdFn)Marshal.GetDelegateForFunctionPointer(p, typeof(CpuIdFn)))(leaf, sub, regs);
            int[] r = new int[4]; Marshal.Copy(regs, r, 0, 4);
            return new uint[] { (uint)r[0], (uint)r[1], (uint)r[2], (uint)r[3] };
        } finally { Marshal.FreeHGlobal(regs); VirtualFree(p, UIntPtr.Zero, 0x8000); }
    }
    public static ulong Xgetbv() {
        IntPtr p = Code(XgetbvCode);
        try { return ((XgetbvFn)Marshal.GetDelegateForFunctionPointer(p, typeof(XgetbvFn)))(); }
        finally { VirtualFree(p, UIntPtr.Zero, 0x8000); }
    }
}
'@
    }
    $bit = { param($v, $n) (($v -shr $n) -band 1) -eq 1 }
    $l0 = [LarpCpuId]::CpuId(0, 0)
    $vendor = -join ($l0[1], $l0[3], $l0[2] | ForEach-Object { [BitConverter]::GetBytes($_) | ForEach-Object { [char]$_ } })
    $l1 = [LarpCpuId]::CpuId(1, 0)
    $base = ($l1[0] -shr 8) -band 0xF
    $family = if ($base -eq 0xF) { $base + (($l1[0] -shr 20) -band 0xFF) } else { $base }
    $osxsave = & $bit $l1[2] 27
    $xcr0 = if ($osxsave) { [LarpCpuId]::Xgetbv() } else { 0 }
    $avxOs = $osxsave -and (($xcr0 -band 0x6) -eq 0x6)
    $avx512Os = $avxOs -and (($xcr0 -band 0xE0) -eq 0xE0)
    $l7 = if ($l0[0] -ge 7) { [LarpCpuId]::CpuId(7, 0) } else { @(0, 0, 0, 0) }
    $e1 = [LarpCpuId]::CpuId([int]0x80000001, 0)
    $v3 = $avxOs -and (& $bit $l1[2] 28) -and (& $bit $l1[2] 12) -and (& $bit $l1[2] 22) -and (& $bit $l1[2] 29) -and
        (& $bit $l7[1] 5) -and (& $bit $l7[1] 3) -and (& $bit $l7[1] 8) -and (& $bit $e1[2] 5)
    $avx512 = $avx512Os -and (& $bit $l7[1] 16) -and (& $bit $l7[1] 17) -and (& $bit $l7[1] 30) -and (& $bit $l7[1] 31) -and (& $bit $l7[1] 28)
    $kind = if ($v3 -and $avx512 -and $vendor -eq 'AuthenticAMD' -and ($family -eq 0x19 -or $family -eq 0x1A)) { 'zen4' }
        elseif ($v3) { 'generic' } else { 'none' }
    [pscustomobject]@{ Kind = $kind; Vendor = $vendor; Family = ('{0:X}h' -f $family); X86_64_V3 = $v3; Avx512 = $avx512 }
}

$kind = $Exe
if ($kind -eq 'auto') {
    try { $cpu = Get-LarpCpu; $kind = $cpu.Kind; Write-Host "CPU: $($cpu.Vendor) family $($cpu.Family), AVX2 (x86-64-v3) $($cpu.X86_64_V3), AVX-512 $($cpu.Avx512)" }
    catch { $kind = 'generic'; Write-Host "CPU could not be read ($($_.Exception.Message)); the generic build runs (-Exe zen4 picks the other)." }
}
if ($kind -eq 'none') {
    Write-Host 'This CPU has no AVX2 (or Windows does not enable it): larp-x3d needs an x86-64-v3 CPU (Intel Haswell /'
    Write-Host 'AMD Excavator or newer). Use the upstream larp-dilih release instead.'
    exit 1
}
$larp = Join-Path $bin $(if ($kind -eq 'zen4') { 'larp-zen4.exe' } else { 'larp.exe' })
Write-Host "program: $larp ($(if ($kind -eq 'zen4') { 'Zen 4 / Zen 5 build' } else { 'generic AVX2 build' }))"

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
