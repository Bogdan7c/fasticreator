# Motion path and pivot

Why and the pains of other tools: `docs/motion-stage-1.md`, step 2.

- `ClipStyle::{pos_x,pos_y}` = where the middle of the clip stands AT REST (100 %, no rotation). `pivot` = offset from the middle, unscaled; the clip grows and turns around it. On screen: `pivot_place()` (fixed point) and `middle()` (moves when scaled). The engine takes `middle()` as the offset. Following an object moves `pivot_place`.
- `Clip::move_pivot(pivot, seen_at)` keeps the picture at `seen_at` still by shifting the whole position (constant, path or axis tracks).
- `model::keyframe`: `PathPoint` (place, whiskers, `Bend::{Smooth,Corner,Free}`), `Span` (one cubic), `MotionPath` over `KeyframeTrack<PathPoint>`. Shape and speed are separate: easing of a key = share of arc LENGTH. Equal places = no motion; two keys = a line. Smooth whiskers are recomputed by `round()` after every edit; a preserved shape turns neighbours into Free.
- `ClipKeyframes` holds number tracks and the path; `drives(parameter)` answers "is this knob animated". `ClipStyle::separate_axes` chooses one knob or two; a path and X/Y tracks never live together. A key set on one axis without a path turns `separate_axes` on.
- `axes.rs` + `fit.rs`: least-squares cubic pieces both ways, difference under 0.5 px, a few keys instead of one per frame.
- Commands: `SetClipPathPoint`, `EditClipPath(PathEdit::{Mark,Bend,Pull,Shift,EvenOut})`, `SetClipPlaceAxes`, `SetClipPivot`. For a Position key always go through `EditMoment::key(..)`: it carries the bend of new points (setting `round_paths` → `CanvasState::new_point_bend`).
- UI: `ui/inspector/place.rs` (Position, axis rows, Pivot grid), `ui/preview/path_canvas.rs`, `ui/preview/pivot_canvas.rs`, path rows in `ui/key_menu.rs`. Sizes: `LayoutConfig::motion_path`.
- Invariant of the hand: a plain drag on the picture always moves the CLIP. The line takes a drag only with Shift; a point of another moment gives way when the clip stands on it. A title takes a double click on its letters, the line takes it elsewhere (`title_canvas::TypingPlace`).
- Pivot spots are measured on what is visible: `engine::visible_area` (letters of a title, picture of a file, minus crop).
- Tests: `model/keyframe/path_tests.rs`, `model/project/path_edit_tests.rs`, `app/path_tests.rs`, `engine/timeline_tests.rs`, `project_file/tests/round_trip.rs`.
