# Commands

- Build/run/test: prefix `RUSTUP_TOOLCHAIN=stable` if rustup has no default.
- `cargo test --all-targets` — 40 tests (baseline before fixtures step: 38). Headless egui frames use `Context::run_ui`; clear `FullOutput::textures_delta` each frame or epaint panics.
- `cargo check --all-targets` — 0 warnings (baseline).
- `cargo clippy --all-targets` — 3 warnings, all pre-existing: `state/ui_state.rs:35,37` (field_reassign_with_default), `ui/left_library.rs:155` (manual_clamp), `widgets/chrome.rs:188` (collapsible_if). Do not "fix" them outside their step.
- `cargo fmt --check` — repo is NOT rustfmt-clean (17 files with deviations). Only new/rewritten files must be clean; never run repo-wide `cargo fmt`.
- `cargo run` — native window with the default `demo` dataset; `cargo run -- --fixture <name>` (`demo`, `empty`, `clips-with-gaps`, `short-clips`, `mixed-media`); `cargo run -- --list-fixtures` prints the list.
- Screenshot of the running window (Wayland/KDE): `spectacle -b -n -a -o /tmp/opencut-shot.png` (`-a` = active window). Pixel compare: `compare -metric AE -fuzz 3% before.png after.png diff.png`; the live clock in the top bar is the only expected difference.
