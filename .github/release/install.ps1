# Installs @NAME@ on Windows: the desktop app and its CLI, @CLI@, with the release's per-user
# installer (no administrator).
#
#   irm https://github.com/@REPO@/releases/latest/download/install.ps1 | iex
#   & ([scriptblock]::Create((irm https://github.com/@REPO@/releases/latest/download/install.ps1))) -Uninstall
#
# READER_CHANNEL, READER_VERSION, READER_RELEASE_URL and READER_ALLOW_UNVERIFIED as install.sh
# takes them (environment variables, since `irm | iex` passes no arguments), and:
# READER_OCR_MODELS_INSTALL=1  also text recognition's models (PP-OCR, 31 MB, the installer
#                              downloads and checks them); -OcrModels
# READER_DEFAULT_PDF=1         open Windows' Default apps at @NAME@ to choose it for PDF files;
#                              -DefaultPdf
#
# Every download must match the release's SHA256SUMS. When this script carries a release key,
# SHA256SUMS must carry its ed25519 signature (SHA256SUMS.sshsig), checked with ssh-keygen -Y
# verify from OpenSSH 8.1 or later, which Windows 10 1809 and later and Windows 11 include. Without
# it nothing is installed unless READER_ALLOW_UNVERIFIED=1 or -AllowUnverified says to go on with
# the checksums alone.
param([switch]$Uninstall, [switch]$AllowUnverified, [switch]$OcrModels, [switch]$DefaultPdf)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$name = '@NAME@'
$id = '@ID@'
$cli = '@CLI@'
$repo = '@REPO@'
$sshKey = '@SSH_KEY@'
# The installer's AppId (packaging/windows/setup.iss): its Apps & features entry.
$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{EBB2B12B-615F-4779-972C-88D9625E4257}_is1'

function Fail([string]$message) {
  Write-Host "$cli`: $message" -ForegroundColor Red
  throw "$cli`: $message"
}

function Flag([string]$var) { (Get-Item "env:$var" -ErrorAction SilentlyContinue).Value -in @('1', 'true', 'yes') }

if ($Uninstall) {
  $entry = Get-ItemProperty $uninstallKey -ErrorAction SilentlyContinue
  if (-not $entry) { Write-Host "$name isn't installed."; return }
  $exe = $entry.UninstallString.Trim('"')
  $p = Start-Process -FilePath $exe -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -Wait -PassThru
  if ($p.ExitCode -ne 0) { Fail "the uninstaller stopped (exit $($p.ExitCode))" }
  Write-Host "Removed $name. Settings and the saved session stay where $name keeps them."
  return
}

# Windows PowerShell 5.1 speaks TLS 1.0 unless told.
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
$machine = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
$arch = switch ($machine) { 'AMD64' { 'x64' } 'ARM64' { 'arm64' } default { Fail "unsupported architecture $machine" } }

$private = "if https://github.com/$repo is private, fetch a release with 'gh release download <tag> -R $repo -D <dir>' and set READER_RELEASE_URL=file://<dir>"
$channel = $env:READER_CHANNEL
if ($env:READER_RELEASE_URL) {
  $base = $env:READER_RELEASE_URL.TrimEnd('/')
  if (-not $channel) { $channel = 'local' }
} elseif ($env:READER_VERSION) {
  $channel = 'stable'
  $base = "https://github.com/$repo/releases/download/v$($env:READER_VERSION.TrimStart('v'))"
} else {
  if ($channel -and $channel -notin @('stable', 'dev')) { Fail "READER_CHANNEL must be stable or dev, not $channel" }
  if ($channel -ne 'dev') {
    # GitHub redirects releases/latest to the newest stable release's tag.
    $latest = $null
    try {
      $req = [Net.HttpWebRequest]::Create("https://github.com/$repo/releases/latest")
      $req.AllowAutoRedirect = $false
      $res = $req.GetResponse(); $latest = $res.Headers['Location']; $res.Close()
    } catch {}
    if ($latest -match '/releases/tag/(v[^/]+)$') {
      $base = "https://github.com/$repo/releases/download/$($Matches[1])"; $channel = 'stable'
    } else {
      if ($channel -eq 'stable') { Fail "no stable release at https://github.com/$repo/releases ($private)" }
      Write-Host "$name has no stable release yet; installing the newest dev build (READER_CHANNEL=stable requires stable)."
      $channel = 'dev'
    }
  }
  if ($channel -eq 'dev') {
    # Dev builds are prereleases tagged v0.0.0-dev-<run>; GitHub lists the newest first.
    $tag = $null
    try { $tag = (Invoke-RestMethod "https://api.github.com/repos/$repo/releases?per_page=30" | Where-Object { $_.tag_name -match '^v0\.0\.0-dev-[0-9.]+$' } | Select-Object -First 1).tag_name } catch {}
    if (-not $tag) { Fail "no dev build at https://github.com/$repo/releases ($private)" }
    $base = "https://github.com/$repo/releases/download/$tag"
  }
}

$tmp = Join-Path ([IO.Path]::GetTempPath()) ("$cli-install-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory $tmp | Out-Null
# cmd (below) can't start in a UNC folder; its own temporary one it can.
Push-Location $tmp
try {
  # Get <file> from the release into $tmp (file:// URLs copied as they are).
  function Get-ReleaseFile([string]$file) {
    $to = Join-Path $tmp $file
    if ($base -match '^file://') {
      Copy-Item -LiteralPath ([Uri]"$base/$file").LocalPath -Destination $to
    } else {
      Invoke-WebRequest -UseBasicParsing -Uri "$base/$file" -OutFile $to
    }
    $to
  }
  try { $sums = Get-ReleaseFile 'SHA256SUMS' } catch { Fail "no SHA256SUMS at $base" }

  $unverified = $null
  if ($sshKey) {
    $keygen = (Get-Command ssh-keygen.exe -ErrorAction SilentlyContinue).Source
    if (-not $keygen -and (Test-Path "$env:SystemRoot\System32\OpenSSH\ssh-keygen.exe")) { $keygen = "$env:SystemRoot\System32\OpenSSH\ssh-keygen.exe" }
    # OpenSSH before 8.1 has no -Y, and says so; any other failure is the signature's.
    $hasY = $keygen -and -not ((& cmd.exe /d /c "`"$keygen`" -Y verify <NUL 2>&1") -match 'illegal option|unknown option|unsupported operation')
    if ($hasY) {
      try { $sig = Get-ReleaseFile 'SHA256SUMS.sshsig' } catch { Fail "the release at $base has no signature ssh-keygen reads (no SHA256SUMS.sshsig)" }
      $signers = Join-Path $tmp 'signers'
      [IO.File]::WriteAllText($signers, "release namespaces=`"$id`" ssh-ed25519 $sshKey`n", [Text.Encoding]::ASCII)
      # The checksums go in byte for byte: cmd's redirection, not PowerShell's pipe, which re-encodes.
      & cmd.exe /d /c "`"$keygen`" -Y verify -f `"$signers`" -I release -n $id -s `"$sig`" < `"$sums`" >NUL 2>&1"
      if ($LASTEXITCODE -ne 0) { Fail "SHA256SUMS does not carry the release key's signature; refusing to install" }
      Write-Host "Verified the release's signature (ssh-keygen)."
    } else {
      $unverified = if ($keygen) { "this ssh-keygen has no -Y verify (OpenSSH before 8.1)" } else { 'no ssh-keygen (Settings > Apps > Optional features > OpenSSH Client)' }
      if (-not ($AllowUnverified -or (Flag 'READER_ALLOW_UNVERIFIED'))) {
        Fail "can't check the release's signature: that needs ssh-keygen from OpenSSH 8.1 or later, and this system has $unverified. Install it, or run again with READER_ALLOW_UNVERIFIED=1 (or -AllowUnverified) to install on the checksums alone"
      }
      Write-Warning "the release's signature was NOT verified ($unverified); the downloads are checked against SHA256SUMS only, as you asked."
    }
  }

  # The installer for this machine, from SHA256SUMS.
  $line = Get-Content $sums | Where-Object { $_ -match "^([0-9a-f]{64})\s+\*?($([regex]::Escape($cli))-setup-(.+)-windows-$arch\.exe)$" } | Select-Object -First 1
  if (-not $line) { Fail "the release at $base has no windows-$arch installer" }
  $null = $line -match "^([0-9a-f]{64})\s+\*?(\S+)$"
  $expected = $Matches[1]; $setupName = $Matches[2]
  $version = $setupName -replace "^$([regex]::Escape($cli))-setup-", '' -replace "-windows-$arch\.exe$", ''
  Write-Host "Downloading $name $version ($channel) for windows-$arch..."
  try { $setup = Get-ReleaseFile $setupName } catch { Fail "could not download $base/$setupName" }
  $actual = (Get-FileHash -Algorithm SHA256 $setup).Hash.ToLowerInvariant()
  if ($actual -ne $expected) { Fail "checksum mismatch for $setupName (expected $expected, got $actual)" }

  $tasks = @()
  if ($OcrModels -or (Flag 'READER_OCR_MODELS_INSTALL')) { $tasks += 'ocrmodels' }
  if ($DefaultPdf -or (Flag 'READER_DEFAULT_PDF')) { $tasks += 'defaultpdf' }
  $p = Start-Process -FilePath $setup -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/TASKS=`"$($tasks -join ',')`"" -Wait -PassThru
  if ($p.ExitCode -ne 0) { Fail "the installer stopped (exit $($p.ExitCode))" }
} finally {
  Pop-Location
  Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}

$entry = Get-ItemProperty $uninstallKey -ErrorAction SilentlyContinue
$dir = if ($entry) { $entry.InstallLocation.TrimEnd('\') } else { Join-Path $env:APPDATA $name.ToLowerInvariant() }
Write-Host "Installed $(& "$dir\bin\$cli.exe" --version) to $dir"
if ($unverified) { Write-Host "Signature NOT verified ($unverified)." }
Write-Host "Open $name from the Start menu; $cli is on your PATH in new terminals."
