# Stack

- Rust 1.99.0 (pinned in `rust-toolchain.toml`), edition 2024. Workspace: `fasticreator`, `crates/fasticreator-ui`, `crates/media-engine`, `crates/gpu`, `crates/lettering`.
- Letters: `parley` 0.14 (layout), `skrifa` 0.50 (outlines), `i_overlay` 9.4, `png` 0.18, only inside `crates/lettering`.
- egui/egui-winit =0.36.2, winit =0.30.13: exact pins, upgrade together. No eframe, no wgpu, no egui-wgpu.
- GPU: `ash` 0.38 (Vulkan 1.3 core), `gpu-allocator`, `naga` =30.0.1 (WGSL -> SPIR-V and reflection), only inside `crates/gpu`.
- Engine: `ffmpeg-next` 9.1 against system FFmpeg 9.1, `cpal` sound output, `rtrb` lock-free sound buffer.
- `serde`/`serde_json` project file, `toml` workspace settings, `rfd` dialogs. Dev: `egui_kittest` (feature `snapshot`) with our own renderer `painter::snapshots::renderer()`.
- `notify` 9.0 (news of folders: inotify, FSEvents; CC0), only inside `src/disk_news`. `watch()` waits for its own thread: never call it under a lock that the callback takes.
- Dev profile builds dependencies with opt-level 3 and the engine with 2: otherwise playback is too slow to test.
- Workspace lints warn on `unwrap`/`expect`/`panic` in the engine.
- egui 0.36: `Ui::style_mut()` returns `&mut Style`; `Frame::NONE`; `Margin::same(i8)`.

Older notes: `mem:history/tech_stack-until-2026-10`.
