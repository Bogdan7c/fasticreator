# Conventions

- English identifiers (`show`, `state`, `config`, `UiState`, `EditorApp`). Comments stay in Russian; visible UI copy is English (Media, Import, Export, Player).
- AGENTS.md (user rule, newer than older notes here) requires documenting new code in Russian, including per-line comments; follow AGENTS.md for code written from now on.
- New chrome goes in `src/widgets/chrome.rs` + `icons.rs` / `timeline_icons.rs`; do not drop raw `ui.button("+")` into panels.
- Control widgets take a typed state: `ControlState::new(InteractionPhase::from_response(&response), selection)`; colors come from `ControlStyle` families (`ghost`, `raised`, `accent`, `tab_text`, `tab_pill`, `tool`, `row`, `accent_hint`, `switch`).
- Model mark is `Selection` (`Selection::of(bool)`), never a bare `bool` argument or a `Color32::from_rgb` literal in a state branch.
- Selected chips/cards draw `selection_stroke(theme, state, width)` — transparent instead of skipping the stroke.
- Slider/toggle values that are plain visual numbers stay owned by `ClipStyle` (`&mut f32`, `bool`); the control layer only decides colors. Values with document meaning (speed, time) must not be plain `f32`.
- Theme colors live in `AppTheme`; sizes in `LayoutConfig`. Do not hardcode panel widths in `app.rs`.
- English texts shown to the user live in `src/ui/notices.rs` (`command_error_text`, `change_notice`); the domain, model and controller never carry UI copy.

## Document model rules (from step 02)
- Address objects by `ClipId`/`TrackId`/`MediaId`/`MarkerId`; never by index in a `Vec`, never by name.
- Time in the document is `Time` (ticks); `as_secs_f64()` only for screen geometry and labels; `f64` seconds enter the model only through `Time::try_from_secs_f64`.
- Frame rate, frame size, audio format and speeds are project data (`ProjectSettings`, `FrameRate`, `Speed`), not constants in panels or widgets.
- Model fields are private: read through accessors, mutate through intent methods (`Project::set_clip_style`, `Project::set_track_state`). Derived magnitudes (source range) are computed, not stored.
- Validation failures stay typed and distinct (`ModelError`, `ClipOpError`, `MarkerOpError`, `CommandError`); UI maps them to English notices.
- A derived magnitude that cannot panic uses `*_saturating` helpers with a comment; do not add fallbacks that silently mask state.
- Value setters return `EditOutcome::{Changed,Unchanged}` instead of a bare `bool`, so a repeated value is never reported as a change.

## Command layer rules (from step 03)
- Panels never touch the document: `timeline::show` / `inspector::show` take `&Project` / `Option<&Clip>` and return `Vec<EditorCommand>`; `EditorApp::apply_commands` is the only caller of `EditorController::apply`.
- `EditorController::document()` is read-only — do not add a `document_mut`; new edits become `EditorCommand` variants plus an owner method in `model/project/editing.rs`.
- A command carries the target values (e.g. `TrackState::Lock(true)`), not "toggle": commands must be replayable for undo.
- One gesture = one command sent on change; the panel compares its local copy with the document so a stationary slider stays silent.
- Commands without a UI caller are marked `#[allow(dead_code)]` with the step number that will wire them (precedent: `EditorCommand::{MoveClip, TrimClip, InsertClip, SetProjectSettings, MoveMarker, DeleteMarker, Group}`).
- Group commands are all-or-nothing: apply them to a `Project` clone and swap it in only on full success (clone only on an explicit group command, never per frame).
- Unused accessors kept for the next step get `#[allow(dead_code)]` plus the consuming step in the comment.

## Rendering
- UI mutations go through `UiState` methods, not ad-hoc field writes from widgets (alignment/toggles in inspector are an exception for local params).
- Panels never create demo content: dataset data comes from `src/model/fixtures/`; `Fixture::into_parts()` hands the document to the controller and the catalog to the backend.
- Tests sit in `#[cfg(test)] mod tests` at file bottom (or a `tests.rs` submodule). Track indices for the `demo` dataset: video track is 2, audio is 3 (the dataset lives in `model/fixtures/documents.rs::demo_project`).
- Headless UI tests draw real frames through `egui::Context::run_ui` and may inject real input (`RawInput.events`: `PointerMoved` + `PointerButton`); reuse one `Context` across frames or egui loses the press state.
- Files close to ~700 lines should be split (`model/project.rs` became `model/project/{mod,editing,tests}.rs` in step 03).
