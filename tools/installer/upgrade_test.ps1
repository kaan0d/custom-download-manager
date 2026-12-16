# An installed copy updated by a new setup while it runs (CI only: it installs programs and writes
# to the registry, so it refuses to run anywhere else).
#
#   upgrade_test.ps1 -Old <old setup.exe> -New <new setup.exe> -Version <new version>
#
# 1. The old setup installs silently into a folder of its own, and the old copy starts (off-screen,
#    its data in a folder of its own).
# 2. The new setup runs silently over it while it runs. It must end within 60 s (the 0.10.0 update
#    waited 30 s for a copy that was busy), leave the new version in the programs and in the
#    uninstall entry's DisplayVersion, and keep the download list.
# 3. The new copy starts, and the uninstaller removes the programs.
param(
  [Parameter(Mandatory)][string]$Old,
  [Parameter(Mandatory)][string]$New,
  [Parameter(Mandatory)][string]$Version
)
$ErrorActionPreference = "Stop"
if (-not $env:GITHUB_ACTIONS) { throw "CI only: this installs programs and writes to the registry" }

$work = Join-Path $env:RUNNER_TEMP "cdm-upgrade"
$app = Join-Path $work "app"
$data = Join-Path $work "data"
New-Item -ItemType Directory -Force $data | Out-Null
$exe = Join-Path $app "customdownloadmanager.exe"
$key = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{D65E1554-AB9A-46B1-A7B1-7CBA74E5AE61}_is1"

function Install([string]$setup, [string]$log) {
  Write-Host "running $setup"
  $clock = [Diagnostics.Stopwatch]::StartNew()
  # Not -Wait: that waits for every program the setup starts, the copy it opens at its end too.
  $p = Start-Process $setup -PassThru -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CURRENTUSER", "/DIR=`"$app`"", "/LOG=`"$work\$log`""
  if (-not $p.WaitForExit(300000)) { $p.Kill(); throw "$setup didn't end in 5 minutes; see $log" }
  if ($p.ExitCode) { throw "$setup ended with $($p.ExitCode); see $log" }
  return $clock.Elapsed.TotalSeconds
}

function Start-App {
  Write-Host "starting $exe"
  $env:CDM_OFFSCREEN = "1"
  $env:CDM_DATA_DIR = $data
  Remove-Item (Join-Path $data "ipc.json") -ErrorAction SilentlyContinue
  $p = Start-Process $exe -PassThru
  foreach ($i in 1..60) {
    if (Test-Path (Join-Path $data "ipc.json")) { return $p }
    if ($p.HasExited) { throw "the copy ended at once with $($p.ExitCode)" }
    Start-Sleep 1
  }
  throw "the copy didn't open within 60 s"
}

function Said([string]$what) { Write-Host "ok: $what" }

# 1. The old copy, running, with a download list.
$t = Install $Old "old.log"
Said ("old setup installed in {0:N1} s" -f $t)
$oldProduct = (Get-Item $exe).VersionInfo.ProductVersion
$running = Start-App
Said "old copy $oldProduct runs"
$listFile = Join-Path $data "downloads.json"
$deadline = (Get-Date).AddSeconds(30)
while (-not (Test-Path $listFile) -and (Get-Date) -lt $deadline) { Start-Sleep 1 }
if (-not (Test-Path $listFile)) { throw "the old copy wrote no download list" }

# 2. The new setup over the running copy.
$t = Install $New "new.log"
if ($t -gt 60) { throw ("the update took {0:N0} s (more than 60)" -f $t) }
Said ("new setup over the running copy in {0:N1} s" -f $t)
$product = (Get-Item $exe).VersionInfo.ProductVersion
if ($product -notlike "$Version*") { throw "the programs say $product, not $Version" }
$shown = (Get-ItemProperty $key).DisplayVersion
if ($shown -ne $Version) { throw "the uninstall entry says '$shown', not $Version" }
Said "programs and uninstall entry say $Version"
if (-not (Test-Path $listFile)) { throw "the download list is gone" }
if ((Get-Process -Id $running.Id -ErrorAction SilentlyContinue)) { throw "the old copy still runs" }
Said "the old copy quit and the download list is there"

# 3. The new copy starts; the uninstaller takes the programs away.
$running = Start-App
Said "new copy runs"
& $exe /exit | Out-Null
$running | Wait-Process -Timeout 30
$uninstall = (Get-ItemProperty $key).UninstallString.Trim('"')
$p = Start-Process $uninstall -PassThru -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"
if (-not $p.WaitForExit(120000)) { throw "the uninstaller didn't end in 2 minutes" }
if ($p.ExitCode) { throw "the uninstaller ended with $($p.ExitCode)" }
Start-Sleep 3
if (Test-Path $exe) { throw "the uninstaller left the programs" }
Said "uninstalled"
