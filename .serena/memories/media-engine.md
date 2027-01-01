# Media engine (FFmpeg 9.1)

Human-readable overview: `docs/media-engine.md`.

## Boundary
- `crates/media-engine` takes an immutable `timeline::Timeline`, returns `gpu::Texture`s, audio and task results. No egui, no document types; FFmpeg types do not leave it. `unsafe` only in `ff`, `decode` and `surface.rs`.
- `crates/engine/src/plan` = immutable document snapshot + equivalence check; `timeline.rs` converts it; `playback.rs` is the player contract used by UI; `fake.rs` is the test player; `provider.rs` runs analysis/thumbnails/waveform, one thread per kind.
- Keyframes are evaluated by the document (`StyleSource`), never re-implemented in the engine.

## Frames
- VAAPI decode -> DMA-BUF (`surface.rs`) -> `gpu::Texture` on the device owned by `src/shell`. No `av_hwframe_transfer_data` in production; pixel readback lives only in `test_support`.
- Render code is shared by preview and export (`render`). It only describes passes in a `gpu::Graph`; nothing is drawn before `Graph::run` (`mem:gpu`).
- Transitions between clips: `render/transition.rs` (Blur softens both sides with the common blur steps).
- `render/reference.rs` (ignored tests): pixel comparison of 47 scenes with saved frames and a speed measure. Use it whenever the frame path changes but the picture must not.
- `decode/video.rs::VideoReader` is Forward or Backward. Negative speed numerator = reverse, zero = frozen. Backward decoding works in batches in decoder memory, budget 512 MB.

## Time and sound
- Ticks 35_280_000/s, same as the document.
- Clock master is the audio device; system clock without a device or while shuttling.
- Mixing order, limiter, meters and shuttle sound: `mem:sound`.
- Reverse sound is flipped before effects and speed (`decode/audio_source.rs`).

## Export
- Encoder is VAAPI, called only from the export helper process (`mem:export-background-tasks`). Console FFmpeg 9.1 on Radeon 780M: VAAPI H.264/HEVC/AV1 is stable (with decode, after Vulkan drawing, killed midway); VAAPI frame -> `hwmap` -> `h264_vulkan` hangs the video block even in the console, never use it. Our own VAAPI export: 15/15 clean when each test runs in a fresh process; hangs at the first export in a process that has already opened and closed decoders, even single-threaded (cause unknown). Mesa then abort()s the whole process, so never export inside the editor process. The process guards this itself: `ff/video_block.rs` remembers a closed video block decoder (`FrameStream::drop`, `prefer_vaapi` on a changed format), and `VideoTrack::start` is the only door to a VAAPI encoder, which answers `EngineError::VideoBlockSpent` when late. Open the encoder as soon as the frame size is known, before anything that may close a reader (ready clean/detail films have two readers by parity of the part). Tests of every road without a card: `one_coder_tests.rs` with `video_block::stand` (a folder of the test counts as the video block). Tests are `#[ignore]`: do NOT run without the owner's explicit consent.
- `export/muxer.rs` writes the file header after the first picture packet, with codec parameters extracted from the stream (`ff/stream_header.rs`): radeonsi rewrites SPS/PPS, so FFmpeg's own extradata is wrong and `hvc1` files decode to garbage with it. The same place compares the encoded size with the ordered one: AMD AV1 writes 1082 rows for 1080p, the extra edge goes into `AV_PKT_DATA_FRAME_CROPPING`; `decode/stream.rs` and `analysis.rs` honour right/bottom cropping of any file.
- `Gpu::headless(Validation)` opens the GPU without a window (helper and tests).

## Titles

Drawn by `render/letters/`, see `mem:titles`.

## Effect layers (2026-12)
- Picture: `VisualContent::Adjustment`, `render/mod.rs::adjust` applies effects to the composed canvas; opacity and fades mix with the untouched canvas.
- Sound: `Timeline.audio_layers` + `height` (audio track counted from the bottom) on clips and layers. `audio.rs::Stack::render` cuts a block at layer edges; `audio/layers.rs::OpenLayer` owns its own `Stack` of readers (filters read ahead) and an FFmpeg chain. Changed effects refilter what is already read, no seeking. Fades = effect strength, volume = gain of the result. `Faults` is shared by all levels: a lost file is reported once.
- `afftdn` delays sound by 1/40 s without saying so in timestamps: `append_effect` trims it.
- Real export check: `tests/export_helper.rs::effect_layers_are_in_the_finished_file` (ignored, uses the GPU encoder, run alone).
- `timeline::Effects<E>`: `Constant(Vec)` or `Animated(Arc<dyn EffectSource>)`; read with `effects.at(moment)`. Picture effects are asked once per frame. Sound: `audio/effects.rs::EffectRun` asks every 128 samples and tunes the running filters (`FilterGraph::change_option`); the chain is rebuilt only when the set of effect kinds changes. Clip sound effects act after the speed change.
