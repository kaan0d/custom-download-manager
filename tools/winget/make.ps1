# Writes the winget manifest of a release into target/winget/<version>/ (three files, the format
# the winget-pkgs repository takes), from the release's SHA256SUMS.txt:
#   tools/winget/make.ps1 -Version 0.10.2
# Sending it (a pull request to microsoft/winget-pkgs) is done by hand: see tools/winget/README.md.
param([Parameter(Mandatory)][string]$Version)
$ErrorActionPreference = "Stop"
$id = "Kaan0d.CustomDownloadManager"
$repo = "kaan0d/custom-download-manager"
$base = "https://github.com/$repo/releases/download/v$Version"
$sums = (Invoke-WebRequest "$base/SHA256SUMS.txt" -UseBasicParsing).Content
# Served as a file: the bytes, not text.
if ($sums -is [byte[]]) { $sums = [Text.Encoding]::UTF8.GetString($sums) }
function Hash([string]$file) {
  $m = [regex]::Match($sums, "(?m)^([0-9a-f]{64})\s+\*?$([regex]::Escape($file))\s*$")
  if (-not $m.Success) { throw "$file is not in SHA256SUMS.txt" }
  $m.Groups[1].Value.ToUpper()
}
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$out = Join-Path $root "target\winget\$Version"
New-Item -ItemType Directory -Force $out | Out-Null
$schema = "1.9.0"
$date = (Get-Date).ToString("yyyy-MM-dd")

$files = @{
  "$id.yaml" = @"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.version.$schema.schema.json
PackageIdentifier: $id
PackageVersion: $Version
DefaultLocale: en-US
ManifestType: version
ManifestVersion: $schema
"@
  "$id.locale.en-US.yaml" = @"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.defaultLocale.$schema.schema.json
PackageIdentifier: $id
PackageVersion: $Version
PackageLocale: en-US
Publisher: Kaan Dinç
PublisherUrl: https://github.com/kaan0d
PackageName: Custom Download Manager
PackageUrl: https://github.com/$repo
License: GPL-3.0-or-later
LicenseUrl: https://github.com/$repo/blob/v$Version/LICENSE
ShortDescription: A simple download manager for Windows, with a browser extension, video and torrent support.
Description: Custom Download Manager is a download manager for Windows with a plain, modern window. It splits downloads over several connections, resumes them, takes downloads from Chromium browsers through an extension, and downloads videos (yt-dlp and ffmpeg) and torrents. It has no account and no telemetry.
Tags:
- download-manager
- downloader
- torrent
- video-downloader
ReleaseNotesUrl: https://github.com/$repo/releases/tag/v$Version
ManifestType: defaultLocale
ManifestVersion: $schema
"@
  "$id.installer.yaml" = @"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.installer.$schema.schema.json
PackageIdentifier: $id
PackageVersion: $Version
InstallerType: inno
Scope: user
InstallModes:
- interactive
- silent
- silentWithProgress
UpgradeBehavior: install
ProductCode: '{D65E1554-AB9A-46B1-A7B1-7CBA74E5AE61}_is1'
ReleaseDate: $date
Installers:
- Architecture: x64
  InstallerUrl: $base/CustomDownloadManager-$Version-setup.exe
  InstallerSha256: $(Hash "CustomDownloadManager-$Version-setup.exe")
- Architecture: arm64
  InstallerUrl: $base/CustomDownloadManager-$Version-setup-arm64.exe
  InstallerSha256: $(Hash "CustomDownloadManager-$Version-setup-arm64.exe")
- Architecture: x86
  InstallerUrl: $base/CustomDownloadManager-$Version-setup-x86.exe
  InstallerSha256: $(Hash "CustomDownloadManager-$Version-setup-x86.exe")
ManifestType: installer
ManifestVersion: $schema
"@
}
foreach ($name in $files.Keys) {
  [IO.File]::WriteAllText((Join-Path $out $name), ($files[$name].Replace("`r`n", "`n") + "`n"), (New-Object Text.UTF8Encoding $false))
}
Write-Host "written to $out"
