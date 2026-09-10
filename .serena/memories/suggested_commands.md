# Commands

- Build/run/test: prefix `RUSTUP_TOOLCHAIN=stable` if rustup has no default.
- `cargo test` — unit tests in model/state/config/icons and `widgets::control` (control tests run headless egui frames with `Context::run_ui`; clear `FullOutput::textures_delta` each frame or epaint panics).
- `cargo run` — native OpenCut window.
- `cargo build`
- Screenshot (Wayland): `spectacle -b -n -o /tmp/opencut-shot.png`