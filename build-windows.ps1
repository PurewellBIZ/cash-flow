$ErrorActionPreference = 'Stop'

if ($env:OS -ne 'Windows_NT') {
    throw 'This project can only be built on Windows.'
}

Push-Location $PSScriptRoot
try {
    $targetDirectory = Join-Path $PSScriptRoot 'target'
    $releaseDirectory = Join-Path $targetDirectory 'x86_64-pc-windows-msvc\release'
    $distDirectory = Join-Path $PSScriptRoot 'dist'

    & (Join-Path $PSScriptRoot 'sync-cargo-version.ps1')

    cargo build --release --features legacy-import --target x86_64-pc-windows-msvc --target-dir $targetDirectory
    if ($LASTEXITCODE -ne 0) {
        throw "Cargo build failed with exit code $LASTEXITCODE."
    }

    New-Item -ItemType Directory -Path $distDirectory -Force | Out-Null
    foreach ($name in @('cash-flow.exe', 'cash-flow-import.exe')) {
        Copy-Item -LiteralPath (Join-Path $releaseDirectory $name) -Destination (Join-Path $distDirectory $name) -Force
    }
    foreach ($name in @('README.md', 'LICENSE', 'THIRD_PARTY_NOTICES_WINDOWS.md')) {
        Copy-Item -LiteralPath (Join-Path $PSScriptRoot $name) -Destination (Join-Path $distDirectory $name) -Force
    }
    Write-Host "Built executables and copied MSIX inputs to $distDirectory"
} finally {
    Pop-Location
}
