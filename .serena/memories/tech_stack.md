# Stack

- Rust edition 2024, package `opencut` 0.1.0.
- Only runtime dep: `eframe = 0.36` (egui 0.36.2). Step 02 added no dependencies: `serde` 1.0.229 and `uuid` 1.26.0 appear in `Cargo.lock` only as transitive deps of `eframe`.
- Native Linux window via winit/eframe. `with_decorations(false)` — custom title bar.
- egui 0.36 notes: `Ui::style_mut()` returns `&mut Style` (not closure). `TextEdit::frame` takes `Frame`, use `Frame::NONE`. `Margin::same(i8)` / `symmetric(i8,i8)`. `Panel::top/left/right/bottom` + `exact_size`.
- No extra crates (no chrono, no images). Icons are Painter geometry.
- Document time: integer ticks, `TICKS_PER_SECOND = 35_280_000` (LCM of typical frame rates and 44.1/48 kHz). Frame rates and speeds are exact `Rational` values; see `mem:document-model`.
- Step 05 added no dependencies either: the media contract uses `std` only (`std::time::Duration` for delays); a real threaded provider can use `std::sync::mpsc::sync_channel` (bounded) when the engine arrives.
- Step 06 added three direct dependencies: `serde` 1.0.229 with feature `derive`, `serde_json` 1.0.151 (project file format: versioned, human-readable, parse errors carry line/column) and `rfd` 0.15.4 (native file dialogs). `rfd` uses default features `xdg-portal` + `async-std` (`ashpd`/`zbus`), which works on KDE/Wayland through the running xdg-desktop-portal; no GTK is pulled in. Native dialogs block the calling thread and cannot be driven headlessly, so they sit behind `app::picker::FilePicker`.
- Version compatibility with fastiplayer (read from its `Cargo.lock`, never built here): fastiplayer uses `egui`/`egui-wgpu`/`egui-winit` 0.34.2, `wgpu` 29.0.3 (feature `vulkan`), `winit` 0.30.13 and has **no** `eframe` (custom winit shell). opencut uses `eframe`/`egui` 0.36.2 and `wgpu` 30.0.1. Therefore `egui::TextureId` and `wgpu::Texture` cannot cross the boundary; frames cross as CPU pixels today. Details: `docs/ui-readiness.md` §13.
- Toolchain: rustup `stable` (1.97.1) is the default (set 2026-09-14 — plain `cargo` now works); `RUSTUP_TOOLCHAIN=stable` remains valid explicitly.
