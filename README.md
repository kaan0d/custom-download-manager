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

## Status

Active development continues. Where the fork stands:

- **Engine untouched:** segments, resume, limits and FTP are the upstream code.
- **One design:** every window uses the compact "ink" style (dark and light), with the new
  corner panel for notifications and browser downloads. Menus only took the colours; their old
  fonts and 22 px rows remain.
- **English only:** all other languages, right-to-left layout and the language picker are gone.
- **Removed:** categories, scheduler, batch and link grabber, site rules and file-type capture
  rules (it captures everything), checksums, duplicate dialog, find, properties, themes, Linux
  and macOS, Android, MCP server, the global hotkey, hidden settings, proxy scripts (PAC),
  custom DNS, the crash reporter, rename while downloading, moving unfinished downloads, the
  translation layer, and the fine settings of video (button size, chapter splitting, sound
  language, cookie profile, own yt-dlp config) and torrents (ports, uTP, blocklist, tracker
  lists, upload and seeding limits).
- **Size:** repository 77.3 MB to 13.6 MB, Rust code 207k to 185k lines, 1,930 to 605 files.
- **Not measured:** release exe size, start-up time and memory against the upstream build.
- **Not run since these removals:** the tests and the app itself; the progress window lost its
  Rename row and needs a look.
- **Known gaps:** Firefox e2e not run (not installed); the Edge `feeds` e2e case failed once
  under load and passed on rerun; the light theme was spot-checked, not every window.

## Features

- **Engine:** up to 32 connections per file (128 when unlocked), resume after errors and restarts,
  speed limits, HTTP(S) and FTP(S).
- **One list, one queue:** every download goes to one folder and one queue; when the queue is done
  it can exit the app or turn the computer off.
- **Browser:** extensions for Chromium browsers and Firefox hand downloads and page videos to the
  app.
- **Video and torrents:** video pages through yt-dlp and ffmpeg; BitTorrent and magnet links
  through librqbit.

Browser extension in the stores (upstream listings):
[Firefox](https://addons.mozilla.org/firefox/addon/mister-download-manager/) ·
[Chrome Web Store](https://chromewebstore.google.com/detail/mister-download-manager/ejoleppdfgjdndddcjoehopknmlglojp)
(Edge, Brave, Opera and Vivaldi too).

## Build

Requires Windows and Rust 1.98 or later (the MSVC toolchain). The engine's browser-like connection
builds BoringSSL, which needs CMake, LLVM's libclang and NASM; without them build with
`--no-default-features`.

```
cargo build --release                       # the app and browser host
cargo build -p mdm-app --no-default-features
tools/installer/build.ps1                   # Windows installer and portable zip, target/dist/
```

Browser integration from a build: register the native messaging host with
`target/release/misterdownloadmanager-nmhost --register` (undo with `--unregister`), then load the
`extension/` folder unpacked (Developer mode in `chrome://extensions`).

## Usage

```
cargo run -p mdm-app                                     # the app
cargo run -p mdm-labserver -- --faults "rate=2M"         # local test server
cargo test                                               # tests
cargo clippy --all-targets
node tools/extension/test.mjs                            # extension logic tests
```

## Layout

```
crates/engine      download engine: segments, connections, resume, limits
crates/app         desktop app (egui)
crates/nmhost      browser native messaging host
crates/ipc         app commands, capture rules, extension IDs
crates/tools       yt-dlp, ffmpeg helpers
crates/torrent     BitTorrent (librqbit)
crates/geo         server country lookup (offline IP table)
crates/labserver   HTTP/FTP test server with fault injection
extension/         Chromium and Firefox extension
tools/             installers, CI and test tooling
docs/              ARCHITECTURE.md and the automation API schema
```

## License

GPL-3.0-or-later, as the upstream project. Third-party notices are in
[ATTRIBUTION.md](ATTRIBUTION.md).
