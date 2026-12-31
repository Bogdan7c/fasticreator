# Smooth motion (frames drawn between real ones, December 2026)

Human-readable: `docs/video-networks.md` (scope decided by the owner: only networks that rescue bad footage; generative ones come through connectors).

- `neural::between::{Inbetweener, Drawn}`: RIFE 4.25 (MIT, weights committed in `crates/neural/models/between`). Flow is found at <= 1920 on the long side, points are taken from the full-size frames (`shaders/compose.wgsl`).
- The network does not see the last part of the way near a real frame and draws that frame itself (a slowed clip jerks). So `asked_at` never asks about moments nearer than 0.2; `compose` finds the point at the asked moment, evens both flows and puts it at the wanted moment. Guard: `a_thing_does_not_rush_to_the_nearest_real_frame`. Movement under ~2 px per frame is still slightly underestimated.
- `media-engine/src/smooth/`: `wanted.rs` (`Timeline::frames_to_smooth(span)`; frames are counted from `span.start`), `strip.rs` (cuts, repeats, near real frames), `smear.rs`, `make.rs::make_smooth` (fresh process only: VAAPI encoder), `shelf.rs` (`SmoothShelf`: folder per file + look, found by the moment of the FILE, so trims and splits reuse work; bump `VERSION` when frames change; a part is measured in pictures, a smeared frame costs `samples`).
- `FrameFill::{Repeat, Blend, Smooth(SmoothShelf)}` in the engine, `speed_curve::FrameFill` in the document (file field `frames`). Until a frame is ready neighbours are blended.
- Drawn from cleaned footage when the clip asks for it: `SmoothPart.clean: Option<CleanMark>`; the desk waits for clean parts (`mem:noise`).
- App: `[smooth_motion]` = `workspace/smooth.rs::SmoothSettings`; `engine/smooth_frames.rs::SmoothRecipe` travels to the helpers (`OpenMontage`, `ExportTask`); `Shelves::smooth`; `CacheKind::SmoothFrames`; `CacheTask::Smooth`; `app/footage_desk.rs` (needs, progress, next part), run by `cache_desk`. `playback_bridge` refreshes the picture when the shelf `edition` changes. `state/prepared.rs::PreparedView` is shared with stabilisation edges.
- Export sets `timeline.frame_rate` to the file rate, draws what is missing in separate helper processes; a failure leaves blending and does not break export.
- UI: "Frames" row in Speed (`ui/inspector/timing.rs`): at unusual speed Repeat/Blend/Smooth, at normal speed Repeat/Smooth only if the file has fewer frames per second than the project.
- Tests: `neural between::`, `media-engine smooth::`, `app::footage_desk::smooth_tests`; real files through `FASTICREATOR_BETWEEN`, `FASTICREATOR_STRIP`.
