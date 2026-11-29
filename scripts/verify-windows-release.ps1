# Checks a built Windows setup as a user's machine would see it: installs it silently into a folder
# of its own (--dir), checks what it put there (the app, DXC signed by Microsoft, the CLI at this
# version, the uninstaller, the Apps & features entry), uninstalls it with the entry's own quiet
# command and checks it's gone. scripts/release-windows.sh runs it in CI (CI=true, a runner's
# profile) or when READER_VERIFY_INSTALL=1 asks.
#
#   scripts/verify-windows-release.ps1 -Setup <cli>-setup-<v>-windows-x64.exe -Version 0.1.0 -Name <Name> -Id <BUNDLE_ID> -CliName <cli>
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string]$Setup,
    [Parameter(Mandatory)] [string]$Version,
    [Parameter(Mandatory)] [string]$Name,
    [Parameter(Mandatory)] [string]$Id,
    [Parameter(Mandatory)] [string]$CliName
)
$ErrorActionPreference = 'Stop'
# The setup's Apps & features entry (apps/setup/src/register.rs).
$entryKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$Id"
if (Test-Path $entryKey) { throw "$Name is already installed here; refusing to check over it." }
$dir = Join-Path ([IO.Path]::GetTempPath()) ("$CliName-verify-" + [Guid]::NewGuid().ToString('N'))
$app = Join-Path $dir ($Name.ToLowerInvariant() + '-desktop.exe')

$p = Start-Process -FilePath $Setup -ArgumentList '--silent', '--dir', "`"$dir`"" -Wait -PassThru
if ($p.ExitCode -ne 0) { throw "The setup exited with $($p.ExitCode)." }
try {
    foreach ($f in @($app, (Join-Path $dir 'dxcompiler.dll'), (Join-Path $dir "bin\$CliName.exe"), (Join-Path $dir 'uninstall.exe'))) {
        if (-not (Test-Path $f)) { throw "The setup put no $f." }
    }
    $sig = Get-AuthenticodeSignature (Join-Path $dir 'dxcompiler.dll')
    if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation') { throw "dxcompiler.dll isn't validly signed by Microsoft." }
    $v = (& (Join-Path $dir "bin\$CliName.exe") --version | Out-String).Trim()
    if ($v -ne "$CliName $Version") { throw "The installed CLI says '$v', not '$CliName $Version'." }
    $entry = Get-ItemProperty $entryKey
    if ($entry.DisplayVersion -ne $Version) { throw "Apps & features says version $($entry.DisplayVersion), not $Version." }
    if (Test-Path (Join-Path $dir 'ocr-models')) { throw 'The models came without being asked for.' }
    "installed: $v, the app, DXC (Microsoft), the uninstaller, the Apps & features entry"
} finally {
    $quiet = (Get-ItemProperty $entryKey -ErrorAction SilentlyContinue).QuietUninstallString
    if ($quiet) { Start-Process -FilePath cmd.exe -ArgumentList '/d', '/s', '/c', "`"$quiet`"" -Wait -WindowStyle Hidden | Out-Null }
}
# The uninstaller removes its own folder a moment after it exits.
for ($i = 0; $i -lt 50 -and (Test-Path $dir); $i++) { Start-Sleep -Milliseconds 200 }
if (Test-Path $entryKey) { throw 'The Apps & features entry stayed after uninstalling.' }
if (Test-Path $dir) { throw "Uninstalling left $dir." }
"uninstalled: nothing left"
