# Custom Download Manager — agent guide

Custom Download Manager is a simplified fork of Mister Download Manager (MDM): a download
manager for Windows, Linux and macOS in Rust (egui + storytold craft-libs). The code, crates
(`mdm-*`) and programs (`misterdownloadmanager*`) keep the upstream names; "MDM" below means
this app. Start by reading [README.md](README.md) and [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Rules

1. **Clean room.** MDM contains no code, binaries, artwork, icons, sounds or text from
   Internet Download Manager or any other download manager. Never disassemble, decompile,
   debug-attach or patch any IDM file, and never bypass its licensing or trial. Behaviour is
   learned only from public documentation, screenshots and black-box use of a licensed copy.
2. Every user-visible text goes through `crate::i18n`; run `python tools/i18n/extract.py`
   after adding one.
3. Windows-only calls live in `crates/app/src/win32.rs`, their Linux and macOS counterparts in
   `unix.rs`; the rest of the workspace
   is safe, portable Rust (`unsafe_code = "deny"`). A feature works on every system, or says why
   it can't (`cfg` with a comment).
4. Fix root causes, keep data contracts aligned between producers and consumers, and verify the
   whole system end to end after each change. How: the `verify` skill (`.claude/skills/verify`).
   Every PR says `Verified:` and `Not verified:`.
5. Every PR description shows what it changed in screenshots, as many as it takes: each changed
   window and state, before and after, light and dark, a long language (de) and right to left (ar).
   The images live on the `pr-shots` branch (`<pr>/<name>.png`, never
   merged) and are embedded from `raw.githubusercontent.com/kaan0d/custom-download-manager/pr-shots/`.
   Neutral test folders in shots, no IDM artwork. A change with nothing to see shows its proof
   (tables, logs) instead and says so.

## Commands

- `cargo build` / `cargo test` / `cargo clippy --all-targets` / `cargo fmt --all` — workspace.
- `tools/dev/check-cross.ps1` — clippy for Linux and macOS from Windows (needs Zig, see the
  script); `node tools/extension/e2e.mjs` — the extension in real headless browsers.
- `cargo run -p mdm-labserver -- --faults "rate=2M"` — test server (GET / lists the faults).
- `cargo run -p mdm-app -- --cli get <url> -o <dir>` — headless download with progress (the
  app's program runs the command line; `misterdownloadmanager-cli` is only its launcher).
- `tools/extension/pack.ps1` — build the extension for Chromium and Firefox into
  `target/extension/`; `node tools/extension/test.mjs` — its logic against fake browser APIs.
- `tools/installer/build.ps1` — the Windows installer and portable zip into `target/dist/`.
- `tools/installer/build-linux.sh` / `build-macos.sh` — the Linux (AppImage, tar.gz, .deb, .rpm)
  and the experimental macOS (.dmg) downloads; run by `release.yml` on GitHub's runners.
- Windows: if `cargo` isn't on PATH in an old shell, prefix
  `$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"`.

## Maintainer notes

The maintainer's private notes, when present, add to these rules:

@notes/CLAUDE.private.md
