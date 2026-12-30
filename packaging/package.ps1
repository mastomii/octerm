# Builds the release binary and both Windows downloads into dist\:
#   octerm-<version>-setup.exe                   installer (Inno Setup 6)
#   octerm-<version>-windows-x64-portable.zip    unzip and run; data stays in its data\ folder
#   SHA256SUMS.txt                               checksums of both
# Usage: powershell -ExecutionPolicy Bypass -File packaging\package.ps1 [-SkipBuild] [-NoInstaller]

param([switch]$SkipBuild, [switch]$NoInstaller)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
if (-not $SkipBuild) { cargo build --release; if ($LASTEXITCODE) { exit $LASTEXITCODE } }
$exe = Join-Path $root "target\release\octerm.exe"
$dist = Join-Path $root "dist"
New-Item -ItemType Directory -Force $dist | Out-Null

# A plain copy of the program, for running straight from dist\.
Copy-Item $exe (Join-Path $dist "Octerm.exe") -Force

# Portable zip: the exe, an empty data\ folder (which switches Octerm to portable mode) and licenses.
$zip = Join-Path $dist "octerm-$version-windows-x64-portable.zip"
# dist\Octerm may be an unpacked portable installation containing real user data.
$stageName = ".package-$([guid]::NewGuid().ToString('N'))"
$stageRoot = New-Item -ItemType Directory -Path $dist -Name $stageName
try {
    $stage = Join-Path $stageRoot.FullName "Octerm"
    New-Item -ItemType Directory -Force (Join-Path $stage "data") | Out-Null
    Copy-Item $exe (Join-Path $stage "Octerm.exe")
    Copy-Item LICENSE (Join-Path $stage "LICENSE.txt")
    Copy-Item assets\fonts\LICENSES.txt (Join-Path $stage "FONT-LICENSES.txt")
    Set-Content -Encoding utf8 (Join-Path $stage "data\README.txt") @"
Octerm keeps its servers, keys, settings and session logs in this folder while it exists, so the
whole Octerm folder can be moved or carried on a USB drive. Delete this folder to use
%APPDATA%\Octerm instead.

Passwords, passphrases and private keys in it are sealed with Windows DPAPI for your Windows
account. On another computer or account they cannot be opened: turn on Settings > Sync, or
export a backup with secrets, to move them.
"@
    Compress-Archive -LiteralPath $stage -DestinationPath $zip -CompressionLevel Optimal -Force
} finally {
    $cleanup = Get-Item -LiteralPath $stageRoot.FullName -Force
    if ($cleanup.Parent.FullName -ne $dist -or $cleanup.Name -ne $stageName -or
        ($cleanup.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Unexpected packaging directory: $($cleanup.FullName)"
    }
    Remove-Item -LiteralPath $cleanup.FullName -Recurse -Force
}

# Installer.
if (-not $NoInstaller) {
    $iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe") |
        Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $iscc) { throw "Inno Setup 6 not found. Install it with: winget install --id JRSoftware.InnoSetup -e   (or run with -NoInstaller)" }
    & $iscc /Q "/DAppVersion=$version" "/DExe=$exe" "/DOutDir=$dist" packaging\octerm.iss
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
}

$downloads = @($zip)
if (-not $NoInstaller) { $downloads += Join-Path $dist "octerm-$version-setup.exe" }
Get-Item -LiteralPath $downloads | ForEach-Object {
    $hash = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLower()
    "{0}  {1}" -f $hash, $_.Name
} | Set-Content -Encoding ascii (Join-Path $dist "SHA256SUMS.txt")
Get-ChildItem $dist -File | Format-Table Name, @{n = "MB"; e = { [math]::Round($_.Length / 1MB, 1) } }
