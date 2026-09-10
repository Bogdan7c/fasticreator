# OpenCut

Rust/egui desktop editor whose UI is a static visual copy of CapCut desktop (not a brand clone: app name stays OpenCut).

Source map:
- `src/main.rs` — native window, decorations off, custom title bar.
- `src/app.rs` — `EditorApp` composes top bar, library, player, inspector, timeline; owns theme.
- `src/config.rs` — colors, panel sizes, labels. Accent cyan ~#00C9CC.
- `src/ui/` — `top_bar`, `left_library`, `preview`, `inspector`, `timeline`.
- `src/widgets/` — painted icons (`icons`, `timeline_icons`), `chrome` controls, `cards`, `clip`, `scene`.
- `src/model/` — library tabs/cards, project tracks/clips.
- `src/state/ui_state.rs` — `UiState`: tabs, playhead, clip params.
- `src/backend.rs` — stub `EditorBackend` / `StubBackend`.

Invariants:
- No CapCut trademark in UI strings (test in `config`).
- Identifiers in English; comments in Russian; visible labels English to match CapCut desktop.
- Widgets are painter-drawn; avoid stock egui buttons for chrome.
- Demo project: empty text overlays, Cover video, audio clip.

See `mem:tech_stack`, `mem:conventions`, `mem:suggested_commands`, `mem:task_completion`.
