# OpenCut

Rust/egui desktop editor whose UI is a static visual copy of CapCut desktop (not a brand clone: app name stays OpenCut).

Plan and current status live in `docs/ui-readiness.md` (21-step plan, boundaries, baseline commands/warnings, known limitations, open decisions). Update it after each step. Steps 01 (fixtures + baseline), 02 (document model: ids/time/settings/media) and 03 (editor controller: typed commands, single mutation point) are done; next is 04 (undo/redo + gesture transactions).

Document model details (types, invariants, per-module API): `mem:document-model`.

Source map:
- `src/main.rs` — native window, decorations off, custom title bar; parses `--fixture <name>` / `--list-fixtures` and picks the dataset; declares modules.
- `src/app.rs` — `EditorApp` owns config, `UiState`, `EditorController`, `Box<dyn EditorBackend>`; `with_fixture(config, fixture)` splits the fixture into document (controller) + library (backend); `compose(&mut Ui)` draws the whole frame and is called both by `eframe::App::ui` and by headless tests. Panel calls return `Vec<EditorCommand>`; `apply_commands` applies them through the controller and `follow_change` maps `DocumentChange` to UI state (selection, notices). `#[cfg(test)] document()` exposes the controller document to tests.
- `src/editor/` — the single mutation point: `command.rs` (`EditorCommand`), `controller.rs` (`EditorController`), `outcome.rs` (`DocumentRevision`, `DocumentChange`, `CommandOutcome`), `error.rs` (`CommandError`), `tests.rs`.
- `src/backend.rs` — `trait EditorBackend { library() }` + `StubBackend` holding only the fixture's `LibraryCatalog` (media services arrive in step 05; the document never lives here).
- `src/model/` — `project/` (`mod.rs` read API, `editing.rs` owner commands, `tests.rs`), `ids`, `marker`, `time`, `rational`, `settings`, `media`, `clip_style`, `error`, `library`, `fixtures/`.
- `src/model/fixtures/` — all demo data: `mod.rs` (`FixtureId`, `CliRequest`, `parse_args`, `usage`, `Fixture::into_parts()`), `documents.rs`, `catalogs.rs`.
- `src/config.rs` — colors, panel sizes, labels. Accent cyan ~#00C9CC. No media/aspect constants here: frame size and fps belong to `ProjectSettings`.
- `src/ui/` — `top_bar`, `left_library`, `preview`, `inspector`, `timeline`, `status_bar`, `notices` (English texts for command results).
- `src/widgets/` — painted icons (`icons`, `timeline_icons`), `control` state layer, `chrome` controls, `cards`, `clip`, `scene`.
- `src/state/` — `UiState` sub-states per zone (library, inspector, timeline, player) + selection/notice; `format_timecode(Time, FrameRate)`. Holds presentation only: selection, hover, zoom, playhead, tabs, gesture flags — never document content (markers moved to the document in step 03).

Boundaries:
- Demo data is created only in `src/model/fixtures/`; panels receive data as parameters (`left_library::show(..., cards: &[AssetCard])`) and never build demo content while drawing.
- The document is owned by `EditorController`; `document()` is read-only and there is no `&mut Project` escape hatch. Panels return typed commands; only `EditorApp::apply_commands` calls `EditorController::apply`.
- No media services yet (step 05); preview is a painted scene (`widgets::scene::concert_frame`), not a decoded frame.
- Visible timeline range is presentation: it stays in UI state, never in the document (step 09).

Invariants:
- No CapCut trademark in UI strings (test in `config`).
- Identifiers in English; comments in Russian; visible labels English to match CapCut desktop.
- Widgets are painter-drawn; avoid stock egui buttons for chrome.
- Control state is typed: phase via `widgets::control::InteractionPhase`, model mark via `Selection`.
- Default dataset `demo` keeps the reference look: 4 tracks, 2 clips, 1 media card.
- A clip's media kind must match the track kind (`TrackKindMismatch`); text clips live only on text tracks.

Tests: `#[cfg(test)] mod tests` at the bottom of each file (or `*_tests.rs` via `mod tests;`). UI frame smoke tests and the headless click test live in `src/app.rs::tests`; controller tests in `src/editor/tests.rs`; model acceptance tests in `src/model/project/tests.rs`. Step-03 acceptance list: `docs/ui-readiness.md` §5.3.

Baseline visual references: `docs/baseline/ui-<fixture>-1360x780.png` (real window screenshots; headless shape dumps are NOT screenshots). Six fixtures: `demo`, `empty`, `clips-with-gaps`, `short-clips`, `mixed-media`, `vertical`.

See `mem:document-model`, `mem:tech_stack`, `mem:conventions`, `mem:suggested_commands`, `mem:task_completion`.
