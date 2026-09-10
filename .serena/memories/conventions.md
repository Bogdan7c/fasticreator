# Conventions

- English identifiers (`show`, `state`, `config`, `UiState`, `EditorApp`). Comments stay in Russian; visible UI copy is English (Media, Import, Export, Player).
- AGENTS.md (user rule, newer than older notes here) requires documenting new code in Russian, including per-line comments; follow AGENTS.md for code written from now on.
- New chrome goes in `src/widgets/chrome.rs` + `icons.rs` / `timeline_icons.rs`; do not drop raw `ui.button("+")` into panels.
- Control widgets take a typed state: `ControlState::new(InteractionPhase::from_response(&response), selection)`; colors come from `ControlStyle` families (`ghost`, `raised`, `accent`, `tab_text`, `tab_pill`, `tool`, `row`, `accent_hint`, `switch`).
- Model mark is `Selection` (`Selection::of(bool)`), never a bare `bool` argument or a `Color32::from_rgb` literal in a state branch.
- Selected chips/cards draw `selection_stroke(theme, state, width)` — transparent instead of skipping the stroke.
- Slider/toggle values stay owned by `ClipStyle` / `TimelineState` (`&mut f32`, `bool`); the control layer only decides colors.
- Theme colors live in `AppTheme`; sizes in `LayoutConfig`. Do not hardcode panel widths in `app.rs`.
- UI mutations go through `UiState` methods, not ad-hoc field writes from widgets (alignment/toggles in inspector are an exception for local params).
- Panels never create demo content: dataset data comes from `src/model/fixtures/` through `EditorBackend`. Panels receive slices (`&[AssetCard]`, `&Project`) or `&mut ClipStyle` only.
- Tests sit in `#[cfg(test)] mod tests` at file bottom. Track indices for the `demo` dataset: video is track 2, audio is 3 (the dataset lives in `model/fixtures/documents.rs::demo_project`).
- Files close to ~700 lines should be split; the fixtures module is already split into `mod.rs` / `documents.rs` / `catalogs.rs`.
