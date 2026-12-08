# Builds the Windows release for one processor into target/dist/ (-Arch x64, the default; arm64;
# x86). The x64 files carry no processor in their names:
#   CustomDownloadManager-<version>-setup.exe        the setup: the app with the other files
#                                                    at its end (crates/app/src/installer.rs)
#   CustomDownloadManager-<version>-portable.zip     the same programs with a `data` folder (portable
#                                                    mode: settings beside the exe, no registry)
#   CustomDownloadManager-<version>-x64.zip          the same programs, data in %APPDATA% as installed
#   ...-setup-arm64.exe, ...-portable-arm64.zip, ...-arm64.zip   Windows on ARM (-Arch arm64)
#   ...-setup-x86.exe, ...-portable-x86.zip, ...-x86.zip         32-bit Windows (-Arch x86)
#   SHA256SUMS.txt
# Needs Rust's target for the processor (rustup target add aarch64-pc-windows-msvc / i686-pc-windows-msvc).
# The programs are built in target/<Rust's target>/release. Nothing is code-signed.
# -NoBuild packs what is built already, from -Bin when given.
param([switch]$NoBuild, [string]$Bin,
  [ValidateSet("x64", "arm64", "x86")][string]$Arch = "x64")
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$dist = Join-Path $root "target\dist"
$target = @{ x64 = "x86_64-pc-windows-msvc"; arm64 = "aarch64-pc-windows-msvc"; x86 = "i686-pc-windows-msvc" }[$Arch]
$bin = if ($Bin) { (Resolve-Path $Bin).Path } else { Join-Path $root "target\$target\release" }
# The files' names: x64's as before, the others with their processor.
$suffix = if ($Arch -eq "x64") { "" } else { "-$Arch" }

$cargo = Get-Content (Join-Path $root "Cargo.toml") -Raw
$version = [regex]::Match($cargo, '(?m)^version\s*=\s*"([^"]+)"').Groups[1].Value
if (-not $version) { throw "no version in Cargo.toml" }

if (-not $NoBuild) {
  # The build machine's paths out of the programs (#25): panic locations and debug info say
  # "cargo\..." for cargo's folder and "mdm\..." for this checkout (shorter, and no user name).
  # Encoded flags, as those paths may hold spaces. They replace .cargo/config.toml's, so its
  # C runtime built into the programs (#785: no VCRUNTIME140.dll from Windows) is repeated here.
  $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE ".cargo" }
  $env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$cargoHome=cargo" + [char]0x1f + "--remap-path-prefix=$root=mdm" + [char]0x1f + "-Ctarget-feature=+crt-static"
  try {
    & cargo build --release --target $target -p cdm-app -p cdm-nmhost
    if ($LASTEXITCODE) { throw "cargo build failed" }
  } finally {
    Remove-Item Env:CARGO_ENCODED_RUSTFLAGS
  }
}
& (Join-Path $root "tools\extension\pack.ps1") | Out-Null

New-Item -ItemType Directory -Force $dist | Out-Null

# The zips: the same programs; the portable one adds a `data` folder next to the exe, which
# switches the app to portable mode. The plain zip keeps its data in %APPDATA% as installed.
function New-Stage([string]$name, [string[]]$programs) {
  $stage = Join-Path $dist "stage\$name"
  if (Test-Path $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
  New-Item -ItemType Directory -Force $stage | Out-Null
  foreach ($exe in $programs) {
    Copy-Item (Join-Path $bin $exe) $stage
  }
  New-Item -ItemType Directory -Force (Join-Path $stage "extension") | Out-Null
  Copy-Item (Join-Path $root "target\extension\chromium") (Join-Path $stage "extension\chromium") -Recurse
  Copy-Item (Join-Path $root "LICENSE") (Join-Path $stage "LICENSE.txt")
  Copy-Item (Join-Path $root "ATTRIBUTION.md") (Join-Path $stage "ATTRIBUTION.txt")
  $stage
}

# $stage's files as $zip, their names starting below $base.
function Write-Zip([string]$zip, [string]$stage, [string]$base) {
  if (Test-Path $zip) { Remove-Item -LiteralPath $zip -Force }
  # Freshly copied programs can be held for a moment by an antivirus scan: retry.
  foreach ($try in 1..10) {
    try {
      # "/" as zip requires (Windows PowerShell's CreateFromDirectory writes "", which other
      # systems' tools take as part of the name).
      $archive = [System.IO.Compression.ZipFile]::Open($zip, [System.IO.Compression.ZipArchiveMode]::Create)
      try {
        foreach ($f in Get-ChildItem -LiteralPath $stage -Recurse -File | Sort-Object FullName) {
          $entry = $f.FullName.Substring($base.Length).TrimStart('\', '/').Replace('\', '/')
          [void][System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $f.FullName,
            $entry, [System.IO.Compression.CompressionLevel]::Optimal)
        }
      } finally { $archive.Dispose() }
      break
    } catch {
      if (Test-Path $zip) { Remove-Item -LiteralPath $zip -Force }
      if ($try -eq 10) { throw }
      Start-Sleep -Seconds 2
    }
  }
}

function New-Zip([string]$name, [bool]$portable) {
  $stage = New-Stage $name "customdownloadmanager.exe", "customdownloadmanager-nmhost.exe"
  if ($portable) {
    New-Item -ItemType Directory -Force (Join-Path $stage "data") | Out-Null
    Set-Content -Encoding utf8 (Join-Path $stage "data\README.txt") @"
This folder makes Custom Download Manager portable: the download list and settings are kept
here instead of in your profile, and nothing is written to the registry. Delete the folder to
use the profile instead. Browser integration needs the installer.
"@
  }
  Write-Zip (Join-Path $dist "$name.zip") $stage (Split-Path -Parent $stage)
}
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
New-Zip "CustomDownloadManager-$version-portable$suffix" $true
New-Zip "CustomDownloadManager-$version-$Arch" $false

# The setup: the app, then its other files as a zip, the zip's length and the mark
# crates/app/src/installer.rs looks for.
$setup = Join-Path $dist "CustomDownloadManager-$version-setup$suffix.exe"
$stage = New-Stage "setup" "customdownloadmanager-nmhost.exe"
$payload = Join-Path $dist "stage\payload.zip"
Write-Zip $payload $stage $stage
$zipped = [System.IO.File]::ReadAllBytes($payload)
$out = [System.IO.File]::Create($setup)
try {
  foreach ($part in [System.IO.File]::ReadAllBytes((Join-Path $bin "customdownloadmanager.exe")),
    $zipped, [System.BitConverter]::GetBytes([uint64]$zipped.Length),
    [System.Text.Encoding]::ASCII.GetBytes("CDMSETUP")) {
    $out.Write($part, 0, $part.Length)
  }
} finally { $out.Dispose() }
Remove-Item -LiteralPath (Join-Path $dist "stage") -Recurse -Force

$files = Get-ChildItem $dist -File | Where-Object { $_.Name -like "CustomDownloadManager-$version-*" }
$files | ForEach-Object { "{0}  {1}" -f (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower(), $_.Name } |
  Set-Content -Encoding ascii (Join-Path $dist "SHA256SUMS.txt")
$files | ForEach-Object { "{0}  {1:N1} MB" -f $_.Name, ($_.Length / 1MB) }
