# The release workflow's SignPath steps (docs/CODE-SIGNING.md). SignPath signs uploaded files, so
# the installers are packed again around what it signed:
#   -Step Collect  from the builds' zips in -From: the programs and Inno Setup's uninstaller into
#                  target/signpath/programs (signing request 1)
#   -Step Package  from target/signpath/signed-programs: installers and zips anew, the installers
#                  into target/signpath/setup (signing request 2)
#   -Step Finish   the installers of target/signpath/signed-setup into target/dist, then the
#                  checksums the in-app update checks
param([Parameter(Mandatory)][ValidateSet("Collect", "Package", "Finish")][string]$Step, [string]$From)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$dist = Join-Path $root "target\dist"
$work = Join-Path $root "target\signpath"
$uninstaller = Join-Path $work "uninstaller"
$build = Join-Path $PSScriptRoot "build.ps1"
$targets = @{ x64 = "x86_64-pc-windows-msvc"; arm64 = "aarch64-pc-windows-msvc"; x86 = "i686-pc-windows-msvc" }
$version = [regex]::Match((Get-Content (Join-Path $root "Cargo.toml") -Raw), '(?m)^version\s*=\s*"([^"]+)"').Groups[1].Value

function New-Folder([string]$path) { New-Item -ItemType Directory -Force $path | Out-Null }
function Assert-Signed([string]$path) {
  if ((Get-AuthenticodeSignature -LiteralPath $path).Status -eq "NotSigned") { throw "$path is not signed" }
}
function Copy-Programs([string]$source, [string]$arch) {
  $bin = Join-Path $root "target\$($targets[$arch])\release"
  New-Folder $bin
  Copy-Item (Join-Path $source "*.exe") $bin -Force
}

if ($Step -eq "Collect") {
  if (Test-Path $work) { Remove-Item -LiteralPath $work -Recurse -Force }
  New-Folder $uninstaller
  foreach ($arch in "x64", "arm64", "x86") {
    $zip = Join-Path $From "CustomDownloadManager-$version-$arch.zip"
    # As the release: x64 must be there, another processor's failed build is left out.
    if (-not (Test-Path $zip)) { if ($arch -eq "x64") { throw "no $zip" }; continue }
    $unzipped = Join-Path $work "unzipped"
    Expand-Archive -LiteralPath $zip -DestinationPath $unzipped -Force
    $programs = Join-Path $work "programs\$arch"
    New-Folder $programs
    Copy-Item (Join-Path $unzipped "CustomDownloadManager-$version-$arch\*.exe") $programs
    Copy-Programs $programs $arch
    # With no signed uninstaller there yet, Inno Setup writes it to be signed and stops.
    try { & $build -NoBuild -Arch $arch -UninstallerDir $uninstaller }
    catch { Write-Host "expected, the uninstaller is not signed yet: $_" }
  }
  $stubs = @(Get-ChildItem $uninstaller -Filter *.e32)
  if (-not $stubs) { throw "Inno Setup wrote no uninstaller to sign: see its messages above" }
  New-Folder (Join-Path $work "programs\uninstaller")
  # As .exe for SignPath; Package takes the added ending off again.
  $stubs | ForEach-Object { Copy-Item $_.FullName (Join-Path $work "programs\uninstaller\$($_.Name).exe") }
  # The expected failure's exit code would fail the workflow step.
  $global:LASTEXITCODE = 0
}

if ($Step -eq "Package") {
  $signed = Join-Path $work "signed-programs"
  Get-ChildItem $signed -Recurse -File | ForEach-Object { Assert-Signed $_.FullName }
  Get-ChildItem (Join-Path $signed "uninstaller") -Filter *.e32.exe |
    ForEach-Object { Copy-Item $_.FullName (Join-Path $uninstaller $_.BaseName) -Force }
  if (Test-Path $dist) { Remove-Item -LiteralPath $dist -Recurse -Force }
  foreach ($arch in "x64", "arm64", "x86") {
    $programs = Join-Path $signed $arch
    if (-not (Test-Path $programs)) { continue }
    Copy-Programs $programs $arch
    & $build -NoBuild -Arch $arch -UninstallerDir $uninstaller
  }
  New-Folder (Join-Path $work "setup")
  Copy-Item (Join-Path $dist "CustomDownloadManager-$version-setup*.exe") (Join-Path $work "setup")
}

if ($Step -eq "Finish") {
  foreach ($setup in Get-ChildItem (Join-Path $work "setup") -File) {
    $signed = Join-Path $work "signed-setup\$($setup.Name)"
    Assert-Signed $signed
    Copy-Item $signed $dist -Force
  }
  Get-ChildItem $dist -File -Filter "CustomDownloadManager-*" |
    ForEach-Object { "{0}  {1}" -f (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower(), $_.Name } |
    Set-Content -Encoding ascii (Join-Path $dist "SHA256SUMS.txt")
}
