# Conventions

- English identifiers (`show`, `state`, `config`, `UiState`, `EditorApp`). Comments stay in Russian; visible UI copy is English (Media, Import, Export, Player).
- AGENTS.md (user rule, newer than older notes here) requires documenting new code in Russian, including per-line comments; follow AGENTS.md for code written from now on.
- New chrome goes in `src/widgets/chrome.rs` + `icons.rs` / `timeline_icons.rs`; do not drop raw `ui.button("+")` into panels.
- Control widgets take a typed state: `ControlState::new(InteractionPhase::from_response(&response), selection)`; colors come from `ControlStyle` families (`ghost`, `raised`, `accent`, `tab_text`, `tab_pill`, `tool`, `row`, `accent_hint`, `switch`).
- Model mark is `Selection` (`Selection::of(bool)`), never a bare `bool` argument or a `Color32::from_rgb` literal in a state branch.
- Selected chips/cards draw `selection_stroke(theme, state, width)` — transparent instead of skipping the stroke.
- Slider/toggle values that are plain visual numbers stay owned by `ClipStyle` (`&mut f32`, `bool`); the control layer only decides colors. Values with document meaning (speed, time) must not be plain `f32`.
- Theme colors live in `AppTheme`; sizes in `LayoutConfig`. Do not hardcode panel widths in `app.rs`.

## Document model rules (from step 02)
- Address objects by `ClipId`/`TrackId`/`MediaId`; never by index in a `Vec`, never by name.
- Time in the document is `Time` (ticks); `as_secs_f64()` only for screen geometry and labels; `f64` seconds enter the model only through `Time::try_from_secs_f64`.
- Frame rate, frame size, audio format and speeds are project data (`ProjectSettings`, `FrameRate`, `Speed`), not constants in panels or widgets.
- Model fields are private: read through accessors, mutate through intent methods (`Clip::set_speed`, `Project::add_clip`). Derived magnitudes (source range) are computed, not stored.
- Validation failures stay typed and distinct (`ModelError`, `ClipOpError`); UI maps them to English notices in `ui/timeline.rs::error_text`.
- A derived magnitude that cannot panic uses `*_saturating` helpers with a comment; do not add fallbacks that silently mask state.

## Rendering
- UI mutations go through `UiState` methods, not ad-hoc field writes from widgets (alignment/toggles in inspector are an exception for local params).
- Panels never create demo content: dataset data comes from `src/model/fixtures/` through `EditorBackend`. Panels receive slices (`&[AssetCard]`, `&[Track]`) or model handles.
- Tests sit in `#[cfg(test)] mod tests` at file bottom. Track indices for the `demo` dataset: video track is 2, audio is 3 (the dataset lives in `model/fixtures/documents.rs::demo_project`).
- Files close to ~700 lines should be split; the fixtures module and the document model are already split by responsibility.
