# Installs, updates and removes with a built setup, without a window and without touching this
# computer's own install: CDM_SETUP_TEST keeps it to a temporary folder and a test registry key.
#   tools/installer/test.ps1 -Setup target\dist\CustomDownloadManager-<version>-setup.exe
param([Parameter(Mandatory)][string]$Setup)
$ErrorActionPreference = "Stop"
$Setup = (Resolve-Path $Setup).Path
$work = Join-Path ([System.IO.Path]::GetTempPath()) "cdm-setup-test"
if (Test-Path $work) { Remove-Item -LiteralPath $work -Recurse -Force }
$dir = Join-Path $work "Custom Download Manager"
$exe = Join-Path $dir "customdownloadmanager.exe"
$key = "HKCU:\Software\CustomDownloadManagerTest"
$env:CDM_SETUP_TEST = $dir
$env:CDM_DATA_DIR = Join-Path $work "data"
$env:CDM_OFFSCREEN = "1"
New-Item -ItemType Directory -Force $env:CDM_DATA_DIR | Out-Null

function Invoke-Setup([string]$program, [string[]]$how) {
  $p = Start-Process $program -ArgumentList $how -PassThru
  # The handle, kept so the exit code can be read.
  $null = $p.Handle
  if (-not $p.WaitForExit(120000)) { $p.Kill(); throw "$program $how did not end" }
  if ($p.ExitCode) { throw "$program $how failed: $($p.ExitCode)" }
}
function Assert-Installed([string]$when) {
  foreach ($f in $exe, (Join-Path $dir "customdownloadmanager-nmhost.exe"),
    (Join-Path $dir "extension\chromium\manifest.json")) {
    if (-not (Test-Path -LiteralPath $f)) { throw "$when`: $f is missing" }
  }
  if ((Get-ItemProperty "$key\Uninstall").InstallLocation -ne $dir) { throw "$when`: no uninstall entry" }
}

try {
  Invoke-Setup $Setup "/quiet"
  Assert-Installed "install"

  # Over a running copy: it is closed and replaced.
  $app = Start-Process $exe -PassThru
  Start-Sleep -Seconds 5
  if ($app.HasExited) { Write-Host "note: the app did not stay running here; closing it is not checked" }
  Invoke-Setup $Setup "/quiet"
  Assert-Installed "update"
  if (-not $app.WaitForExit(5000)) { throw "update: the running app was not closed" }

  Invoke-Setup $exe "/uninstall", "/quiet"
  foreach ($try in 1..30) { if (-not (Test-Path -LiteralPath $dir)) { break }; Start-Sleep 1 }
  if (Test-Path -LiteralPath $dir) { throw "uninstall: $dir is still there" }
  if (Test-Path "$key\Uninstall") { throw "uninstall: the entry is still there" }
  "setup: install, update and uninstall passed"
} finally {
  Get-Process customdownloadmanager -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -eq $exe } | Stop-Process -Force
  if (Test-Path $key) { Remove-Item $key -Recurse -Force }
}
