# Stack

- Rust edition 2024, package `fasticut` 0.1.0.
- Runtime dependencies: `eframe = 0.36`, `serde` (derive), `serde_json`, `rfd = 0.15`, `toml = 0.9` and the egui-only local workspace crate `fasticut-ui`. Dev dependency: `egui_kittest = =0.36.2` with eframe/wgpu/snapshot features. Cargo.toml/Cargo.lock are authoritative for exact versions.
- Native Linux window via winit/eframe. `with_decorations(false)` — custom title bar.
- egui 0.36 notes: `Ui::style_mut()` returns `&mut Style` (not closure). `TextEdit::frame` takes `Frame`, use `Frame::NONE`. `Margin::same(i8)` / `symmetric(i8,i8)`. `Panel::top/left/right/bottom` + `exact_size`.
- Icons are Painter geometry; runtime dependencies are listed above. `toml` owns workspace settings serialization; `egui_kittest` owns raster/interaction testing.
- Document time: integer ticks, `TICKS_PER_SECOND = 35_280_000` (LCM of typical frame rates and 44.1/48 kHz). Frame rates and speeds are exact `Rational` values; see `mem:document-model`.
- Step 05 added no dependencies either: the media contract uses `std` only (`std::time::Duration` for delays); a real threaded provider can use `std::sync::mpsc::sync_channel` (bounded) when the engine arrives.
- Step 06 added three direct dependencies: `serde` 1.0.229 with feature `derive`, `serde_json` 1.0.151 (project file format: versioned, human-readable, parse errors carry line/column) and `rfd` 0.15.4 (native file dialogs). `rfd` uses default features `xdg-portal` + `async-std` (`ashpd`/`zbus`), which works on KDE/Wayland through the running xdg-desktop-portal; no GTK is pulled in. Native dialogs block the calling thread and cannot be driven headlessly, so they sit behind `app::picker::FilePicker`.
- Version compatibility with fastiplayer (read from its `Cargo.lock`, never built here): fastiplayer uses `egui`/`egui-wgpu`/`egui-winit` 0.34.2, `wgpu` 29.0.3 (feature `vulkan`), `winit` 0.30.13 and has **no** `eframe` (custom winit shell). fasticut uses `eframe`/`egui` 0.36.2 and `wgpu` 30.0.1. Therefore `egui::TextureId` and `wgpu::Texture` cannot cross the boundary; frames cross as CPU pixels today. Details: `docs/ui-readiness.md` §13.
- Toolchain: rustup `stable` (1.97.1) is the default (set 2026-09-14 — plain `cargo` now works); `RUSTUP_TOOLCHAIN=stable` remains valid explicitly.
