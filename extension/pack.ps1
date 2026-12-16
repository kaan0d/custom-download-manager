# Builds the browser extension from extension/ for Chromium browsers (Chrome, Edge, Brave, Opera,
# Vivaldi): target/extension/chromium/, loaded unpacked (Developer mode, Load unpacked), and
# target/extension/custom-download-manager-<version>-extension.zip, the same folder zipped (the
# release's download), and custom-download-manager-<version>-extension-store.zip for the Chrome
# Web Store: the same without the
# manifest's "key", which the store refuses (it gives the extension its own ID).
# The manifest gets the app's version (Cargo.toml), so an extension and its app always match.
$ErrorActionPreference = "Stop"
$src = $PSScriptRoot
$root = Split-Path -Parent $src
# Joined part by part: .NET (the zip below) takes a backslash literally on other systems.
$out = Join-Path (Join-Path $root "target") "extension"
$cargo = Get-Content (Join-Path $root "Cargo.toml") -Raw
$version = [regex]::Match($cargo, '(?m)^version\s*=\s*"([^"]+)"').Groups[1].Value
if (-not $version) { throw "no version in Cargo.toml" }
# Browsers take one to four dot-separated numbers only (no "-rc.1").
if ($version -notmatch '^\d+(\.\d+){0,3}$') { throw "version ${version}: browsers take only numbers like 1.2.3" }
$dir = Join-Path $out "chromium"
if (Test-Path $dir) { Remove-Item -LiteralPath $dir -Recurse -Force }
New-Item -ItemType Directory -Force $dir | Out-Null
# The background part; the download button over videos and the Alt-click watcher (content
# scripts in every page); the toolbar button's popup (its shared pieces, its Downloads tab).
foreach ($f in "background.js", "video.js", "page.js", "popup.html", "popup.css", "popup.js", "popup-ui.js", "popup-downloads.js") {
  Copy-Item (Join-Path $src $f) $dir
}
Copy-Item (Join-Path $src "icons") (Join-Path $dir "icons") -Recurse
# Inter (OFL), the interface font, Latin subset.
Copy-Item (Join-Path $src "fonts") (Join-Path $dir "fonts") -Recurse
# Its texts (English).
Copy-Item (Join-Path $src "_locales") (Join-Path $dir "_locales") -Recurse
$json = Get-Content (Join-Path $src "manifest.json") -Raw
# The first "version" only (the manifest's own).
$json = ([regex]'("version"\s*:\s*)"[^"]*"').Replace($json, "`${1}`"$version`"", 1)
[IO.File]::WriteAllText((Join-Path $dir "manifest.json"), $json, (New-Object Text.UTF8Encoding $false))
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
# A zip of the folder with manifest.json at its root; entries are named with "/" as zip
# requires. $manifest: that file's text instead of the folder's.
function New-Zip([string]$zip, [string]$manifest) {
  $full = (Resolve-Path $dir).Path
  if (Test-Path $zip) { Remove-Item -LiteralPath $zip -Force }
  $archive = [System.IO.Compression.ZipFile]::Open($zip, [System.IO.Compression.ZipArchiveMode]::Create)
  try {
    foreach ($f in Get-ChildItem -LiteralPath $full -Recurse -File | Sort-Object FullName) {
      $name = $f.FullName.Substring($full.Length).TrimStart('\', '/').Replace('\', '/')
      if ($manifest -and $name -eq "manifest.json") {
        $w = New-Object IO.StreamWriter ($archive.CreateEntry($name).Open()), (New-Object Text.UTF8Encoding $false)
        try { $w.Write($manifest) } finally { $w.Dispose() }
      } else {
        [void][System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $f.FullName, $name)
      }
    }
  } finally { $archive.Dispose() }
}
$name = "custom-download-manager-$version-extension"
New-Zip (Join-Path $out "$name.zip") ""
# The store's: no "key" line.
$store = ([regex]'(?m)^\s*"key"\s*:\s*"[^"]*",\s*').Replace($json, "", 1)
if ($store -match '"key"') { throw "the manifest's key is still in the store's package" }
New-Zip (Join-Path $out "$name-store.zip") $store
"built $out (chromium, $name.zip, $name-store.zip; version $version)"
