# Shapes (motion stage 2, steps 1-2)

A shape is a clip of its own kind (`ClipContent::Shape(Box<Shape>)`), lives on title tracks, has no stream or file.

- `crates/figures` geometry only: `Figure` (+ `Figure::Track` = line or pen path) + `Line` -> `trace` -> edges for the GPU (kurbo, i_overlay); `steps` = pieces of the path with their share of the length (gradient along the line). `run.rs` polyline with distances (trim, dashes, taper), `tip.rs` line ends. Dashes are counted from the start of the whole line, so they do not crawl while it draws itself. No colours, no pixels.
- `crates/media-engine`: `timeline/shape.rs` (`ShapeLook`, `LineInk::{Flat,Along}`, `ShapeContent::{Constant,Animated}`), `render/shapes` (exact signed-area coverage, `Blend::Sum`; extra pass `shape_course.wgsl` only for a gradient along the line), size of the canvas `render/geometry.rs::Extent/drawn_room`. No picture cache.
- `src/model/shape`: `ShapeKind` + knob descriptions `knobs/*.toml` (joined into one text per kind, `show_when` may name only knobs above; ids are file names, never rename). `ShapeKind::build()` = `Box | Line | Path`: only relatives may turn into each other (`ClipOpError::ShapeUnrelated`). `Shape{kind, values, keyframes, path, ties}`: `path` (`PenPath`, not a knob, no keys yet) exists exactly for the pen; `ties` = objects held by the line ends. `look.rs`: `ShapeKnob`, `form_at(at, pivot, EndShifts)`, `area_at`, `course_at`.
- Knob group named `More` is folded at first in the inspector.
- `KeyframeParameter::Shape(Id)`; `KnobKeyframes` rules are shared with effects (`model/keyframe/knob_keys.rs`).
- `src/model/project/shapes.rs`: `shape_area(at, sights)`, `change_shape` (box: pivot scales with the size; line/path: geometry is recentred on the pivot, or the pivot moves if the ends have keys), `frame_shape` (box: size; path: stretches points).
- Line end follows an object: `Follower::LineEnd`, `TrackingEdit::HoldEnd`, `ClipSights.ends`, `Clip::held_ends_at` (shift in clip points, own scale/rotation removed) and `end_for_shown` (hand -> knob). `engine::visible_area` includes the shifts, `resting_area` does not (pivot).
- `Subject::Drawing` = motions of a shape: everything a picture has plus `MovePreset::Draw` (`Pose.drawn`), applied in `src/engine/shapes.rs`; the menu offers Draw only when the shape has a line.
- `src/engine/shapes.rs`: outline keeps its width against the clip's own Scale (`ShapeLine.stretch`) unless `outline_scales`.
- Editor: `EditClipShape{Become,Values,Path,Reset}`, `FrameClipShape`; auto-key rule in `src/editor/shape_edit.rs`.
- UI: tab Graphics, `ui/preview/draw_canvas.rs` (draw buttons only while the Graphics tab is open; five main ones in a narrow window; each drag frame is `Preview(ConnectClip)`), `pen_draft.rs` + `state/draw_tool.rs::PenDraft` (pen) with keys in `app/draw_keys.rs`, `shape_canvas.rs` (frame, rounding dots, callout tail), `line_canvas.rs`, `pen_canvas.rs`, `course.rs` (grabbing a line), `guides.rs` (`settings_for_grab`: a press without movement never snaps, because canvas uses `Sense::drag`), inspector `shape.rs` through `KnobOwner::Shape`.

Tests: `src/model/shape/tests.rs`, `model/project/{shapes,line_ends}_tests.rs`, `engine/shapes_tests.rs`, `project_file/tests/shapes.rs`, `app/shape_tests.rs` (mouse), `app/random_shapes_tests.rs`, `render/shapes/tests.rs`, `figures/src/line_tests.rs`.
