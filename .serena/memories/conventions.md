# Conventions

- English identifiers; comments in Russian; visible UI copy is English (Media, Import, Export, Player).
- AGENTS.md (user rule) requires documenting new code in Russian, including per-line comments.
- New chrome goes in `src/widgets/chrome.rs` + `icons.rs` / `timeline_icons.rs`; do not drop raw `ui.button("+")` into panels.
- Control widgets take a typed state: `ControlState::of(&response, selection, availability)` (or `ControlState::new` / `from_marks`); colors come from `ControlStyle` families.
- Model mark is `Selection` (`Selection::of(bool)`), never a bare `bool` argument.
- Control availability is `Availability` (enabled, or disabled with a reason): a disabled control paints its disabled fill, keeps phase `Idle`, receives neither mouse nor keyboard, and its reason lives in the tooltip and accessible name (reason texts from `ui/notices.rs`).
- A control that can be unavailable is allocated through `widgets::control::{allocate_control, allocate_control_with_id}`; a panel must NOT re-check availability. `Sense` never changes between frames, and the widget id must not depend on availability.
- Value widgets with their own state take an explicit widget id and keep their draft in egui temp data (`ui.data_mut`), never in `UiState`.
- Numeric property values use `widgets::number_field` (`NumberSpec` + `NumberField`).
- Every custom control reports role and name via `Response::widget_info`; `accessible_label(action, availability)` appends the reason.
- Theme colors live in `AppTheme`; sizes in `LayoutConfig` (including `TIMELINE_SNAP_THRESHOLD_PX`). Do not hardcode panel widths, colors or thresholds in panels.
- English texts shown to the user live in `src/ui/notices.rs`; the domain, model and controller never carry UI copy.

## Document model rules
- Address objects by `ClipId`/`TrackId`/`MediaId`/`MarkerId`/`LinkGroupId`; never by index, never by name.
- Time in the document is `Time` (ticks); `as_secs_f64()` only for screen geometry and labels.
- Frame rate, frame size, audio format and speeds are project data, not constants in panels.
- Model fields are private: read through accessors, mutate through intent methods.
- Validation failures stay typed and distinct (`ModelError`, `ClipOpError`, `MarkerOpError`, `CommandError`, `RestoreError`); UI maps them to English notices.
- Value setters return `EditOutcome::{Changed,Unchanged}`; a derived magnitude that cannot panic uses `*_saturating` helpers.
- Marker names are normalised by the model (`normalize_marker_name`): trim, empty means «no name», too long is refused (`NameTooLong`), never silently truncated.

## Command layer rules
- Panels never touch the document: they take `&Project` / `Option<&Clip>` and return `Vec<EditorAction>`; `EditorApp::apply_actions` is the only caller of the controller.
- Panels never compute time↔pixel coordinates: they ask `timeline::layout::TimelineFrame` and `timeline::view::TimelineView`; snapping goes through `timeline::snap`.
- `EditorController::document()` is read-only; new edits become `EditorCommand` variants plus an owner method in `model/project/editing.rs`.
- A command carries target values, not «toggle», so it is replayable for undo.
- One gesture = one command sent on change; the panel compares its local copy with the document so a stationary pointer stays silent.
- Commands without a UI caller are marked `#[allow(dead_code)]` with the step that will wire them (`EditorCommand::{InsertClip, SetProjectSettings, LinkClips, UnlinkClips}` — steps 12 and later).
- Group commands are all-or-nothing: a multi-step edit (linked split, linked delete, delete with the magnet tail) is one `EditorCommand::Group`, so history gets one entry and undo restores everything.
- Plans of edits are read-only values: `Placement`/`ShiftPlan` (placement), `EditPlan`/`EditStep` (linked pair and magnet), `RipplePlan` (`NotApplicable` vs applied). A plan reports `Blocked { by }` or `Refused(error)` — never a partial edit.

## Gesture, magnet and snapping rules (step 11)
- The gesture machine is a directory: `ui/timeline/gesture/{mod,move_step,trim_step,tests}.rs`; modes travel as `EditModes { snapping, magnet, linked, snap_threshold_px }`, assembled once per frame by `ui::timeline::edit_modes` (Alt temporarily disables snapping).
- Snapping is computed from the gesture's anchors, not from the current document: the live preview already moved the clips.
- The view scale is frozen while a gesture is open (`TimelineState::frozen_scale`); `begin_drag` takes the pixels-per-second of the frame, `end_drag`/`cancel_interaction` release it.
- The magnet tail is captured as a snapshot at press time (`TimelineDrag::tail`); the plan never reads the tail «from the current place».
- Links expand the gesture set before anchors are collected, and only from the gesture base (the selection if the pressed clip is selected, otherwise just that clip).
- The primary clip's trim edge is validated before the linked-pair plan, otherwise a valid preview would be followed by a failing command.
- Marker press origin comes from `press_origin`; double-click and click are mutually exclusive branches (`else`), because the second click of a double click also reports `clicked()`.
- The marker name field requests focus on its first frame (detected by the absence of the draft in egui temp data) and commits on Enter while focused or on the frame focus is lost.

## History, gesture and savepoint rules
- History stores whole-document snapshots (`Project: Clone`); `HISTORY_CAPACITY = 64`.
- `DocumentRevision` is only for consumer actuality; dirty is computed by content comparison in `SavePoint`.
- While a gesture is open: no history entry, commands join the gesture, `undo`/`redo` are refused.
- A gesture ends by commit (one entry), cancel (back to the history cursor) or a project switch; Escape cancels and calls `ctx.stop_dragging()`.
- Panels report gesture boundaries with `EditorAction::{BeginGesture, CommitGesture, CancelGesture}`.

## Media service rules
- Document commands change `Project` through `EditorController`; media work goes through `MediaService` and never touches the document. Only the service stamps requests; a response is applied only if its session/document version is current.
- Domain frame types carry pixels; `egui::TextureHandle` lives only in `app::presentation::FramePresentation`.

## File and workspace rules
- The project file holds document content only (settings, sources, tracks, clips, ranges, style, markers with names, link labels). New fields are added with `#[serde(default)]`, so older files keep working without a version bump.
- Whole documents enter the model only through `Project::restore`, which re-validates links, markers and clips exactly like the commands do.
- Bytes reach the disk only through `ProjectWriter` (atomic temp file + rename).
- The project path is owned by `app::save_flow::SaveFlow`; layout state lives in `workspace::Workspace`.
- egui `Area`-based UI (popups, modals, the marker name field) paints nothing on its first frame: headless tests must draw two frames before searching for texts.

## Rendering and tests
- UI mutations go through `UiState` methods; panels never create demo content.
- Tests sit in `#[cfg(test)] mod tests` at file bottom (or a `tests.rs`/`tests/` submodule); acceptance lists per step live in `docs/ui-readiness.md` §5.
- Headless UI tests draw real frames through `egui::Context::run_ui` and inject real input; reuse one `Context` across frames or egui loses press state.
- To find painted things, search the frame's shapes (`app::tests::{clip_chip_rects, ruler_band, collect_vertical_lines}`) instead of guessing pixels.
- egui classifies a rapid second click as a *triple* click when `last_last_click_time` is close: in tests, keep the double-click pair at least 0.6 s away from earlier clicks, otherwise `double_clicked()` never fires.
- Files close to ~700 lines should be split.
