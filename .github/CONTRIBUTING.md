# Contributing

Bug reports and small, focused pull requests are welcome. For an idea, start a
[discussion](https://github.com/kaan0d/custom-download-manager/discussions) first: CDM is meant to
stay a simple download manager, and some features are left out on purpose.

- **Clean room.** CDM contains nothing from Internet Download Manager or any other download manager:
  no code, artwork, icons, sounds or text, and no disassembly or debugging of their programs.
  Behaviour is learned only from public documentation and black-box use of a licensed copy.
- **Build and test.** `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings` and
  `cargo fmt --all`; the commands and the checks for each kind of change are in
  [docs/VERIFY.md](../docs/VERIFY.md). The code is laid out in [docs/ARCHITECTURE.md](../docs/ARCHITECTURE.md).
- **Windows only.** Windows API calls live in the `win32` module; the rest is safe Rust.
- **Pull request.** Say what you verified and what you did not. A change you can see in the app comes
  with before and after pictures, light and dark.
- **Commits.** A short summary line that says what changed, and two or three sentences on why.
