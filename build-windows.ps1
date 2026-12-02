$ErrorActionPreference = 'Stop'

if ($env:OS -ne 'Windows_NT') {
    throw 'This project can only be built on Windows.'
}

Push-Location $PSScriptRoot
try {
    $targetDirectory = Join-Path $PSScriptRoot 'target'
    $releaseDirectory = Join-Path $targetDirectory 'x86_64-pc-windows-msvc\release'
    $distDirectory = Join-Path $PSScriptRoot 'dist'

    cargo build --release --features legacy-import --target x86_64-pc-windows-msvc --target-dir $targetDirectory
    if ($LASTEXITCODE -ne 0) {
        throw "Cargo build failed with exit code $LASTEXITCODE."
    }

    New-Item -ItemType Directory -Path $distDirectory -Force | Out-Null
    foreach ($name in @('cash-flow.exe', 'cash-flow-import.exe')) {
        Copy-Item -LiteralPath (Join-Path $releaseDirectory $name) -Destination (Join-Path $distDirectory $name) -Force
    }
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'THIRD_PARTY_NOTICES.txt') -Destination (Join-Path $distDirectory 'THIRD_PARTY_NOTICES.txt') -Force
    & (Join-Path $PSScriptRoot 'build-msix.ps1') -Executable (Join-Path $releaseDirectory 'cash-flow.exe')
    Write-Host "Built and copied to $distDirectory"
} finally {
    Pop-Location
}
