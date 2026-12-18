<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/logo/logo-white.svg">
    <img src="docs/images/logo/logo.svg" alt="Custom Download Manager logo: a top hat over a mustache" width="128">
  </picture>
</p>

<h1 align="center">Custom Download Manager</h1>

<p align="center">
  <b>A plain, modern download manager for Windows.</b><br>
  For anyone tired of cluttered, dated download managers: one clean list, light and dark theme, many connections per file, resume. Free, open source, no ads, no account, no tracking.
</p>

> **Archived.** This project is no longer developed. The last release is [v0.10.3](https://github.com/kaan0d/custom-download-manager/releases/tag/v0.10.3); it keeps working, but there are no more fixes or answers to issues. The code stays here to read and fork under the GPL-3.0.

<p align="center">
  <a href="https://github.com/kaan0d/custom-download-manager/releases/latest"><img src="https://img.shields.io/github/v/release/kaan0d/custom-download-manager?style=for-the-badge&label=Download&color=e8890c" alt="Download the latest release"></a>
</p>

<p align="center">
  <img src="docs/images/demo.gif" alt="Downloads running in the app, and the browser button that sends a video to it" width="900">
</p>

| Dark | Light |
|---|---|
| ![The download list in the dark theme](docs/images/app-dark.png) | ![The download list in the light theme](docs/images/app-light.png) |

Get the setup or the portable zip from the [latest release](https://github.com/kaan0d/custom-download-manager/releases/latest),
and the browser extension from the [Chrome Web Store](https://chromewebstore.google.com/detail/hjgmhnockeogapagnokmmfeamghhjkgf).

Built in Rust (egui) as a simplified fork of
[Mister Download Manager](https://github.com/anefzaoui/misterdownloadmanager).
Windows SmartScreen may warn on the first run (More info → Run anyway): the certificate
that stops this costs a yearly fee, and I would rather not pay it for a free app.

## Features

- **Engine:** up to 32 connections per file (128 when unlocked), resume after errors and restarts,
  one speed limit for all downloads together and an own limit per download under it, shared
  fairly, HTTP(S) and FTP(S).
- **One list, one queue:** every download goes to one folder and one queue; the queue or one
  download can start after a delay, and when all downloads finish CDM can exit, sleep or turn the computer off (once, after a cancellable countdown). A type filter (Video, Music, Documents, Programs,
  Compressed, Other) narrows the list. Add link takes a link or the clipboard's links, File has magnet links and video pages; a video page's link opens Download video. A double-click on a
  finished download opens its file, its folder or its details, as Options says; a folder button on the row opens its folder.
- **Browser:** [an extension](https://chromewebstore.google.com/detail/hjgmhnockeogapagnokmmfeamghhjkgf) for Chromium browsers hands downloads and page videos to the
  app. Files under a chosen size can stay with the browser, and downloads can start without asking.
- **Video and torrents:** video pages through yt-dlp and ffmpeg; BitTorrent and magnet links
  through librqbit.
- **Updates:** the app says when GitHub has a newer release. An installed copy's Update downloads
  the setup, checks it against the release's SHA256SUMS.txt and runs it; portable and zip copies
  open the release page. Nothing is installed without pressing Update.
- **Release checks:** every release file is attested as built by this repository's workflow (`gh attestation verify <file> --repo kaan0d/custom-download-manager`), and a CycloneDX list of the crates inside (`-sbom.cdx.json`) comes with it.

## Build

Requires Windows and Rust 1.98 or later (the MSVC toolchain). The engine's browser-like connection
builds BoringSSL, which needs CMake, LLVM's libclang and NASM; without them build with
`--no-default-features`.

```
cargo build --release                       # the app and browser host
cargo build -p cdm-app --no-default-features
tools/installer/build.ps1                   # Windows installer and portable zip, target/dist/
```

Browser integration from a build: run `extension/pack.ps1`, register the native messaging host
with `target/release/customdownloadmanager-nmhost --register` (undo with `--unregister`), then turn on
Developer mode in `chrome://extensions` and use **Load unpacked** on `target/extension/chromium`.
The Chrome Web Store package is `target/extension/custom-download-manager-<version>-extension-store.zip`.

## Usage

```
cargo run -p cdm-app                                     # the app
cargo run -p cdm-labserver -- --faults "rate=2M"         # local test server
cargo test                                               # tests
cargo clippy --all-targets
node extension/test/test.mjs                            # extension logic tests
```

Before a change is called done, follow [docs/VERIFY.md](docs/VERIFY.md).

Problems with the app or the browser button: [docs/FAQ.md](docs/FAQ.md).

## Layout

```
crates/engine      download engine: segments, connections, resume, limits
crates/app         desktop app (egui)
crates/nmhost      browser native messaging host
crates/ipc         app commands, capture rules, extension IDs
crates/tools       yt-dlp, ffmpeg helpers
crates/torrent     BitTorrent (librqbit)
crates/labserver   HTTP/FTP test server with fault injection
extension/         Chromium extension, its packing script and tests
tools/ci           which crates a change needs CI to test
tools/dev          screenshot and log scripts, run by hand
tools/ffmpeg       CDM's own ffmpeg build
tools/installer    Windows installer and portable zip
docs/              architecture, verification
```

## Privacy

CDM has no account, telemetry or crash upload. It connects to other computers for what you ask it
to download, and on its own only for:

- **New version check:** asks github.com at startup; off in Options → General. The setup is
  downloaded only when you press Update.
- **Helper updates:** once you have CDM install yt-dlp, ffmpeg or Node.js, it checks github.com and
  nodejs.org for newer ones and installs them; off in the Helpers window.
- **Torrents:** while one downloads or is shared, CDM talks to its trackers and peers (who see your
  IP address and get pieces from you), public DHT nodes (libtorrent.org, transmissionbt.com,
  bittorrent.com, utorrent.com) and the local network. It asks the router (UPnP) to open a port only
  if you turn that on in Options → Torrents; sharing after a download finishes is off until you
  turn it on there too.

The browser extension hands the app a download's address, page title, cookies and headers, only
to the app on this computer (native messaging). To find the videos and files a page plays, it
reads that page's addresses and media elements and may ask the page's own server about a file, as
the browser would. It keeps its settings in the browser's storage, sends nothing to its author or
any third party, and has no analytics.
Third parties' policies: [GitHub](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement),
[Node.js (OpenJS Foundation)](https://privacy-policy.openjsf.org/), and those of the sites,
trackers and peers you download from.

## License

GPL-3.0-or-later, as the upstream project. Third-party notices are in
[ATTRIBUTION.md](ATTRIBUTION.md).

CDM downloads what you ask it to. You are responsible for having the right to download it and for
following the terms of the sites you use it on. It comes with no warranty (see the licence).
