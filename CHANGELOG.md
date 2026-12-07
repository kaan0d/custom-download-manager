# Changelog

Each release's notes on GitHub come from its section here (`## [X.Y.Z]`, see
`.github/workflows/release.yml`). The history before this fork is Mister Download Manager's, in
its own repository.

## [Unreleased]

### Changed

- **A simpler app.** One language (English), Windows only, one browser extension for Chromium
  browsers that is loaded unpacked (Developer mode, Load unpacked).
- **App and extension share one look:** warm anthracite, one amber, Segoe UI, filter chips over
  the download list and a menu behind each row's three dots.
- **The native host is named `com.customdownloadmanager.host`.** Run Set it up once after the update.

### Removed

- Checking for and installing CDM's own updates.
- Firefox, Safari, the browser stores' listings, macOS, Linux and Android, the MCP server, the
  global hotkey, hidden settings, proxy scripts (PAC), custom DNS, the crash reporter, rename
  while downloading, moving unfinished downloads, the translation layer, and the fine settings of
  video and torrents.
