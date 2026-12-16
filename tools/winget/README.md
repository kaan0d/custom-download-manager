# Winget

The package is `Kaan0d.CustomDownloadManager` (per-user Inno Setup installer, x64, ARM64 and x86).

```powershell
tools/winget/make.ps1 -Version 0.10.2     # writes target/winget/0.10.2/ from the release's SHA256SUMS.txt
winget validate --manifest target/winget/0.10.2
```

A release goes into winget by a pull request that adds those three files to
`manifests/k/Kaan0d/CustomDownloadManager/<version>/` in `microsoft/winget-pkgs`, from a fork of
it. The pull request is sent by hand for now; its checks (validation, installing the setup,
Defender) run on their side, and an unsigned setup can take longer to be accepted.
