# Installs, opens, updates and removes the app the way a user would, on a Windows that has never seen it. The automatic
# builds do that with every installer. It refuses to start where the app is really installed.
#
#   powershell -ExecutionPolicy Bypass -File scripts/try-install.ps1 FOLDER      (with the installer and its .sha256)
param([Parameter(Mandatory = $true)][string]$Pack)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$brand = Get-Content -LiteralPath (Join-Path $PSScriptRoot '..\config\brand.json') -Raw | ConvertFrom-Json
$name = $brand.name
$home_ = Join-Path $env:LOCALAPPDATA $name
$own = Join-Path $env:LOCALAPPDATA $brand.identifier
$exe = Join-Path $home_ "$name.exe"
$line = Join-Path $home_ "bin\$($brand.slug).exe"
$link = Join-Path ([Environment]::GetFolderPath('Programs')) "$name.lnk"
$key = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$name"
$file = "$name-setup.exe"
if ((Test-Path $home_) -or (Test-Path $own) -or (Test-Path $key)) { Write-Host 'The app is installed here. Nothing was touched.'; exit 1 }
$Pack = (Resolve-Path -LiteralPath $Pack).Path

$script:bad = 0
function Test-That([string]$What, [bool]$Ok) { if ($Ok) { Write-Host "ok  $What" } else { Write-Host "BAD $What"; $script:bad++ } }
function Wait-For([string]$What, [scriptblock]$Is, [int]$Seconds = 90) {
  $end = (Get-Date).AddSeconds($Seconds)
  while ((Get-Date) -lt $end) { $got = & $Is; if ($got) { return $got }; Start-Sleep -Milliseconds 250 }
  Write-Host "BAD gave up waiting for $What"; $script:bad++
}
function Invoke-Setup([string]$Folder) {
  $said = & powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'install.ps1') -From $Folder
  $said | ForEach-Object { Write-Host "    $_" }
  $script:code = $LASTEXITCODE
  "$said"
}
function Get-Window { Get-Process -Name $name -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe -and $_.MainWindowHandle -ne 0 } | Select-Object -First 1 }
function Get-Answer([string]$Path) { # from the engine inside of the open app
  try {
    $note = Get-Content -LiteralPath (Join-Path $own 'data\open.json') -Raw | ConvertFrom-Json
    Invoke-RestMethod -Uri "$($note.address)/api$Path" -Headers @{ authorization = "Bearer $($note.token)" }
  } catch { }
}
function Close-App([switch]$Everything) {
  $open = Get-Window
  if (-not $open) { return }
  # taskkill closes every window that belongs to the program, also those behind it that nobody sees.
  if ($Everything) { taskkill.exe /PID $open.Id | Out-Null } else { [void]$open.CloseMainWindow() }
  $ended = $open.WaitForExit(40000)
  Test-That "it ends when $(if ($Everything) { 'everything it has open' } else { 'its window' }) is closed" $ended
  if (-not $ended) {
    Get-ChildItem -Path (Join-Path $own 'data\logs') -Filter '*.log' | ForEach-Object { Get-Content -LiteralPath $_.FullName -Tail 20 } | Write-Host
    Stop-Process -Id $open.Id -Force
  }
}

Write-Host "-- on $([Environment]::OSVersion.VersionString), a download that was changed on its way"
$broken = Join-Path ([IO.Path]::GetTempPath()) ('broken-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $broken | Out-Null
Copy-Item (Join-Path $Pack "$file*") $broken
$stream = [IO.File]::Open((Join-Path $broken $file), 'Open', 'ReadWrite')
$stream.Position = $stream.Length - 100; $byte = $stream.ReadByte(); $stream.Position = $stream.Length - 100; $stream.WriteByte($byte -bxor 1); $stream.Dispose()
$said = Invoke-Setup $broken
Test-That 'it is refused' (($script:code -eq 1) -and ($said -match 'fingerprint') -and -not (Test-Path $home_))
Remove-Item -LiteralPath $broken -Recurse -Force

Write-Host '-- install and open'
$from = Get-Date
$null = Invoke-Setup $Pack
Test-That 'it installs' (($script:code -eq 0) -and (Test-Path $exe) -and (Test-Path $line))
Test-That 'it is in the Start menu and in the list of programs' ((Test-Path $link) -and (Test-Path $key))
$null = Wait-For 'the window' { Get-Window }
$state = Wait-For 'the engine' { Get-Answer '/state' }
Test-That 'the app is open and its engine answers' ([bool]$state.desktop)
Write-Host "    from the line to the open app: $([math]::Round(((Get-Date) - $from).TotalSeconds, 1)) s"
$version = (Get-ItemProperty $key).DisplayVersion
$told = "$(& $line version)"
Test-That "the command line has the same version ($told)" ($told -match [regex]::Escape($version))
$answer = "$(& $line ask 'What is 6 * 7?')"
Test-That 'a question in the terminal gets a practice answer from the open app' ($answer -match '42')

Write-Host '-- once more while it is open'
$said = Invoke-Setup $Pack
Test-That 'it asks to close the app and leaves it alone' (($script:code -eq 1) -and ($said -match 'It is open') -and [bool](Get-Window))
Close-App

Write-Host '-- an update'
$null = Invoke-Setup $Pack
Test-That 'it installs over the old one' ($script:code -eq 0)
$null = Wait-For 'the window' { Get-Window }
$null = Wait-For 'the engine' { Get-Answer '/state' }
Test-That 'the conversation is still there' (@(Get-Answer '/conversations').Count -eq 1)
Close-App -Everything

Write-Host '-- remove it'
Start-Process -FilePath (Join-Path $home_ 'uninstall.exe') -ArgumentList '/S' -Wait
$null = Wait-For 'the end of the program' { -not (Test-Path $home_) } 40
Test-That 'the program, its shortcut and its entry are gone' (-not (Test-Path $home_) -and -not (Test-Path $link) -and -not (Test-Path $key))
Test-That 'the conversations stay' (Test-Path (Join-Path $own 'data\app.db'))
Remove-Item -LiteralPath $own -Recurse -Force

if ($script:bad) { Write-Host "$($script:bad) went wrong"; exit 1 }
Write-Host 'all fine'
