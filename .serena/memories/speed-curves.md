# Speed curves (2026-12)

## Invariant
Speed is a function of the SOURCE moment (`crates/document/src/model/speed_curve/`), a clip is a window onto that curve. Split, trim, slip and unfold never recalculate points. A ramp is flattened into 96 steps of constant speed, so the mapping timeline<->source is piecewise linear, invertible, and identical in the model and the engine.

## Model
- `SpeedCurve{first speed, points}`; `SpeedPoint{at, speed, ramp: SpeedRamp{before, after, easing}}`; `constant()`, `extremes()`, `accelerated(times)`, `with_*`. Range 0.1–10x (`SPEED_RANGE`). `presets.rs`: `SpeedPreset::curve(material, backward, Focus)`, results are ordinary points.
- `SpeedRendering{pitch: SoundPitch, frames: FrameFill}` lives on the clip.
- `Clip::set_speed(.., frame)` heals a length that is a few ticks off the frame grid (`healed_length`). `source_start_of(from, to)` may be negative (slip near the file start): do not build a `TimeRange` from it unchecked.
- `Project::retime_clips(Vec<ClipPace>, gap, links)` (`project/retime.rs`) takes the whole pair in ONE call: `catch_up` shifts sound so that it keeps its offset to `picture_of(sound)` (J/L cuts), transitions are judged only at the end. Never retime picture and sound by separate commands. If early sound would start before zero the edit is refused (`NegativeTimelineStart`).
- Commands: `SetClipSpeeds{paces, gap, links}`, `SetClipSpeedRendering`.

## Editor
`editor/speed_edit.rs`: `paced_together` (linked partners that go in step), `set_speed` (group command), `with_point_shown_at`, `dragged_curve(clip, SpeedGrip, GripShift, gap)` finds by bisection the curve whose grip stays under the hand.

## File
Version 6 (`project_file/speed.rs`), written only when a clip has points or non-default rendering.

## Engine
- `timeline/pace.rs`: `Pace::{Steady, Varying(stretches)}`; stretches come from `crates/engine/src/timeline.rs`.
- `decode/stretch.rs`: WSOLA for Keep pitch, sinc resampling for FollowSpeed; cost under 4 % of one core (`sound_cost`, ignored test, run in release).
- `render/exposure.rs`: Blend frames on the GPU (also motion blur on fast parts); frames never reach the CPU.

## UI
- `ui/timeline/speed_line/{mod,paint,menu}.rs`, state `state/speed_line.rs` (scale is frozen during a drag). Sound in step with its picture shows no second line unless it is longer than the picture.
- `ui/source_path.rs::SourcePath` is the only way filmstrips, waveforms and compound bodies map x to a source moment.
- Inspector: `timing.rs`, `speed_presets.rs`; the overall slider is logarithmic (`SliderScale`) and is computed from the document before the drag (`before_drag`), for a pair from its picture (`leader_of`).
- Tests: `app/speed_tests.rs`, `editor/speed_edit_tests.rs`, `model/project/{speed_curve,retime}_tests.rs`, `project_file/tests/speed.rs`, `engine/timeline_tests.rs`, engine `audio/pace_tests.rs`, `render/exposure_tests.rs`; `random_edits_tests.rs` uses random curves.
