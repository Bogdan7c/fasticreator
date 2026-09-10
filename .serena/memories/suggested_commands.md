# Commands

- Build/run/test: prefix `RUSTUP_TOOLCHAIN=stable` if rustup has no default.
- `cargo test --all-targets` — 69 tests (40 after step 01, 38 before it). Headless egui frames use `Context::run_ui`; clear `FullOutput::textures_delta` each frame or epaint panics.
- `cargo check --all-targets` — 0 warnings (baseline).
- `cargo clippy --all-targets` — 3 warnings, all pre-existing: `state/ui_state.rs:38,40` (field_reassign_with_default), `ui/left_library.rs:155` (manual_clamp), `widgets/chrome.rs:188` (collapsible_if). Do not "fix" them outside their step.
- `cargo fmt --check` — repo is NOT rustfmt-clean (15 files with deviations after step 02). Only new/rewritten files must be clean; never run repo-wide `cargo fmt`. `src/model/**` and `src/state/**` are clean; formatting was applied only to files of the current step.
- `cargo run` — native window with the default `demo` dataset; `cargo run -- --fixture <name>` (`demo`, `empty`, `clips-with-gaps`, `short-clips`, `mixed-media`, `vertical`); `cargo run -- --list-fixtures` prints the list.
- Screenshot of the running window (Wayland/KDE): start the binary in the background, then `spectacle -b -n -a -o /tmp/opencut-shot.png` (`-a` = active window); kill the process afterwards. Batch capture of all baselines is a short shell loop over the six fixtures. Pixel compare: `compare -metric AE -fuzz 3% before.png after.png diff.png`; in `demo` the live clock in the top bar is an expected difference.
- Reading a screenshot without a vision-capable model: `read <file>.png?q=<question>` asks a vision model for text; crop/zoom with `magick <file> -crop WxH+X+Y +repage -resize 250%` first (small dim status text is misread otherwise).
