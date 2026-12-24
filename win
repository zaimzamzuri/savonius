# Savonius for Windows, in one line (in PowerShell):
#
#   irm https://zaimzamzuri.my/savonius/win | iex
#
# Downloads the newest installer from GitHub, compares it with the published
# SHA-256 fingerprint, installs it for your user (no administrator rights, no
# questions) and opens the app. Run it again to update: your chats, settings
# and keys stay where they are.
param(
  [string]$From = '',  # for tests: a folder with the installer and its .sha256
  [switch]$NoLaunch    # do not open the app afterwards
)

& {
  $ErrorActionPreference = 'Stop'
  $ProgressPreference = 'SilentlyContinue' # Windows PowerShell 5.1 downloads slowly while it draws a progress bar
  $name = 'Savonius'               # scripts/brand.mjs writes the name and the address
  $repo = 'zaimzamzuri/savonius'
  $file = "$name-setup.exe"
  $key = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$name"
  $tmp = $null
  try {
    if (-not [Environment]::Is64BitOperatingSystem -or [Environment]::OSVersion.Version.Major -lt 10) {
      throw 'It needs 64-bit Windows 10 or 11.'
    }
    if (Get-Process -Name $name -ErrorAction SilentlyContinue) {
      throw 'It is open: as a window, as an icon beside the clock, or in a terminal. Close it and run this line again.'
    }
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    $tmp = Join-Path ([IO.Path]::GetTempPath()) ('setup-' + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $tmp | Out-Null
    $setup = Join-Path $tmp $file

    if ($From) {
      Copy-Item -LiteralPath (Join-Path $From $file), (Join-Path $From "$file.sha256") -Destination $tmp
    } else {
      # The address of the newest version says its number, so both files are of the same version.
      $ask = [Net.WebRequest]::Create("https://github.com/$repo/releases/latest")
      $ask.AllowAutoRedirect = $false
      $ask.UserAgent = 'install'
      $answer = $ask.GetResponse()
      $at = $answer.Headers['Location']
      $answer.Close()
      if ($at -notmatch '/releases/tag/(v[0-9]+\.[0-9]+\.[0-9]+)$') { throw 'GitHub did not say which version is the newest. Try again in a minute.' }
      $tag = $Matches[1]
      Write-Host "==> Downloading $name $($tag.Substring(1))" -ForegroundColor Cyan
      foreach ($part in $file, "$file.sha256") {
        Invoke-WebRequest -UseBasicParsing -UserAgent 'install' -Uri "https://github.com/$repo/releases/download/$tag/$part" -OutFile (Join-Path $tmp $part)
      }
    }

    $want = ((Get-Content -LiteralPath "$setup.sha256" -Raw).Trim() -split '\s+')[0]
    $stream = [IO.File]::OpenRead($setup)
    try { $got = [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($stream)).Replace('-', '') } finally { $stream.Dispose() }
    if ($want -notmatch '^[0-9a-fA-F]{64}$' -or $want -ne $got) { throw 'The download does not match its published fingerprint, so it was not started.' }

    Write-Host '==> Installing it for your user' -ForegroundColor Cyan
    # An update leaves the shortcuts as they are, so one that you removed does not come back.
    $how = if (Test-Path -Path $key) { '/S', '/NS' } else { '/S' }
    $done = Start-Process -FilePath $setup -ArgumentList $how -Wait -PassThru
    $dir = "$((Get-ItemProperty -Path $key -ErrorAction SilentlyContinue).InstallLocation)".Trim('"')
    if ($done.ExitCode -ne 0 -or -not $dir -or -not (Test-Path -LiteralPath (Join-Path $dir "$name.exe"))) {
      throw "The installer stopped (code $($done.ExitCode))."
    }
    if (-not $NoLaunch) { Start-Process -FilePath (Join-Path $dir "$name.exe") }
    Write-Host "==> $name is ready. You find it in the Start menu." -ForegroundColor Green
  } catch {
    Write-Host "$name was not installed. $($_.Exception.Message)" -ForegroundColor Red
    if ($PSCommandPath) { exit 1 } # only as a file: in the one line it would close your window
  } finally {
    if ($tmp -and (Test-Path -LiteralPath $tmp)) { Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue }
  }
}
