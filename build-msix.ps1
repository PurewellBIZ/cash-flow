param(
    [string] $Executable = (Join-Path $PSScriptRoot 'dist\cash-flow.exe')
)

$ErrorActionPreference = 'Stop'
$dist = Join-Path $PSScriptRoot 'dist'
$readme = Join-Path $dist 'README.md'
$license = Join-Path $dist 'LICENSE'
$notices = Join-Path $dist 'THIRD_PARTY_NOTICES_WINDOWS.md'
if (-not $PSBoundParameters.ContainsKey('Executable')) {
    $missingInput = $false
    foreach ($path in @($Executable, $readme, $license, $notices)) {
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
            $missingInput = $true
            break
        }
    }
    if ($missingInput) {
        & (Join-Path $PSScriptRoot 'build-windows.ps1')
    }
}
foreach ($path in @($Executable, $readme, $license, $notices)) {
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
        throw "Required MSIX input was not found: $path"
    }
}
$executablePath = (Resolve-Path -LiteralPath $Executable).Path
$version = (Get-Item -LiteralPath $executablePath).VersionInfo.ProductVersion
if ($version -notmatch '^\d+\.\d+\.\d+$' -or
    @($version.Split('.') | Where-Object { [uint64]$_ -gt 65535 }).Count -ne 0) {
    throw "Invalid executable version: $version"
}

$sdkRoot = (Get-ItemProperty 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Microsoft SDKs\Windows\v10.0').InstallationFolder
$sdkBin = Get-ChildItem (Join-Path $sdkRoot 'bin') -Directory |
    Where-Object { $_.Name -match '^\d+\.\d+\.\d+\.\d+$' } |
    Sort-Object { [version]$_.Name } -Descending |
    Where-Object { (Test-Path (Join-Path $_.FullName 'x64\makeappx.exe')) -and (Test-Path (Join-Path $_.FullName 'x64\signtool.exe')) } |
    Select-Object -First 1
if (-not $sdkBin) {
    throw 'Windows SDK MakeAppx and SignTool were not found.'
}
$makeAppx = Join-Path $sdkBin.FullName 'x64\makeappx.exe'
$signTool = Join-Path $sdkBin.FullName 'x64\signtool.exe'
$publisher = 'CN=Cash Flow Local Development'
$certificate = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert |
    Where-Object { $_.Subject -eq $publisher -and $_.HasPrivateKey -and $_.NotAfter -gt (Get-Date).AddDays(30) } |
    Sort-Object NotAfter -Descending | Select-Object -First 1
if (-not $certificate) {
    $certificate = New-SelfSignedCertificate -Type CodeSigningCert -Subject $publisher `
        -CertStoreLocation 'Cert:\CurrentUser\My' -KeyAlgorithm RSA -KeyLength 2048 -HashAlgorithm SHA256
}

New-Item -ItemType Directory -Path $dist -Force | Out-Null
$staging = Join-Path ([System.IO.Path]::GetTempPath()) ("cash-flow-msix-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $staging | Out-Null
try {
    $content = Join-Path $staging 'content'
    New-Item -ItemType Directory -Path $content | Out-Null
    Copy-Item -LiteralPath $executablePath -Destination (Join-Path $content 'cash-flow.exe')
    Copy-Item -LiteralPath $readme, $license, $notices -Destination $content
    $ini = @'
[main]
install_method=[misx]
data_path=%LOCALDATA%\cash-flow\data
backup_path=%LOCALDATA%\cash-flow\backup
'@
    [System.IO.File]::WriteAllText((Join-Path $content 'cash-flow.ini'), $ini, [System.Text.UTF8Encoding]::new($false))
    $assets = Join-Path $content 'Assets'
    New-Item -ItemType Directory -Path $assets | Out-Null
    Add-Type -AssemblyName System.Drawing
    $icon = [System.Drawing.Icon]::ExtractAssociatedIcon($executablePath)
    if (-not $icon) { throw 'Application icon not found.' }
    try {
        foreach ($size in @(44, 50, 150)) {
            $bitmap = New-Object System.Drawing.Bitmap $size, $size
            $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
            try {
                $graphics.DrawIcon($icon, [System.Drawing.Rectangle]::new(0, 0, $size, $size))
                $bitmap.Save((Join-Path $assets "Logo$size.png"), [System.Drawing.Imaging.ImageFormat]::Png)
            } finally {
                $graphics.Dispose()
                $bitmap.Dispose()
            }
        }
    } finally {
        $icon.Dispose()
    }
    $manifestDirectory = Join-Path $PSScriptRoot 'target\msix'
    New-Item -ItemType Directory -Path $manifestDirectory -Force | Out-Null
    $manifestPath = Join-Path $manifestDirectory 'AppxManifest.xml'
    $manifest = [System.IO.File]::ReadAllText((Join-Path $PSScriptRoot 'AppxManifest.in.xml'))
    $manifest = $manifest.Replace('@PUBLISHER@', [System.Security.SecurityElement]::Escape($publisher)).Replace('@VERSION@', $version)
    [System.IO.File]::WriteAllText($manifestPath, $manifest, [System.Text.UTF8Encoding]::new($false))
    Copy-Item -LiteralPath $manifestPath -Destination (Join-Path $content 'AppxManifest.xml')
    $package = Join-Path $staging 'package.msix'
    & $makeAppx pack /d $content /p $package
    if ($LASTEXITCODE -ne 0) { throw "MakeAppx failed with exit code $LASTEXITCODE." }
    & $signTool sign /fd SHA256 /sha1 $certificate.Thumbprint $package
    if ($LASTEXITCODE -ne 0) { throw "SignTool failed with exit code $LASTEXITCODE." }
    Export-Certificate -Cert $certificate -FilePath (Join-Path $dist 'cash-flow-msix.cer') -Force | Out-Null
    $destination = Join-Path $dist "cash-flow-$version-x64.msix"
    Copy-Item -LiteralPath $package -Destination $destination -Force
    Write-Host "Built $destination"
} finally {
    Remove-Item -LiteralPath $staging -Recurse -Force
}
