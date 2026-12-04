---
name: verify
description: How to verify a change to Custom Download Manager for real before it's called done or merged - build, tests, run the app in isolation, the browser add-on in real browsers, the Linux test machine, screenshots, and cleaning up. Use before every commit you call finished, before opening or merging a PR, and in every agent brief ("follow the verify skill").
---

# Verify a change to MDM

Unit tests aren't proof that a feature works. A change is verified when it ran the way a user
runs it, on the systems it touches, and the evidence (numbers, logs, screenshots) is written in
the PR.

## 0. Isolation first

- Work in your own git worktree (`git worktree add <dir> -b <branch> origin/main`), never in a
  checkout someone else is using. Never `git stash` there: the stash list is shared by every
  worktree of the repo.
- A test copy of MDM gets its own data folder and its own download folder:
  `MDM_DATA_DIR=<empty folder>`, and a download folder of its
  own. Never run tests against an installed MDM, a real user's list, Downloads or clipboard.
- Outside contributors' code runs only in CI or on the Linux test machine, never on a
  maintainer's own computer.
- Tests and test copies listen on `127.0.0.1` only, never on `0.0.0.0`, `::` or a network
  address: on Windows, a program listening there makes the firewall ask, in a window over the
  user's work.

## 1. Cheap checks (before any push)

```
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test -p <every crate the diff touches>
python tools/i18n/extract.py            # after any new user-visible text; then translate
python tools/extension/locales.py       # after any add-on text; git diff --exit-code -- extension/_locales
node tools/extension/test.mjs           # any change under extension/
```

A test that fails now and then is a bug: never rerun it until it passes, never add a sleep or
skip it. Find why, or delete it and say why in the PR.

## 2. Run it for real

Pick what the diff touches:

| The change touches | Run |
|---|---|
| the engine, protocols, errors | `cargo run -p mdm-labserver -- --faults "<fault>"` (GET / lists them) and a real download through it in the app's window |
| a window, a dialog, a theme | the app with `MDM_DATA_DIR`, the window opened with `/show <window>` (as `tools/shots/make.py` does), in light and dark, a long language (de) and right to left (ar), at more than one interface size; Classic and a theme that draws its own title bar |
| the browser add-on | `tools/extension/pack.ps1`, then `node tools/extension/e2e.mjs <browsers> --only=<cases>` (real headless browsers, their own profiles, free ports); add a case for the new behaviour. Beside another run: its own `E2E_WORK`, `E2E_HOST_NAME` and `CARGO_TARGET_DIR` |
| videos, live streams | a local stream (ffmpeg to HLS, a local http server) through the real yt-dlp and ffmpeg |
| the website | `python tools/website/build.py --serve`, checked at phone width and desktop |
| anything the window runs (a frame, a window, a command it handles) | a debug build logs each file call the window thread makes after its first frame (`disk watch: the window thread made a file call`, Windows); `MDM_TEST_SLOW_DISK=1500 MDM_TEST_FRAME_STATS=1` in an off-screen copy makes every file call slow and logs the frames' times; `cargo test -p mdm-app --test disk_beside_window -- --ignored` |
| the website's lightbox or dialogs (`website/vitrine/`) | they are Vitrine: change them upstream ([anefzaoui/vitrine](https://github.com/anefzaoui/vitrine), [anefzaoui/vitrine-modal](https://github.com/anefzaoui/vitrine-modal)), where `node test/e2e.mjs` runs them in Chromium and Firefox; then `python tools/website/vitrine.py fetch --lightbox=<sha> --modal=<sha>` and the built site in both browsers |

Write down what you ran and what you saw: commands, numbers, log lines, before and after.

## 3. Screenshots

Every visible change: before and after, light and dark, de and ar, phone width for the website.
Neutral test file names and folders, no other download manager's artwork. They go on the
`pr-shots` branch as `<pr>/<name>.png`, embedded in the PR from
`raw.githubusercontent.com/anefzaoui/misterdownloadmanager/pr-shots/`. A change with nothing to
see shows its proof (tables, logs) instead and says so.

## 4. Say what was and wasn't verified

The PR body ends its verification part with two lines:

```
Verified: <how: real window / e2e in Chrome, Firefox / Linux test machine / labserver / tests only>
Not verified: <what wasn't: an OS, a setup, a screen reader, a real site> (or "nothing left")
```

## 5. Three strikes

If the same check fails three rounds in a row, stop: report what you tried, what you saw and
what you think is wrong, and ask. No fourth blind attempt.

One build folder per worktree: never point two worktrees at the same `CARGO_TARGET_DIR`. Cargo
reuses the app's build script from the other worktree, and the build then packs that worktree's
translation catalogs (screenshots in other languages come out stale or in English).

## 6. Clean up

Quit every MDM you started properly (`/exit`, File → Exit), close the browsers and windows you
opened, stop lab servers and stray ffmpeg/yt-dlp, release any lock you took, delete your build's
`target/` folder when done (keep the worktree), and leave the test machine as you found it.
