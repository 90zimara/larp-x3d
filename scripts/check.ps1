# Clippy with warnings as errors, then the tests: run before a push or a release (not in the pre-commit
# hook, which stays fast). Stops at the first failure.
#   .\scripts\check.ps1
$ErrorActionPreference = 'Stop'
# '--' quoted: PowerShell keeps a bare -- passed to a function for itself.
function Invoke-Cargo { cargo @args; if ($LASTEXITCODE -ne 0) { throw "cargo $args failed" } }
Push-Location (Split-Path $PSScriptRoot -Parent)
try {
    Invoke-Cargo clippy --workspace --lib --tests '--' -D warnings
    Invoke-Cargo test -p larp-gpu --lib '--' --test-threads=1
    Invoke-Cargo test -p larp-hle --lib '--' --test-threads=1
    Invoke-Cargo test -p larp-shader --lib
    Invoke-Cargo test -p larp-pipeline --lib
    Invoke-Cargo test -p larp --bins
    'check: clippy and tests passed'
} finally {
    Pop-Location
}
