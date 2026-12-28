# Clip motions without keys (2026-12-25, stage 1 step 3)

`Clip.motions: ClipMotions` is the only owner of how a picture appears, moves and leaves. Sound keeps `ClipFades`; `set_clip_fades` on a clip with a picture answers `MotionRejected`.

## Model `crates/document/src/model/motion/`
- `MotionKind`: `Move{edge, movement}`, `Join{edge, duration, effect}` (catalogue transition on a free edge), `Cycle`, `Travel`. `MotionPlace` In/During/Out.
- `Subject`: Letters (title moves by units inside its picture, distances in % of letter size), Picture (whole, % of the project frame), Layer (only Fade = strength). `Actor` = subject + frame aspect.
- In counts from the clip start, Out from the end. Short clip: all edge lengths shrink by one common share (`fitted_length`), stored lengths do not change.
- During motions are defined by speed plus `begun`, so split/freeze continue without a jump (`divide`, `middle_from`, `flow_into`, `end_like`).
- One `Join` per edge; refused (`TransitionPlaceTaken`) where a cut transition stands, removed when a cut transition is added. `Transition` in the project is only `Joint::Cut`; `Entrance/Exit` joints are just drop addresses.
- `Edges::Covered` enlarges the picture for the largest shift AND turn (`during.rs::spare`).
- By copies (`TextUnit::Copy`, `turns_at`): see `copies.md`.
- Knobs: `MotionParameter` described in `model/knobs/motion.toml`.
- Edits: `Project::edit_clip_motion(MotionEdit)` in `project/animate.rs`; `Stretch` is the timeline handle (empty edge gets Fade, zero-length Fade disappears, tuned motions never vanish).
- Order: keys -> motions -> following. `Clip::posed_look_at` is what the engine draws; `shown_style_at` (frame, handles, masks) includes only During.

## Engine `crates/engine/src/motion.rs`
`look_at`, `with_blur` (catalogue Gaussian blur always in the list once a motion blurs), `edge_transitions`. Letters: `engine/titles.rs`.

## UI
- `ui/inspector/animate/`: `mod` list, `menu` tiles, `tile_art`, `audition` (moment under the mouse), `knobs`. Open row is kept in egui memory by index, so several clips with equal lists share knobs.
- Hover = `LivePreview::Motion` with `ClipMotions::ahead`: the motion runs, the player stands. No seek, no sound.
- Transition tiles are drawn only while visible: `Edits.shows_effect_tiles` -> `EditorApp::inspector_shows_tiles`.
- Knobs of an edge transition: `KnobOwner::Edge`, notes `EffectSubject::OnEdge`.
- Timeline: hatched zones and During tags in `widgets/clip.rs`, handles `timeline/fade_handles.rs`.
- Setting `motion_seconds` in `workspace.toml` -> `UiState::motion_length`.

## Tests
`model/motion/tests.rs`, `project/animate_tests.rs`, `project_file/tests/motions.rs`, `engine/motion_tests.rs`, `app/motion_tests.rs`, `app/random_motions_tests.rs`.
