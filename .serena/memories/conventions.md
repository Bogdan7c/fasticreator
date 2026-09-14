# Conventions

- English identifiers (`show`, `state`, `config`, `UiState`, `EditorApp`). Comments stay in Russian; visible UI copy is English (Media, Import, Export, Player).
- AGENTS.md (user rule, newer than older notes here) requires documenting new code in Russian, including per-line comments; follow AGENTS.md for code written from now on.
- New chrome goes in `src/widgets/chrome.rs` + `icons.rs` / `timeline_icons.rs`; do not drop raw `ui.button("+")` into panels.
- Control widgets take a typed state: `ControlState::of(&response, selection, availability)` (or `ControlState::new(phase, selection)` / `from_marks(...)` for widgets and tests without an egui response); colors come from `ControlStyle` families (`ghost`, `raised`, `accent`, `tab_text`, `tab_pill`, `tool`, `row`, `accent_hint`, `switch`).
- Model mark is `Selection` (`Selection::of(bool)`), never a bare `bool` argument or a `Color32::from_rgb` literal in a state branch.
- Control availability is `Availability` (`Availability::enabled()`, `Availability::disabled(reason)`, `is_enabled()`, `reason()`): a disabled control paints its disabled fill / `theme.text_disabled`, keeps phase `Idle`, receives neither mouse nor keyboard, and its reason lives in the tooltip and accessible name. Reason texts come from `ui/notices.rs`.
- A control that can be unavailable is allocated through `widgets::control::{allocate_control, allocate_control_with_id}`; a panel must NOT re-check availability (that check misses the keyboard and is easy to forget). `Sense` never changes between frames, and the widget id must not depend on availability (egui matches press and release by id).
- Value widgets with their own state (draft text, focus) take an explicit widget id via `allocate_control_with_id` and use one `ui.make_persistent_id(salt)`; the draft itself lives in egui temp data (`ui.data_mut`), never in `UiState`.
- Numeric property values use `widgets::number_field` (`NumberSpec` + `NumberField`); the property row owns the `f32`/document value and applies `NumberEdit::Changed`. `NumberSpec::normalize_value` is also used on slider output, so display and stored value never diverge.
- Selected chips/cards draw `selection_stroke(theme, state, width)`; keyboard focus draws `focus_stroke(theme, state, width)` (colour `theme.focus_ring`) — transparent instead of skipping the stroke.
- Every custom control reports role and name via `Response::widget_info` (`WidgetInfo::labeled`/`selected`/`slider`); `accessible_label(action, availability)` appends the reason for an unavailable control.
- Slider/toggle values that are plain visual numbers stay owned by `ClipStyle` (`&mut f32`, `bool`); the control layer only decides colors. Values with document meaning (speed, time) must not be plain `f32`.
- Theme colors live in `AppTheme`; sizes in `LayoutConfig`. Do not hardcode panel widths in `app.rs`.
- English texts shown to the user live in `src/ui/notices.rs` (`command_error_text`, `gesture_error_text`, `history_error_text`, `change_notice`, `undo_notice`/`redo_notice`, `save_state_label`, `UNDO_EMPTY_REASON`/`REDO_EMPTY_REASON`/`HISTORY_BUSY_REASON`); the domain, model and controller never carry UI copy (this is why `Speed::label()` was removed in step 07).

## Document model rules (from step 02)
- Address objects by `ClipId`/`TrackId`/`MediaId`/`MarkerId`; never by index in a `Vec`, never by name.
- Time in the document is `Time` (ticks); `as_secs_f64()` only for screen geometry and labels; `f64` seconds enter the model only through `Time::try_from_secs_f64`.
- Frame rate, frame size, audio format and speeds are project data (`ProjectSettings`, `FrameRate`, `Speed`), not constants in panels or widgets.
- Model fields are private: read through accessors, mutate through intent methods (`Project::set_clip_style`, `Project::set_track_state`). Derived magnitudes (source range) are computed, not stored.
- Validation failures stay typed and distinct (`ModelError`, `ClipOpError`, `MarkerOpError`, `CommandError`); UI maps them to English notices.
- A derived magnitude that cannot panic uses `*_saturating` helpers with a comment; do not add fallbacks that silently mask state.
- Value setters return `EditOutcome::{Changed,Unchanged}` instead of a bare `bool`, so a repeated value is never reported as a change.

## Command layer rules (from step 03)
- Panels never touch the document: `timeline::show` / `inspector::show` take `&Project` / `Option<&Clip>` and return `Vec<EditorAction>`; `EditorApp::apply_actions` is the only caller of the controller.
- Panels never compute time↔pixel coordinates: they ask `timeline::layout::TimelineFrame` for screen positions and `timeline::view::TimelineView` for the mapping (`mem:timeline-geometry`). A drawn chip gets a finished `Rect`; a painter-drawn widget may not allocate its own space in a layout chain.
- `EditorController::document()` is read-only — do not add a `document_mut`; new edits become `EditorCommand` variants plus an owner method in `model/project/editing.rs`.
- A command carries the target values (e.g. `TrackState::Lock(true)`), not "toggle": commands must be replayable for undo.
- One gesture = one command sent on change; the panel compares its local copy with the document so a stationary slider stays silent.
- Commands without a UI caller are marked `#[allow(dead_code)]` with the step number that will wire them (precedent: `EditorCommand::{MoveClip, TrimClip, InsertClip, SetProjectSettings, MoveMarker, DeleteMarker, Group}`; `NumberValue::Mixed` — step 15).
- Group commands are all-or-nothing: apply them to a `Project` clone and swap it in only on full success (clone only on an explicit group command, never per frame).

## History, gesture and savepoint rules (from step 04)
- History stores whole-document snapshots (`Project: Clone`), not inverse commands; `HISTORY_CAPACITY = 64` entries, oldest are evicted.
- `DocumentRevision` is only for consumer actuality (preview, later analysis): it grows on every real change (including undo/redo and project switch) and never decreases. Dirty is computed by content comparison in `SavePoint`, never by comparing revisions.
- While a gesture is open: no history entry is written, any command joins the gesture, `undo`/`redo` are refused (`HistoryError::GestureOpen`) and `can_undo()/can_redo()` are false so the buttons dim.
- A gesture ends by commit (one entry), cancel (document returns to the history cursor, no entry) or a project switch (`replace_document`); Escape cancels and calls `ctx.stop_dragging()`; window focus loss or a released pointer without panel confirmation commits.
- Panels report gesture boundaries with `EditorAction::{BeginGesture, CommitGesture, CancelGesture}`; the inspector collects them per frame as Begin → commands → Commit, feeding `DragLifecycle` from both the slider response and the numeric field response.
- Typing a number is not a gesture: the field changes the document once, on confirmation.
- No fake save state in the UI: the top bar shows `notices::save_state_label(controller.save_state())`, the status bar the playhead timecode.

## Media service rules (from step 05)
- Separate paths: document commands change `Project` through `EditorController`; media work goes through `MediaService` and never touches the document. `media` does not import `editor`; the app converts `DocumentRevision::value()` into `DocumentStamp`.
- Only the service stamps requests (id, session generation, document version): a caller supplies intent, never bookkeeping.
- A response is applied only if it belongs to the current session and, for `Actuality::SessionAndDocument` intents (preview frames), to the current document version. Stale and discarded responses are counted; the service decides, not the provider.
- Never cancel requests merely because the revision moved (a live gesture bumps it every frame). Cancellation happens on supersession (`MediaIntent::replaces`, preview frames) or on explicit user request, and the provider confirms it with `MediaEvent::Cancelled`.
- Queues are bounded (`IN_FLIGHT_CAPACITY`); refused requests get typed errors (`SubmitError`), never silent waiting.
- Domain frame types carry pixels, never rendering resources: `egui::TextureHandle`/`TextureId` live only in `app::presentation::FramePresentation`.
- New providers implement `MediaProvider` (`capabilities`, `submit`, `drain`, `cancel`) without blocking; the mock stays explicitly labelled (synthetic pixels, invented source reports) and its tests are never presented as decoder or zero-copy proof.
- `pump_into` must not allocate per frame: the service keeps its drain buffer, `EditorApp` keeps its event buffer.

## File, save and workspace rules (from step 06)
- The project file is document content only: settings, sources, tracks, clips, ranges, style, markers. Never write history, the active gesture, selection, zoom, media sessions, caches or the project path; workspace settings are stored separately (persisting them is step 08).
- The file format lives in `src/project_file/` with its own schema; the model never derives `Serialize`/`Deserialize`. Whole documents enter the model only through `Project::restore`.
- Bytes reach the disk only through `ProjectWriter` (`AtomicProjectWriter` in production): temp file next to the target + `rename`. A failed write must leave the previous file intact and no temp files behind.
- Save status is `SaveState::{NeverSaved, Dirty, Saving, Saved, SaveFailed}`; a completed write is applied only when its `SaveTicket` matches, and the savepoint baseline becomes the snapshot that was written, not the current document. `saved_at` comes from a successful write (or the opened file's mtime), never from frame time.
- The project path is owned by `app::save_flow::SaveFlow`; panels never open file dialogs (`FilePicker` is a boundary, `SystemFilePicker` uses `rfd`). Closing the window from the title bar is a request (`TopBarAction::RequestClose`), not a direct `ViewportCommand::Close`.
- New/Open/Close with unsaved changes show the modal in `ui/confirm.rs` first (Save / Don't Save / Cancel); texts for it and for file errors live in `ui/notices.rs`.
- egui `Area`-based UI (popups, modals) paints nothing on its first frame (sizing pass): headless tests must draw two frames before searching for the menu/dialog texts.
- Test doubles shared between modules live in `src/test_support.rs` (`#[cfg(test)]`), not duplicated per module.

## Input control rules (from step 07)
- Control marks are independent: `InteractionPhase` (mouse), `Selection` (model), `Availability` (available or disabled with a reason), `Focus` (keyboard); never encode combinations in one big enum, never pass bare `bool`s where a typed mark reads better.
- `allocate_control` disables at the egui level by allocating the disabled control inside a child `Ui` without input (`UiBuilder::new().disabled()`); the parent painter is untouched, so `ControlStyle` colours stay exact. The disabled child consumes exactly one layout id (use `scope_builder`, or allocate inside the child) so neighbouring widget ids do not shift — a shift loses an already-started click, because egui matches press and release by widget id.
- Reasons for unavailability are composed in the app (`app::history_availability`) and shown by the control (`on_disabled_hover_text` + `accessible_label`).
- `widgets::number_field` is the numeric control: `NumberSpec` (label, suffix, range, step, decimals, width), `NumberValue::{Single, Mixed}`, `NumberEdit::{Unchanged, Changed}`; text input uses a stock `TextEdit` inside the drawn field; drag is measured from the press origin stored in the draft anchor (drift-free) and the release frame also updates the value; Escape discards the draft and never touches the document.
- Property rows keep the value at the field's precision (`NumberSpec::normalize_value` after the slider too), so sliders became discrete (whole percent, tenths of a degree). Speed uses hundredths; `Speed::label()` no longer exists — display belongs to the field.
- The idle numeric field has no border (dark `field_bg` fill only); the drag cursor and the focus ring are the affordances, which keeps the default frame pixel-identical to the baseline.

## Rendering
- UI mutations go through `UiState` methods, not ad-hoc field writes from widgets (alignment/toggles in inspector are an exception for local params).
- Panels never create demo content: dataset data comes from `src/model/fixtures/`; `Fixture::into_parts()` hands the document to the controller and the catalog to the backend.
- Tests sit in `#[cfg(test)] mod tests` at file bottom (or a `tests.rs`/`tests/` submodule). Track indices for the `demo` dataset: video track is 2, audio is 3 (the dataset lives in `model/fixtures/documents.rs::demo_project`).
- Headless UI tests draw real frames through `egui::Context::run_ui` and inject real input (`RawInput.events`: `PointerMoved`, `PointerButton`, `Event::Key`, `Event::Text`); reuse one `Context` across frames or egui loses the press state. `RawInput::default().focused` is `true`; set `focused: false` to test focus loss.
- Tab focus needs a starting widget: the first Tab with nothing focused focuses the first interested widget, a repeated Tab in the next frame moves on (press Tab once, not every frame). A disabled control never joins the focus order.
- To drag a real custom control headlessly, find its handle in the painted shapes (see `app::tests::inspector_slider_knob`, `number_field_centers`) instead of guessing pixels; after availability changes draw an idle frame before the next click (`app::tests::settle_frame`), because egui hit-tests against the previous frame's layout.
- Files close to ~700 lines should be split (`model/project.rs` → `project/{mod,editing,tests}.rs` in step 03; `editor/tests.rs` → `editor/tests/{mod,history}.rs` in step 04).
