$ErrorActionPreference = 'Stop'

if ($env:OS -ne 'Windows_NT') {
    throw 'This project can only be built on Windows.'
}

cargo build --release --target x86_64-pc-windows-msvc
if ($LASTEXITCODE -ne 0) {
    throw "Cargo build failed with exit code $LASTEXITCODE."
}
Write-Host 'Built target\x86_64-pc-windows-msvc\release\cash-flow-rust.exe'
