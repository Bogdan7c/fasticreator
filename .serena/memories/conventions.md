# Conventions

- English identifiers (`show`, `state`, `config`, `UiState`, `EditorApp`). Comments stay in Russian. English UI copy (Media, Import, Export, Player).
- New chrome goes in `src/widgets/chrome.rs` + `icons.rs` / `timeline_icons.rs`; do not drop raw `ui.button("+")` into panels.
- Theme colors live in `AppTheme`; sizes in `LayoutConfig`. Do not hardcode panel widths in `app.rs`.
- UI mutations go through `UiState` methods, not ad-hoc field writes from widgets (alignment/toggles in inspector are an exception for local params).
- Keep comments short; existing files are over-commented — do not add a comment per line on new code.
- Tests sit in `#[cfg(test)] mod tests` at file bottom. Demo track indices: video is track 2, audio is 3.
