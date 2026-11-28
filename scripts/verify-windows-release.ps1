# Checks a built Windows installer as a user's machine would see it: installs it silently into a
# folder of its own, checks what it put there (the app, DXC signed by Microsoft, the CLI at this
# version, the Apps & features entry), uninstalls it and checks it's gone. scripts/release-windows.sh
# runs it in CI (CI=true, a runner's profile) or when READER_VERIFY_INSTALL=1 asks.
#
#   scripts/verify-windows-release.ps1 -Setup <cli>-setup-<v>-windows-x64.exe -Version 0.1.0 -Name <Name> -CliName <cli>
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string]$Setup,
    [Parameter(Mandatory)] [string]$Version,
    [Parameter(Mandatory)] [string]$Name,
    [Parameter(Mandatory)] [string]$CliName
)
$ErrorActionPreference = 'Stop'
# The installer's AppId (packaging/windows/setup.iss).
$entryKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{EBB2B12B-615F-4779-972C-88D9625E4257}_is1'
if (Test-Path $entryKey) { throw "$Name is already installed here; refusing to check over it." }
$dir = Join-Path ([IO.Path]::GetTempPath()) ("$CliName-verify-" + [Guid]::NewGuid().ToString('N'))
$app = Join-Path $dir ($Name.ToLowerInvariant() + '-desktop.exe')

function Run([string]$exe, [string[]]$arguments) {
    $p = Start-Process -FilePath $exe -ArgumentList $arguments -Wait -PassThru
    if ($p.ExitCode -ne 0) { throw "$exe exited with $($p.ExitCode)." }
}

Run $Setup @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/TASKS=""', "/DIR=""$dir""")
try {
    foreach ($f in @($app, (Join-Path $dir 'dxcompiler.dll'), (Join-Path $dir "bin\$CliName.exe"))) {
        if (-not (Test-Path $f)) { throw "The installer put no $f." }
    }
    $sig = Get-AuthenticodeSignature (Join-Path $dir 'dxcompiler.dll')
    if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation') { throw "dxcompiler.dll isn't validly signed by Microsoft." }
    $v = (& (Join-Path $dir "bin\$CliName.exe") --version | Out-String).Trim()
    if ($v -ne "$CliName $Version") { throw "The installed CLI says '$v', not '$CliName $Version'." }
    $entry = Get-ItemProperty $entryKey
    if ($entry.DisplayVersion -ne $Version) { throw "Apps & features says version $($entry.DisplayVersion), not $Version." }
    if (Test-Path (Join-Path $dir 'ocr-models')) { throw 'The models came without being asked for.' }
    "installed: $v, the app, DXC (Microsoft), the Apps & features entry"
} finally {
    $uninstaller = Join-Path $dir 'unins000.exe'
    if (Test-Path $uninstaller) { Run $uninstaller @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART') }
}
Start-Sleep -Seconds 2
if (Test-Path $entryKey) { throw 'The Apps & features entry stayed after uninstalling.' }
$left = Get-ChildItem -Recurse $dir -ErrorAction SilentlyContinue
if ($left) { throw "Uninstalling left $($left.Count) files in $dir." }
"uninstalled: nothing left"
