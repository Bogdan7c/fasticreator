# Noise removal (December 2026)

Human-readable: `docs/video-networks.md`, step 2. Own temporal method on compute shaders. A network (NAFNet) was tried in December 2026 and lost by 2-4 dB on every clip; numbers in the doc, code only in branch `denoise-network` (tiles and channel-mixing layers there are reusable).

- `media-engine/src/copies/`: `CopyLook` (PART, VERSION, `numbers`), `CopyPart<L>`, `CopyShelf<L>`: per-frame copies of a file cut into parts, found by the moment of the file. Clients: proxies (`ProxyShelf`), denoise (`CleanShelf`). Bump `VERSION` when the pictures change.
- `media-engine/src/denoise/`: `cleaner.rs` (one frame from a ribbon of neighbours), `curve.rs` (noise strength by brightness, measured from the footage), `make.rs::make_clean` (fresh process only: VAAPI encoder), `wanted.rs` (`Timeline::footage_to_clean(span)`, `NoiseCleaning{shelf, percent}`, `CleanMark` = what smooth frames were drawn from).
- Shared with detail since step 3 (`mem:detail`): `copies/need.rs`, `timeline/retouch.rs`, `render/retouch.rs`, `app/footage_desk.rs`, export `make_copies`, `engine::ahead::footage::is_retouched`. Older names below map to these.
- `render/retouch.rs` shows cleaned frames; percent < 100 mixes the original on the fly, so strength never causes recounting. Until a part is ready the original is shown.
- Document: `ClipStyle.denoise: u8` percent, 0 = off; file field `noise_removal` (old files hold a dead bool `denoise`, ignored).
- App: `[noise]` = `workspace/noise.rs::NoiseSettings`; `Shelves::clean`; `CacheKind::CleanFootage`; `CacheTask::Clean`; `app/footage_desk.rs`, made by `cache.prepare` before smooth frames. Smooth frames wait until their clean parts are ready or hopeless (`smooth_desk::is_clean`).
- Export (`export/helper.rs::clean_footage`) cleans missing parts in separate helpers, then draws smooth frames; a failure leaves the noise and does not break export, but the clips are named: `export/shortfall.rs`, `unimproved` in the result of the job and one line in the window.
- UI: section Enhance (`ui/inspector/enhance.rs`), only for filmed clips; settings page Noise removal.
- Known limits: fast things in the dark lose texture; stabilisation edges use noisy originals; frames over 3840 are cleaned at 3840.
- Tests: `media-engine denoise::`, `copies`, `proxies::`, `app::footage_desk::clean_tests`; real footage with known truth through `FASTICREATOR_NOISE`.
