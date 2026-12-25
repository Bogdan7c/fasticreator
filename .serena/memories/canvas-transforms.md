# Canvas transforms (step 14)

Step 14 is complete; acceptance/limitations and file ledger are in `docs/ui-readiness.md` §5.18/§6/§23.

## Ownership and boundaries

- `model::clip_style::ClipStyle` owns persisted transform values. Legacy `scale` is X scale; private-within-crate `scale_y` supplies independent Y scale and `CropInsets` owns normalized crop left/right/top/bottom. Intent APIs are `scale_x`, `scale_y`, `set_scale_axes`, `set_uniform_scale`, `crop`, `set_crop`, and `align_to_frame`. `CropInsets::new` clamps non-finite input and retains at least 5% visible area on each axis. Interactive edits go through `CropInsets::with_edge`: the moved edge stops at the opposite one, which stays put. Crop never alters `Clip::timeline`, source offset, or speed.
- `ClipStyle::align_to_frame(ObjectAlignment, FrameSize)` calculates the AABB from all four scaled and rotated vertices, then shifts by the actual object bound; it does not use an object-centre-at-edge shortcut.
- Project file `StyleFile` persists `scale_y: Option<f32>` plus defaulted crop fractions. Old files with no new fields read as uniform X/Y and no crop; all read values travel through `set_scale_axes` and `CropInsets::new`.
- `state::canvas::CanvasState` owns only UI-temporary `CanvasMode::{Transform,Crop}` and `CanvasGesture { ClipId, CanvasOperation, start_pointer: ProjectPoint, start_style }`. Start values make every mouse update absolute rather than accumulating floating-point error.
- `ui::preview::canvas` owns `ViewportTransform` (project↔viewport) after the already calculated fit/aspect/viewport zoom `frame_rect`, custom painting, hit testing and pointer capture. Its `Sense::drag` rect is registered before crop toolbar widgets so buttons have input priority. Painter is clipped to preview area; it is an egui-only overlay and never enters `PreviewPipeline`, media composition, or export.
- A target is editable only when exactly one selected ClipId is on a visible, unlocked Video/Text track and is active at `PlayerState::playhead`. Crop additionally requires a video media stream. The update path rechecks the target by ClipId, so deletion, lock, hide, or moving out of the current frame cannot silently apply a stale gesture.
- `PreviewAction::Editor(EditorAction)` routes canvas changes through `EditorApp::apply_actions` -> `EditorController`. Normal transform drags produce Begin -> SetClipStyle updates -> Commit as one history entry. Entering Crop (overlay button or Shift+C, both send BeginGesture) begins one longer transaction; pointer releases only end capture, and explicit Apply/Cancel or Escape commits/cancels it. `close_orphan_gesture` deliberately leaves crop transaction open. Replacing a document clears `CanvasState`.
- `ui::inspector` reads and edits exactly the same style: Scale/Scale X/Scale Y, position, rotation, crop percentages and bounds-aware alignment. It does not duplicate transform state.

## Verification

- `app::overlay_tests`: real headless egui pointer routes verify move+Undo, scale+rotation, crop Apply+Undo with unchanged timeline range, and Escape with no history entry.
- `ui::preview::canvas::tests`: mapping round-trip for landscape/portrait fit/zoom rects, uniform/independent scale semantics, outside hit no-op and crop purity.
- `model::clip_style::tests`: crop invariant and rotated-bounds alignment; `project_file::tests::round_trip::canvas_transform_and_crop_survive_round_trip` verifies persistence.
- Step 14 final validation: `cargo test --all-targets` = 495 passed, `cargo check --all-targets` and `cargo fmt --check` clean.

## Important limitation

The media renderer is intentionally unchanged. The overlay draws a cyan/orange/white `Transform probe` from the same mapping to make transforms observable; it is not included in the background media image or export. The existing mock background still only receives its old `PreviewTransform` scalar fields. A future real compositor must consume the document transform/crop contract rather than creating a second one.

## Canvas и keyframes (шаг 16)

- Overlay строит geometry из `Clip::evaluated_style_at(playhead)`, поэтому synthetic probe показывает keyframed transform.
- `ui::preview::transform_commands` — policy layer для canvas drag: неанимируемый параметр меняет постоянный `ClipStyle`; уже активный transform track обновляется ключом в current playhead, без перезаписи скрытой базы. Crop остаётся постоянным, а independent ScaleY пока не имеет отдельной дорожки.

## Crop session rules (2026-12)

- `CanvasState::crop_subject()` names the clip being cropped. `EditorApp::finish_crop_before` commits an open crop before any other editor request; Undo cancels it, a repeated Shift+C or Enter applies it. `BeginGesture` from another widget also commits it first. The canvas commits when the subject is no longer the editable target.
- `Project::shown_time(at)` maps the very end of the project to the last frame; canvas, inspector and rotate use it so that the visible frame is always editable.
- `ui::preview::timecode` owns the time field: short forms (`515`, `5:15`), `+`/`-` shifts, select-all on focus. Parsing of absolute time stays in `state::parse_timecode`.
- `UiState::reveal_effect` asks the inspector to open the tab of a new effect and scroll to it once.
- Crop frame: corners move two edges, a side moves one (`crop_side_operation`, grabbed anywhere along it). The centre mark is drawn only during a gesture.

## Masks in the player (2026-12)
- `state/mask_tool.rs::MaskTool` owns which mask is open, the contour being drawn and the gesture. `preview/mask_figure.rs` is pure geometry (handles, hit, drag), `preview/mask_canvas.rs` paints and reads input. The mask overlay runs before the clip frame; while it is open the clip frame is not shown.
- Escape closes the mask or cancels drawing, Enter closes the contour, Delete belongs to the open mask while the player or the inspector is used (`MaskTool::claim_delete`); a press on the timeline or library gives it back to clips (`release_delete`); during a mask drag it does nothing. Opening crop closes the mask; any inspector edit first finishes an open crop (`finish_open_crop` in `layout.rs`).
- Accent lines have a dark backing (`paint_line`): accent alone is lost on a picture of the same colour.
- A colour mask has no figure: `preview/color_mask_canvas.rs` takes colours with the mouse (click, drag widens, Shift adds). Both tools that take a colour from the picture own a `state/color_eye.rs::ColorEye`; `UiState::color_eye` gives the active one, the GPU answers through `scope_desk`. The answer may come after the button is released (`ColorPick` lives until then). Shared mouse area and ring: `preview/pick_ring.rs`.
- Tests: `app/mask_tests.rs`, `app/color_mask_tests.rs`, `preview/mask_figure_tests.rs`, goldens `mask-shape`, `mask-contour`, `blend-list`.
- Scale and Rotate gestures go around `ClipStyle::pivot_place()`; the frame itself is drawn from `style.middle()`. Path and pivot overlays: `mem:motion-path`.

## Picking on the picture (2026-12)
- `ui/preview/pick_canvas.rs` selects by click: topmost visible clip, `Alt` the next below, groups first (double click goes inside), Ctrl/Shift toggle. It shares the base `Project frame` response (Sense::drag) and must stay out of the way of other tools: `is_over_tool` checks interactive widgets under the pointer. Off switch: `workspace.picture_picking` → `CanvasState::picks_clips`.
- One selection rule for the timeline and the picture: `ui::timeline::choose_clip(.., ClipChoice)`.
- A title is held by its letters (`held_area`), not by the whole frame. `ClipStyle::align_to_frame` takes the visible area from the engine.
- A title block stands by the middle of its lines (`text_origin`/`to_middle` in the engine); alignment only orders lines. Subtitles keep the frame margins.
- `ui/project_settings.rs` owns project settings (File menu, click on the size in the status bar); the export window has none.
- `Align left/right/top/bottom` puts what is drawn to the frame edge: `engine::drawn_points` (shape outline with its line via `figures::trace`, parts of groups and graphics). `center/middle` use the selection frame. `visible_area` stays the frame the hand holds.
- A canvas drag starts from egui `press_origin`, not from the pointer of the frame that noticed it: a clip just picked by the same press is held one frame later.

