# Verifying a change

Unit tests are not proof that a feature works. A change is verified when it ran the way a user
runs it, and the evidence (numbers, logs, screenshots) is written in the PR.

## Isolation first

- A test copy of CDM gets its own data folder (`CDM_DATA_DIR=<empty folder>`) and its own download
  folder. Never test against an installed CDM, a real list, Downloads or the clipboard.
- Test copies and test servers listen on `127.0.0.1` only, so the Windows firewall does not ask.

## Cheap checks, before any push

```
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test -p <every crate the diff touches>
node extension/test/test.mjs                    # changes under extension/
python -m unittest discover -s tools/ci/tests    # new, moved or removed files
```

Add `--no-default-features` to the cargo commands if CMake, libclang and NASM are not installed.

A test that fails now and then is a bug. Do not rerun it until it passes, add a sleep or skip it:
find why, or delete it and say why in the PR.

## Run it for real

| The change touches | Run |
|---|---|
| engine, protocols, errors | `cargo run -p cdm-labserver -- --faults "<fault>"` (GET / lists them) and a real download through it in the app. `tools/dev/labserver-log.ps1` summarizes the server's request log. |
| a window, dialog or theme | the app with `CDM_DATA_DIR`, the window opened with `/show <window>`, captured with `tools/dev/screenshot.ps1`, light and dark, at more than one interface size |
| the browser extension | `extension/pack.ps1`, then `node extension/test/e2e.mjs <browsers> --only=<cases>`; add a case for new behavior. Beside a registered CDM, set `E2E_HOST_NAME=com.cdm.sometest` |
| videos, live streams | a local HLS stream through the real yt-dlp and ffmpeg |
| mouse or keyboard handling in the main window | `cargo test -p cdm-app --test real_input -- --ignored` (posted window messages, read back through UI Automation) |
| work on the window thread (a menu command, window or card that reads or writes a file, runs a program or waits on the network) | do it on a thread of its own, add the window to the list in `crates/app/tests/disk_beside_window.rs`, then `cargo test -p cdm-app --test disk_beside_window -- --ignored` |
| handover to a hidden window | `cargo test -p cdm-app --test handoff_hidden -- --ignored` |
| startup, exit, tray, handover between copies | `cargo test -p cdm-app --test '*' -- --ignored --test-threads=1` (about 5 minutes; opens windows off screen) |

## Report

Every visible change shows before and after, light and dark, with neutral test names and folders.
The PR ends with two lines:

```
Verified: <real window / e2e in Chrome / labserver / tests only>
Not verified: <what was not, or "nothing left">
```

If the same check fails three times in a row, stop and report what you tried and saw.

## Clean up

Quit every CDM you started (`/exit`), close test browsers, and stop test servers and stray
ffmpeg or yt-dlp processes.
