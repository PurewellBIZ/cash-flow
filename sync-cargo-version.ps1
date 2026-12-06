$ErrorActionPreference = 'Stop'

Push-Location $PSScriptRoot
try {
    $targetDirectory = Join-Path $PSScriptRoot 'target'
    New-Item -ItemType Directory -Path $targetDirectory -Force | Out-Null

    $versionSync = Join-Path $targetDirectory 'sync-cargo-version.exe'
    rustc --edition=2021 (Join-Path $PSScriptRoot 'scripts\sync-cargo-version.rs') -o $versionSync
    if ($LASTEXITCODE -ne 0) {
        throw "Cargo version sync compilation failed with exit code $LASTEXITCODE."
    }

    & $versionSync
    if ($LASTEXITCODE -ne 0) {
        throw "Cargo version sync failed with exit code $LASTEXITCODE."
    }
} finally {
    Pop-Location
}
