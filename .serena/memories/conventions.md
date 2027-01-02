- English identifiers; comments in Russian; visible UI copy is English (Media, Import, Export, Player).
- AGENTS.md requires Russian comments for key production logic, non-obvious decisions and invariants; do not comment every line or merely restate syntax. Identifiers remain English.
- New chrome goes in `src/widgets/chrome.rs` + `icons.rs` / `timeline_icons.rs`; do not drop raw `ui.button("+")` into panels.
- Control widgets take a typed state: `ControlState::of(&response, selection, availability)` (or `ControlState::new` / `from_marks`); colors come from `ControlStyle` families.
- Model mark is `Selection` (`Selection::of(bool)`), never a bare `bool` argument.
- Control availability is `Availability` (enabled, or disabled with a reason): a disabled control paints its disabled fill, keeps phase `Idle`, receives neither mouse nor keyboard, and its reason lives in the tooltip and accessible name (reason texts from `ui/notices.rs`).
- A control that can be unavailable is allocated through `widgets::control::{allocate_control, allocate_control_with_id}`; a panel must NOT re-check availability. `Sense` never changes between frames, and the widget id must not depend on availability.
- Accent buttons take availability through `chrome::cyan_button_with`. Icon buttons use `chrome::IconButtonSpec` (size/icon/color/selection/tooltip) plus `icon_button_with(ui, spec, availability, config)`; a plain `cyan_button` no longer exists.
- Value widgets with their own state take an explicit widget id and keep their draft in egui temp data (`ui.data_mut`), never in `UiState`.
- Numeric property values use `widgets::number_field` (`NumberSpec` + `NumberField`). Typed text is only clamped and rounded (`normalize_value`); the step (`snap_to_step`) is for drag and arrows; untouched text changes nothing.
- A name edited where it is shown (double click or right-click menu "Rename") uses `widgets::name_field::editable_name`; extra menu content goes through its `more` closure. A name changed by someone else while it was typed is not overwritten (`NameEdit::Overtaken`, the person is told).
- A click that opens a field gives it the keyboard in the same frame (`widgets::keyboard::take_keyboard`, plus `number_field::select_all` when the old text must be replaced): the field is drawn a frame later and shortcuts run before panels. Table: `src/app/open_field_tests.rs`.
- Every custom control reports role and name via `Response::widget_info`; `accessible_label(action, availability)` appends the reason.
- Look of the window, one owner per kind of decision:
  - colours: roles in `theme::AppTheme`, values ONLY in `theme/palettes.rs` (`DARK`, `LIGHT`, `SAMPLE`); test `colors_are_written_only_in_the_palettes` scans the sources. New role → both palettes + contrast test. One accent: playhead, selection, Export, keyframes; everything else is grey.
  - radii and button sizes: `theme/shape.rs`; panel/track sizes: `LayoutConfig`.
  - fonts: `theme/fonts.rs` (`install` once BEFORE the first frame; `digits` = JetBrains Mono for time, `strong` = Inter with weight axis). Font files + OFL licences in `theme/fonts/`.
  - stock egui widgets, menus and popups: `theme/egui_style.rs`. Popups already get their frame from this style — do not draw another one inside.
- Reusable controls: `widgets/button.rs::labelled_button` (Accent/Contrast/Raised), `widgets/segmented.rs`, `widgets/dialog.rs::dialog`; `ControlStyle::mode` is the quiet "on" state for editing modes.
- English texts shown to the user live in `src/ui/notices.rs`; the domain, model and controller never carry UI copy.
- A row that must fill the remaining panel area with columns inside it uses `ui.allocate_ui_with_layout(size, layout, ...)`, not `ui.horizontal`: `horizontal` gives the child row a one-line height and clips real content.

## Settings instead of hardcode ("build it yourself", owner's rule 24.12.2026)
- Anything a person could want different is a setting with a good default; full text in `AGENTS.md`, review checklist in `REVIEW.md`.
- User settings: `src/workspace/*`, own struct per section inside `described!`; the way to add one and who may see it: `mem:settings`. Controls in `src/ui/settings/*`, actions in `ui/settings/mod.rs::SettingsAction`, executed by `app/settings_desk.rs`. Engine crates get values as parameters.
- A constant left in code carries a comment why it is not a setting.

## Document model rules
- Address objects by `ClipId`/`TrackId`/`MediaId`/`MarkerId`/`LinkGroupId`; library cards additionally by `CardKey::{Source, Import}`; never by index, never by name.
- Time in the document is `Time` (ticks); `as_secs_f64()` only for screen geometry and labels.
- Frame rate, frame size, audio format and speeds are project data, not constants in panels.
- Model fields are private: read through accessors, mutate through intent methods.
- Validation failures stay typed and distinct (`ModelError`, `ClipOpError`, `MediaOpError`, `MarkerOpError`, `CommandError`, `RestoreError`); UI maps them to English notices.
- Value setters return `EditOutcome::{Changed,Unchanged}`; a derived magnitude that cannot panic uses `*_saturating` helpers.
- Marker names are normalised by the model (`normalize_marker_name`).

## Command layer rules
- Panels never touch the document: they take `&Project` / `Option<&Clip>` and return typed actions; `EditorApp::apply_actions` (document), `apply_timeline_actions` and `apply_library_actions` (library) are the only callers of the controller.
- Panels never compute time↔pixel coordinates: they ask `timeline::layout::TimelineFrame` and `timeline::view::TimelineView`; snapping goes through `timeline::snap`.
- `EditorController::document()` is read-only; new edits become `EditorCommand` variants plus an owner method in `model/project/editing.rs` (clip edits) or `model/project/sources.rs` (media sources).
- A command carries target values, not «toggle», so it is replayable for undo. Removing a media source carries its policy the same way.
- One gesture = one command sent on change; the panel compares its local copy with the document so a stationary pointer stays silent.
- Group commands are all-or-nothing: a multi-step edit is one `EditorCommand::Group`, so history gets one entry.
- Plans of edits are read-only values: `Placement`/`ShiftPlan`/`EditPlan`/`RipplePlan`, and `plan_media_removal -> Result<MediaRemovalPlan, MediaOpError>`. A plan reports `Blocked { by }` or `Refused(error)` — never a partial edit; an absent resource is `Err`, never a permissive plan.
- Placement of a **new** clip: `Project::plan_insert` / `plan_spec_insert` (preview) and `Project::insert_clip_checked` (the command path). `add_clip` is the document-assembly path and does not check placement.

## Gesture, magnet and snapping rules (step 11)
- The gesture machine is a directory: `ui/timeline/gesture/{mod,move_step,trim_step,tests}.rs`; modes travel as `EditModes { snapping, magnet, linked, snap_threshold_px }` (Alt temporarily disables snapping).
- Snapping is computed from the gesture's anchors, not from the current document.
- The view scale is frozen while a gesture is open (`TimelineState::frozen_scale`).
- Links expand the gesture set before anchors are collected.
- Marker press origin comes from `press_origin`; double-click and click are mutually exclusive branches.

## Library and import rules (step 12)
- A card is a view: `library::card::{collect_cards, resolve_card}` read the document and the import queue; the panel stores only `Vec<CardKey>` in `state::library::LibraryState` (never `CardEntry`, which borrows its owners).
- Selection is by `CardKey` value; a filter, sort or search change must not reassign it. `retain_card` drops a card that no longer exists (undo, deletion, cancelled import, project switch).
- Import goes through the `media.import` service (`mem:works`): the source appears in the document only after the file was read. Never invent a `MediaId` before that.
- Never wait for an answer by the clock (`request_repaint_after` with a constant or a `config.background` timer). The one who answers wakes the window, and so does the end of its thread: `engine::answering::Answering`; details in `mem:native-shell`.
- `ImportQueue::has_work()` counts only `Queued`/`Probing`: a `Failed` row must not keep the window repainting.
- Dragging a card sets the payload on the card's own response (`dnd_set_drag_payload`); the receiver reads the pointer from `input.pointer.hover_pos()` and converts it into scroll-content coordinates (the receiver's `hovered` is false while a drag is in flight).

## History, gesture and savepoint rules
- History stores whole-document snapshots (`Project: Clone`); `HISTORY_CAPACITY = 64`.
- `DocumentRevision` is only for consumer actuality; dirty is computed by content comparison in `SavePoint`.
- While a gesture is open: no history entry, commands join the gesture, `undo`/`redo` are refused.
- A gesture ends by commit, cancel or a project switch; Escape cancels and calls `ctx.stop_dragging()`.
- Panels report gesture boundaries with `EditorAction::{BeginGesture, CommitGesture, CancelGesture}`.
- `follow_history` resyncs selection, marker and library selection after a restore.

## File and workspace rules
- The project file holds document content only. New fields are added with `#[serde(default)]`.
- Whole documents enter the model only through `Project::restore`. Restore does **not** enforce main-track overlap: that is a rule of user edits, not a document invariant.
- Bytes reach the disk only through `ProjectWriter` (atomic temp file + rename).
- The project path is owned by `session::project::ProjectHome`; `ProjectDesk::location` is what the window saw last; layout state lives in `workspace::WindowMemory`, owned by `workspace::Workspace`.
- egui `Area`-based UI (popups, modals, the marker name field) paints nothing on its first frame: headless tests must draw two frames before searching for texts.

## Rendering and tests
- UI mutations go through `UiState` methods; panels never create demo content.
- Tests sit in `#[cfg(test)] mod tests` at file bottom (or a `tests.rs`/`tests/` submodule); acceptance lists per step live in `docs/ui-readiness.md` §5.
- Headless UI tests draw real frames through `egui::Context::run_ui` and inject real input; reuse one `Context` across frames or egui loses press state, and frame time must never go backwards.
- To find painted things, search the frame's shapes (`app::tests::{clip_chip_rects, ruler_band, collect_vertical_lines, collect_filled_rects, text_center, text_centers}`).
- egui classifies a rapid second click as a *triple* click; keep interactive click pairs at least 0.6 s away from earlier clicks.
- Files close to ~700 lines should be split.
