# Builds the launcher (launcher\*.cs) into target\launcher\larp-launcher.exe with the C# compiler of the
# .NET Framework that Windows 10 and 11 have; nothing to install. From DILIH's scripts\build-launcher.ps1.
#   .\scripts\build-launcher.ps1
# The launcher starts larp.exe from its own folder or a bin folder beside it: copy larp-launcher.exe there
# (into a package's bin\, beside larp.exe, or into the package's folder above bin\). Build larp first: its
# build makes the icon (target\icon\larp.ico).
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
$csc = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
if (-not (Test-Path $csc)) { throw "No $csc (the .NET Framework 4 compiler)." }
$out = Join-Path $repo 'target\launcher'
New-Item -ItemType Directory -Force $out | Out-Null
$exe = Join-Path $out 'larp-launcher.exe'
# The DILIH logo as the exe's icon: target\icon\larp.ico, which building larp makes (apps\larp\build.rs).
$icon = Join-Path $repo 'target\icon\larp.ico'
$iconArg = @()
if (Test-Path $icon) { $iconArg = @("-win32icon:$icon") } else { Write-Warning "no $icon (build larp first): the launcher gets no icon" }
# The built-in keymap (controls.ini's default) and the default bindings.ini (larp's default keyboard and mouse
# since 1.3), for the Controls page's key bindings and its Reset.
$keymap = Join-Path $repo 'crates\larp-hle\src\modules\gameinput\keymap.txt'
$bindings = Join-Path $repo 'crates\larp-hle\src\modules\gameinput\bindings.txt'
& $csc -nologo -target:winexe -platform:x64 -optimize+ "-out:$exe" @iconArg "-resource:$keymap,keymap.txt" "-resource:$bindings,bindings.txt" -r:System.dll -r:System.Drawing.dll -r:System.Windows.Forms.dll -r:System.IO.Compression.dll -r:System.Management.dll (Join-Path $repo 'launcher\*.cs')
if ($LASTEXITCODE -ne 0) { throw 'the launcher did not compile' }
"built $exe"
