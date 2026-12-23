# Stabilization

User doc: `docs/stabilization.md`. Works from the picture only (no gyro), mesh warp on the GPU.

- Engine `crates/media-engine/src/steady/`: slow part = `Record` of camera motion (depends on file, profile, span; disk cache `camera-motion`, bump `record::VERSION` when the measurement changes); fast part = `path::solve`, repeated per slider move. `SteadyMaker` (window, never waits, `shown` keeps the former answer, a shorter span is cut out of a known record) and `steady_now` (export).
- `VisualClip.steady` warps the source picture before effects and masks (`render/steady.rs`, `steady.wgsl`).
- Model: `Clip.steadiness: Option<Steadiness>` (mode Smooth/Tripod/Object, strength, most_zoom). The span is NOT stored: `Track::steady_order_of(clip)` joins adjacent pieces of the same source with equal knobs (cut up to 10 s), so joints are seamless. Always ask the order through the track/project, never build it from the clip alone.
- The model knows ready answers only as `SteadyPictures` (trait `SteadyPath`): transient, not in `PartialEq`, history or the file. `PlaybackBridge` re-applies them when revision or `edition()` changes. `ClipSights` uses them, so titles, masks, veils and frame handles follow the steadied frame; clip masks are drawn in already steadied space (`on_steadied`).
- Follow smoothing averages the path AFTER each frame is steadied (`MotionPath::shown_as` in `sight_at`); smoothing the filmed path first gives followers the removed shake back.
- Object mode: `Follower::Frame(clip)` — tracking started from Stabilize attaches by `set_clip_steadiness`, one undo removes both. Removing the object drops the mode.
- Export helper computes paths BEFORE the plan snapshot, otherwise followers would ignore them.
- Tests: `steady::` (engine), `model/project/steady_tests.rs`, `app/steadiness_tests.rs`, `project_file/tests/tracking.rs`.
