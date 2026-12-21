# Stack

- Rust 1.99.0 (pinned in `rust-toolchain.toml`), edition 2024. Workspace: `fasticut`, `crates/fasticut-ui`, `crates/media-engine`.
- egui/egui-winit/egui-wgpu =0.36.2, wgpu =30.0.1 (Vulkan), winit =0.30.13: exact pins, upgrade together. No eframe in production.
- Engine: `ffmpeg-next` 9.1 against system FFmpeg 9.1, `ash` for DMA-BUF import, `cpal` sound output, `rtrb` lock-free sound buffer.
- `serde`/`serde_json` project file, `toml` workspace settings, `rfd` dialogs. Dev: `egui_kittest` with wgpu snapshots.
- Dev profile builds dependencies with opt-level 3 and the engine with 2: otherwise playback is too slow to test.
- Workspace lints warn on `unwrap`/`expect`/`panic` in the engine.
- egui 0.36: `Ui::style_mut()` returns `&mut Style`; `Frame::NONE`; `Margin::same(i8)`.

Older notes: `mem:history/tech_stack-until-2026-10`.
