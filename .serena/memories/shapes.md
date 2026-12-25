# Shapes (motion stage 2, step 1)

A shape is a clip of its own kind (`ClipContent::Shape(Box<Shape>)`), lives on title tracks, has no stream or file.

- `crates/figures` geometry only: `Figure` + `Line` -> `trace` -> edges for the GPU (kurbo, i_overlay). No colours, no pixels.
- `crates/media-engine`: `timeline/shape.rs` (`ShapeLook`, `ShapeContent::{Constant,Animated}`), `render/shapes` (exact signed-area coverage, `Blend::Sum`), size of the canvas `render/geometry.rs::Extent/drawn_room`. No picture cache.
- `src/model/shape`: `ShapeKind` + knob descriptions `knobs/*.toml` (same text format as effects; ids are file names, never rename), `Shape{kind, values, keyframes}` (values of foreign kinds are kept so that kinds can be switched back), `look.rs` `ShapeKnob` (names the program knows) and `form_at`. `Shape::fitting` scales factory pixels to the frame, `Shape::drawn` = box pulled by the mouse.
- `KeyframeParameter::Shape(Id)`; `KnobKeyframes` rules are shared with effects (`model/keyframe/knob_keys.rs`).
- `src/model/project/shapes.rs`: `shape_area`, `change_shape` (a new constant size keeps the pivot on screen: pivot scales with the size and the place moves), `frame_shape` (frame pulled in the player; an axis with keys or a lead is left to its keys and grows from the pivot).
- `src/engine/shapes.rs`: outline keeps its width against the clip's own Scale (`ShapeLine.stretch`) unless `outline_scales`.
- Editor: `EditClipShape{Become,Values,Reset}`, `FrameClipShape`; auto-key rule in `src/editor/shape_edit.rs`.
- UI: tab Graphics (transitions moved into Effects, `EffectShelf` chips), `ui/preview/draw_canvas.rs` (draw buttons only while the Graphics tab is open; each drag frame is `Preview(ConnectClip)`), `shape_canvas.rs` (frame, rounding dots, callout tail), `guides.rs` (snapping of anything moved, resized or drawn; `[frame_snap]` in workspace.toml, Ctrl reverses), inspector `shape.rs` through `KnobOwner::Shape`.

Tests: `src/model/shape/tests.rs`, `model/project/shapes_tests.rs`, `engine/shapes_tests.rs`, `project_file/tests/shapes.rs`, `app/shape_tests.rs` (mouse), `app/random_shapes_tests.rs`, `render/shapes/tests.rs`.
