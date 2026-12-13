@echo off
rem larp-x3d: prepares the shaders and starts the game (bin\play.ps1). Arguments: -SeriesS, -Intro, -NoPrecompile.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0bin\play.ps1" %*
pause
