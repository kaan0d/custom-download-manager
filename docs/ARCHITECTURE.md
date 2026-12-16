# Architecture

How the app's pieces fit together.

## Crates

| Path | Crate | Role |
|---|---|---|
| `crates/engine` | `cdm-engine` | Downloads one file over HTTP(S) or FTP(S): probe, segment planner, connection workers, resume state, per-host limits, speed limiter, checksums |
| `crates/app` | `cdm-app` | The desktop app (`customdownloadmanager.exe`, egui): list, one queue, dialogs, tray, settings |
| `crates/nmhost` | `cdm-nmhost` | The browser's native messaging host: takes captured downloads from the extension and hands them to the app |
| `crates/ipc` | `cdm-ipc` | The single-instance channel (a token-protected local socket), the data folder, and the capture rules shared by the app and the host |
| `crates/tools` | `cdm-tools` | Video pages through yt-dlp and ffmpeg (run as separate programs); each runs in a folder it can write, also its TEMP (`workdir.rs`) |
| `crates/torrent` | `cdm-torrent` | BitTorrent and magnet links through librqbit |
| `crates/labserver` | `cdm-labserver` | An HTTP Range server with a request log and fault injection, and an FTP/FTPS server with its own faults, for tests and benchmarks |
| `extension/` | — | The Chromium (MV3) extension, loaded unpacked |
| `docs/` | — | This file and the verification guide |

Dependencies point inward: `app` and `nmhost` use `engine` and `ipc`; the engine knows
nothing of the UI. The app sees the engine only through its events (progress, segment table
snapshots, finished, failed).

## Engine

```
Download
 ├─ probe()              size, resumable?, validators (ETag / Last-Modified), file name
 ├─ Planner (pure)       segment table: when a connection is free, the part that would finish
 │                       last is split by speed (planner.rs, tested by simulation)
 ├─ Worker × N           one HTTP/1.1 connection each, reused across segments; slow ones
 │                       are dropped and their part re-split
 │    └─ writes at its offset into <name>.cdm.part (created sparse)
 ├─ HostLimits           learns how many connections each server accepts
 ├─ Limiter (shared)     per-download and global token buckets
 ├─ State                segment table saved atomically (craft-atomic) for crash-safe resume
 └─ events → channel     Progress, Done, Failed
```

When every segment is done, the part file is checked against the expected size and renamed into
place.

An answer with no size and no ranges goes on one connection, written in order (`single_stream`),
and may never end (an internet radio, a camera feed: `Snapshot::endless`). `Download::keep` ends
it where it is, and what arrived is finished as if the server had ended it there (#1780); only
the download window's Stop and keep calls it (`App::keep_by_hand`, `Job::keep`). Every other
stop cancels it, as any download a server can't resume.

A download's first request (`get`) follows redirects and the pages that lead on to a file by
themselves (a waiting page's refresh). Sites whose links aren't the file's address have a module
in `sites/` (Google Drive: `sites/gdrive.rs`; Gofile: `sites/gofile.rs`; MediaFire: `sites/mediafire.rs`; Rapidgator:
`sites/rapidgator.rs`; LuluStream: `sites/lulustream.rs`; WeTransfer:
`sites/wetransfer.rs`): it turns the link into the file's
address, reads the site's own pages (a confirmation form, a download button, an error page),
names its refusals (`Error::Refused`) and,
where the file's addresses expire, the page that gives a fresh one (`sites::origin`, asked again
when a connection meets an expired address, at most once per expiry and never again at once for
an address it then refused; Rapidgator's page is the browser's tab the download came from,
`Options::page`), with pure functions tested without a network. A page whose file comes only once
its form is sent back (LuluStream's quality page) says so with `PageSays::Form`: `get` posts that
form's fields (`application/x-www-form-urlencoded`) with its next request only and reads the
answer as a page; a site that answers with its form again is posted again after a short, growing
pause (`FORM_REPOST_PAUSE`), up to `MAX_FORM_POSTS`, and then refuses in the site's name
(`sites::form_refused`). The lab server
plays such a site on its real host names for the end-to-end tests (`labserver/src/drive.rs`,
`labserver/src/mediafire.rs`, `labserver/src/rapidgator.rs`, `labserver/src/lulustream.rs`).

FTP and FTPS (`ftp.rs`) go through the same planner, workers and state: a segment is `REST` +
`RETR` on a control session instead of a ranged `GET`, `SIZE` and `MDTM` stand in for the
headers, and sessions are pooled per download and reused between segments.

## App

One egui window, plus one immediate viewport (a window of its own) per dialog. The main window
publishes where it is each frame, and a dialog opens centred over it, on its screen
(`dialogs.rs`). `app.rs` (its methods in `app/`, one file for each job) holds the state
(downloads, the queue, settings, the list's selection)
and turns button, menu, key and IPC commands into actions. Each dialog is its own module and
returns an `Outcome` (open, closed, done with a value). The log names every window as it opens and
closes; the window tests and scripts wait for those lines. `update.rs` asks GitHub's releases for
a newer version at startup (not from a test copy) and from Options. On a copy the setup installed
(its `unins000.exe` beside the exe, no portable `data` folder), Update downloads this processor's
setup over HTTPS from GitHub, refuses it unless the release's SHA256SUMS.txt lists it with the
same SHA-256, and runs it from TEMP with no window (`/VERYSILENT /RELAUNCH`); the setup asks CDM
to quit, replaces the files and starts the new version. It stops without touching CDM if CDM does
not quit within 30 s, and starts the old CDM again if it fails afterwards (cdm.iss); the data
folder's `update-pending` file makes the next start say the update failed (`update::failed_earlier`). `CDM_TEST_UPDATE_BASE` points the version check and the download at a test server (labserver's
fake GitHub, `/gh/web`) in an off-screen test copy only, and `/show update-now` presses Update there. The setup is waited for on a thread of its own: the runtime waits for its blocking tasks as CDM ends, so a task waiting for the setup would hold CDM open while the setup waits for CDM.

Windows API calls are confined to the `win32` module (`win32.rs` and `win32/`, split by
subject); every other file is safe Rust. The window thread never touches the disk: file work runs beside it, and `diskwatch.rs` logs a call that does.

### Look

`ink.rs` holds the colours and controls of the current design (warm anthracite or paper, one
amber): chips, buttons, toggles, and the Options cards with their line icons. Menus, tooltips,
scroll bars and drawn title bars use the same colours. Options picks dark, light or the system's
mode.

Fonts come from Windows' Fonts folder (`theme.rs`). Text in a script the interface font lacks (a
file name, a page title) gets its font the first time it shows: from CDM's lists of the system's
fonts for each script, then from DirectWrite's own fallback. Latin, Greek, Cyrillic and
single-codepoint CJK text is drawn by DirectWrite (`win32.rs`, through egui's glyph rasterizer
hook).

The icons before file names (`fileicons.rs`) are the Windows shell's, looked up once per type and
size on a background thread.

### Drawing

The windows are drawn with Direct3D 12 through eframe's wgpu, or with OpenGL (`renderer.rs`).
When one can't start, the other is tried, and a failed or lost device is remembered with its
reason. `/renderer` or `CDM_RENDERER` picks one for testing.

### Data

The download list and settings are saved atomically to the data folder (`downloads.json`):
`%APPDATA%\customdownloadmanager\`, a `data` folder beside a portable
copy, or `CDM_DATA_DIR` (`cdm_ipc::data_dir`). The browser host reads the same file for the
capture rules, so a change in Options applies to the next captured download.

## Browser integration

```
page ──► extension ──native messaging──► cdm-nmhost ──ipc──► app
```

The extension asks the host whether this browser's downloads are taken (every file type, from
every site), and cancels the browser's download only after the app has accepted it; otherwise the
browser keeps it, and the extension says why. The host also leaves a file smaller than the size set
in Options to the browser (not a `.torrent`, an unknown size, or an explicit request).

A message to the host is at most 1 MB (`cdm_ipc::MAX_MESSAGE`); the host refuses more, and the
browser lets a host answer no more than that either.

The toolbar button's popup lists CDM's newest downloads (#1496). While it is open,
`background.js` keeps one native port to the host (`connectNative`: one helper process, not one
per question) and asks every second `{"recent": …}`; the host asks the running app
(`cdm_ipc::RecentAsk`), which answers with `cdm_ipc::api::RecentAnswer`: the newest downloads
that match the filter, the counts of each filter, and the system's icons for the
file types the popup lacks (`fileicons.rs`, PNG `data:` addresses, each type once per size), the
whole within 512 KB. The popup's buttons send `{"downloadAct": …}` (`cdm_ipc::RecentAct`): the
app opens the file or its folder, puts the file on the clipboard or opens the share sheet
(`fileclip.rs`, the system's calls in `win32.rs`). Neither question starts the
app. The toolbar button's count of running downloads comes from the same answers, watched while
any runs.

The host serves only the app's own extension. Its ID is in one place, `cdm_ipc::extension`
(`crates/ipc/src/extension.rs`): the unpacked copy's (`UNPACKED_ID`, from the manifest's public
key) and the Chrome Web Store's (`STORE_ID`). The host writes each Chromium browser's manifest with
both, and the app's extension window opens the store page. The setup and the portable zip carry no
extension; the unpacked one is a release download.

## librqbit fork

BitTorrent comes from librqbit, taken through `[patch.crates-io]` in the root `Cargo.toml` from
`kaan0d/rqbit` at one pinned commit. The fork carries what CDM needs and upstream (`ikatson/rqbit`)
does not have yet: per-torrent rate limits, one bind address, CDM's TLS setup for its HTTP clients,
a peer filter, and several upstream fixes taken early. The comment above the patch lists each one by
branch and issue. To move to a newer upstream, rebase those branches, push, and change the `rev` of
every `librqbit*` line to the same new commit.

## Texts

The UI is English only: its texts are plain string literals in the source. File names and page
titles in any script are drawn. `crates/app/assets/languages.tsv` names the
sound languages of a video.

## Tests

`cargo test` runs unit tests and end-to-end downloads against `cdm-labserver` with injected
faults (slow, dropped and refused connections, servers without ranges, changing files). Tests that
open windows are ignored by default (`cargo test -p cdm-app --test '*' -- --ignored
--test-threads=1`). The extension has `extension/test/test.mjs` (fake browser APIs) and
`e2e.mjs` (real headless browsers). See [VERIFY.md](VERIFY.md).
