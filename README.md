<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="art/logo/logo-white.svg">
    <img src="art/logo/logo.svg" alt="Custom Download Manager logo: a top hat over a mustache" width="128">
  </picture>
</p>

# Custom Download Manager

A simplified fork of [Mister Download Manager](https://github.com/anefzaoui/misterdownloadmanager):
a fast, segmented download manager for Windows, in Rust (egui). The goal is a
smaller, friendlier app that keeps the original engine's download speed and reliability.

Download: [latest release](https://github.com/kaan0d/custom-download-manager/releases/latest). See the [Code signing policy](#code-signing-policy).

## Features

- **Engine:** up to 32 connections per file (128 when unlocked), resume after errors and restarts,
  one speed limit for all downloads together and an own limit per download under it, shared
  fairly, HTTP(S) and FTP(S).
- **One list, one queue:** every download goes to one folder and one queue; the queue or one
  download can start after a delay, and when all downloads finish CDM can exit, sleep or turn the computer off (once, after a cancellable countdown). A type filter (Video, Music, Documents, Programs,
  Compressed, Other) narrows the list. Type or paste a link into the search box and press Enter, or use Add link
  for the clipboard's links; a video page's link opens Download video. A double-click opens a
  download's own window.
- **Browser:** an extension for Chromium browsers hands downloads and page videos to the
  app. Files under a chosen size can stay with the browser, and downloads can start without asking.
- **Video and torrents:** video pages through yt-dlp and ffmpeg; BitTorrent and magnet links
  through librqbit.
- **Updates:** the app says when GitHub has a newer release. An installed copy's Update downloads
  the setup, checks it against the release's SHA256SUMS.txt and runs it; portable and zip copies
  open the release page. Nothing is installed without pressing Update.

## Build

Requires Windows and Rust 1.98 or later (the MSVC toolchain). The engine's browser-like connection
builds BoringSSL, which needs CMake, LLVM's libclang and NASM; without them build with
`--no-default-features`.

```
cargo build --release                       # the app and browser host
cargo build -p cdm-app --no-default-features
tools/installer/build.ps1                   # Windows installer and portable zip, target/dist/
```

Browser integration from a build: run `tools/extension/pack.ps1`, register the native messaging host
with `target/release/customdownloadmanager-nmhost --register` (undo with `--unregister`), then turn on
Developer mode in `chrome://extensions` and use **Load unpacked** on `target/extension/chromium`.
The Chrome Web Store package is `target/extension/cdm-chromium-store.zip`; see
[docs/CHROME-WEB-STORE.md](docs/CHROME-WEB-STORE.md).

## Usage

```
cargo run -p cdm-app                                     # the app
cargo run -p cdm-labserver -- --faults "rate=2M"         # local test server
cargo test                                               # tests
cargo clippy --all-targets
node tools/extension/test.mjs                            # extension logic tests
```

Before a change is called done, follow [docs/VERIFY.md](docs/VERIFY.md).

## Layout

```
crates/engine      download engine: segments, connections, resume, limits
crates/app         desktop app (egui)
crates/nmhost      browser native messaging host
crates/ipc         app commands, capture rules, extension IDs
crates/tools       yt-dlp, ffmpeg helpers
crates/torrent     BitTorrent (librqbit)
crates/labserver   HTTP/FTP test server with fault injection
extension/         Chromium extension
art/               logo sources
tools/ci           which crates a change needs CI to test
tools/dev          screenshot and log scripts, run by hand
tools/extension    extension packing, unit and end-to-end tests
tools/ffmpeg       CDM's own ffmpeg build
tools/installer    Windows installer and portable zip
docs/              architecture, verification, code signing, Chrome Web Store, automation API schema
```

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by
[SignPath Foundation](https://signpath.org). Signing starts once SignPath Foundation approves the
project; releases published before that are unsigned.

- **Committers and reviewers:** [kaan0d](https://github.com/kaan0d)
- **Approvers:** [kaan0d](https://github.com/kaan0d)
- **Privacy policy:** [Privacy](#privacy)

Only programs built by this repository's release workflow from its source are signed, and each
signing request is approved by hand.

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

The browser extension hands the app a download's address, cookies and headers on this computer.
Third parties' policies: [GitHub](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement),
[Node.js (OpenJS Foundation)](https://privacy-policy.openjsf.org/), and those of the sites,
trackers and peers you download from.

## License

GPL-3.0-or-later, as the upstream project. Third-party notices are in
[ATTRIBUTION.md](ATTRIBUTION.md).
