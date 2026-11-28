# Builds <cli>-setup-<version>-windows-<x64|arm64>.exe, the per-user Windows installer
# (packaging/windows/setup.iss), around the built app and CLI executables, with Inno Setup: Hex's
# scripts/build-windows-installer.ps1, without its signed setup engine (Hex signs on Azure; this
# release signs nothing on Windows yet). Installs the pinned Inno Setup when ISCC is missing.
# scripts/release-windows.sh runs it:
#
#   scripts/build-windows-installer.ps1 -App <lower>-desktop.exe -Cli <cli>.exe -Dxc dxcompiler.dll -Version 0.1.0 `
#     -Arch x64 -Name <Name> -Id <BUNDLE_ID> -CliName <cli> -OutDir dist
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string]$App,
    [Parameter(Mandatory)] [string]$Cli,
    # DXC, beside the app (its DX12 shader compiler).
    [Parameter(Mandatory)] [string]$Dxc,
    [Parameter(Mandatory)] [string]$Version,
    [Parameter(Mandatory)] [ValidateSet('x64', 'arm64')] [string]$Arch,
    [Parameter(Mandatory)] [string]$Name,
    [Parameter(Mandatory)] [string]$Id,
    [Parameter(Mandatory)] [string]$CliName,
    [Parameter(Mandatory)] [string]$OutDir
)
$ErrorActionPreference = 'Stop'
$InnoVersion = '6.7.1'

if ($Version -notmatch '^(\d+\.\d+\.\d+(-beta\.\d+)?|0\.0\.0-dev-\d+(\.\d+)?)$') { throw "Expected a release version, not $Version." }
$App = (Resolve-Path $App).Path
$Cli = (Resolve-Path $Cli).Path
$Dxc = (Resolve-Path $Dxc).Path
New-Item -ItemType Directory -Force $OutDir | Out-Null
$OutDir = (Resolve-Path $OutDir).Path
$issFile = Join-Path (Split-Path -Parent $PSScriptRoot) 'packaging\windows\setup.iss'

function Find-Iscc {
    $candidates = @(
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
        (Get-Command ISCC.exe -ErrorAction SilentlyContinue | ForEach-Object Source)
    )
    $candidates | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
}

$iscc = Find-Iscc
if (-not $iscc) {
    if (Get-Command choco.exe -ErrorAction SilentlyContinue) {
        choco install innosetup --version=$InnoVersion --yes --no-progress | Out-Host
        if ($LASTEXITCODE -ne 0) { throw "choco could not install Inno Setup $InnoVersion (exit $LASTEXITCODE)." }
    } else {
        $setup = Join-Path $env:TEMP 'innosetup.exe'
        Invoke-WebRequest -Uri 'https://jrsoftware.org/download.php/is.exe' -OutFile $setup -UseBasicParsing
        Start-Process $setup -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/CURRENTUSER' -Wait
    }
    $iscc = Find-Iscc
    if (-not $iscc) { throw 'Inno Setup could not be installed.' }
}

$appExe = Split-Path -Leaf $App
$arguments = @('/Qp', "/DAppVersion=$Version", "/DArch=$Arch", "/DAppName=$Name", "/DBundleId=$Id",
    "/DCliName=$CliName", "/DAppFile=$App", "/DAppExe=$appExe", "/DCliFile=$Cli", "/DDxcFile=$Dxc", "/DOutputDir=$OutDir", $issFile)
& $iscc @arguments
if ($LASTEXITCODE -ne 0) { throw "ISCC failed with exit code $LASTEXITCODE." }
$installer = Join-Path $OutDir "$CliName-setup-$Version-windows-$Arch.exe"
if (-not (Test-Path $installer)) { throw "ISCC did not produce $installer." }
$global:LASTEXITCODE = 0
Write-Output $installer
