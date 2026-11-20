$ErrorActionPreference = 'Stop'

if ($env:OS -ne 'Windows_NT') {
    throw 'This project can only be built on Windows.'
}

cargo build --release --target x86_64-pc-windows-msvc
Write-Host 'Built target\x86_64-pc-windows-msvc\release\cash-flow-rust.exe'
