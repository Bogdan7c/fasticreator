# Media engine (FFmpeg 9.1)

Human-readable overview: `docs/media-engine.md`.

## Boundary
- `crates/media-engine` takes an immutable `timeline::Timeline`, returns wgpu textures, audio and task results. No egui, no document types; FFmpeg types do not leave it. `unsafe` only in `ff` and `decode`.
- `src/engine/plan` = immutable document snapshot + equivalence check; `timeline.rs` converts it; `playback.rs` is the player contract used by UI; `fake.rs` is the test player; `provider.rs` runs analysis/thumbnails/waveform, one thread per kind.
- Keyframes are evaluated by the document (`StyleSource`), never re-implemented in the engine.

## Frames
- VAAPI decode -> DMA-BUF -> wgpu texture on the device owned by `src/shell`. No `av_hwframe_transfer_data` in production; pixel readback lives only in `test_support`.
- Render code is shared by preview and export (`render`).
- `decode/video.rs::VideoReader` is Forward or Backward. Negative speed numerator = reverse, zero = frozen. Backward decoding works in batches in decoder memory, budget 512 MB.

## Time and sound
- Ticks 35_280_000/s, same as the document.
- Clock master is the audio device; system clock without a device or while shuttling.
- Reverse sound is flipped before effects and speed (`decode/audio_source.rs`).

## Export
- `export/` exists, is not wired to the app. Hardware encoding on Radeon 780M (Mesa 26.3.1, kernel 7.3.7) hung the video block with VAAPI and Vulkan; cause unknown. Tests are `#[ignore]`: do NOT run without the owner's explicit consent.
- `src/export.rs` and `src/ui/export.rs` are still a simulation.
