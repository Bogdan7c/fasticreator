# OpenCut

Rust/egui desktop editor whose UI is a static visual copy of CapCut desktop (not a brand clone: app name stays OpenCut).

Plan and current status live in `docs/ui-readiness.md` (21-step plan, boundaries, baseline commands/warnings, known limitations, open decisions). Update it after each step. Steps 01 (fixtures + baseline), 02 (document model: ids/time/settings/media), 03 (editor controller: typed commands, single mutation point), 04 (undo/redo, gesture transactions, savepoint/dirty), 05 (media service contract `src/media/`, controllable mock, frame presentation adapter) and 06 (versioned project file, round-trip Save/Open, five save states, background atomic write, File menu, unsaved-changes dialog, working autosave) are done; next is 07 (real input controls: mouse + keyboard, disabled semantics, numeric fields).

Document model details (types, invariants, per-module API): `mem:document-model`. History, gestures, savepoint and the UI action route: `mem:editor-history`.

Source map:
- `src/main.rs` — native window, decorations off, custom title bar; parses `--fixture <name>` / `--list-fixtures` and picks the dataset; declares modules.
- `src/app/` — `mod.rs` holds `EditorApp` (owns config, `UiState`, `EditorController`, `Box<dyn EditorBackend>`; `with_fixture(config, fixture)` splits the fixture into document (controller) + library (backend); `compose(&mut Ui)` draws the whole frame and is called both by `eframe::App::ui` and by headless tests. Panel calls return `Vec<EditorAction>`; `apply_actions` executes them through the controller; `tests.rs` holds the frame-level tests (split out when `app.rs` crossed 1000 lines), `follow_change` maps `DocumentChange` to UI state (selection, notices), `follow_gesture_input` handles Escape, `close_orphan_gesture` commits a gesture no panel confirmed, `resync_selection` prunes a stale `ClipId` after undo/redo; `pump_media` drives the media service each frame (clock, document stamp, events), `follow_media_event` hands frames to the presentation adapter and shows failures/cancellations as notices, `replace_document` starts a new media session (dead-coded for step 06). Frame-level tests: `tests.rs`; media-path tests: `media_tests.rs`. `#[cfg(test)] document()` exposes the controller document to tests.
- `src/editor/` — the single mutation point: `command.rs` (`EditorCommand`), `controller.rs` (`EditorController`), `outcome.rs` (`DocumentRevision`, `DocumentChange`, `CommandOutcome`), `error.rs` (`CommandError`), `history.rs`, `savepoint.rs`, `gesture.rs`, `action.rs` (`EditorAction`), tests in `tests/mod.rs` + `tests/history.rs`.
- `src/backend.rs` — `trait EditorBackend { library() }` + `StubBackend` holding only the fixture's `LibraryCatalog` (the document never lives here, and `editor` does not depend on it).
- `src/project_file/` — versioned project file (step 06): schema, encode/decode with typed errors, atomic `ProjectWriter`, `load_document` (file time + unresolved sources). `src/app/save_flow.rs` owns the project path, background write, autosave, file questions and `SaveEvent`s; `src/app/save_worker.rs` is the write thread; `src/app/picker.rs` is the file-chooser boundary (`rfd`); `src/ui/file_menu.rs` + `src/ui/confirm.rs` are the File menu and the unsaved-changes modal. Details: `mem:project-file`.
- `src/media/` — media service boundary (step 05): egui-free contract (`MediaIntent`, `MediaEvent`, `FrameImage`, `MediaCapabilities`), non-blocking `MediaProvider`, `MediaService` queue with stale-response filtering, controllable `MockMediaProvider`. `src/app/presentation.rs` owns the egui textures of frames; `src/app/media_tests.rs` holds the frame-path tests. See `mem:media-services`.
- `src/model/` — `project/` (`mod.rs` read API, `editing.rs` owner commands, `tests.rs`), `ids`, `marker`, `time`, `rational`, `settings`, `media`, `clip_style`, `error`, `library`, `fixtures/`.
- `src/model/fixtures/` — all demo data: `mod.rs` (`FixtureId`, `CliRequest`, `parse_args`, `usage`, `Fixture::into_parts()`), `documents.rs`, `catalogs.rs`.
- `src/config.rs` — colors (incl. `theme.text_disabled` for unavailable controls), panel sizes, labels. Accent cyan ~#00C9CC. Frame size and fps belong to `ProjectSettings`.
- `src/ui/` — `top_bar` (shows `SaveState` words, no fake autosave clock), `left_library`, `preview`, `inspector` (returns actions, opens/commits gestures), `timeline` (toolbar buttons Undo/Redo wired with `HistoryButtons`), `status_bar` (playhead timecode fallback), `notices` (English texts for command/gesture/history results and `save_state_label`).
- `src/widgets/` — painted icons (`icons`, `timeline_icons`), `control` state layer (`InteractionPhase`, `Selection`, `Availability`, `ControlStyle`), `chrome` controls, `cards`, `clip`, `scene`.
- `src/state/` — `UiState` sub-states per zone (library, inspector, timeline, player) + selection/notice; `format_timecode(Time, FrameRate)`. Presentation only: selection, hover, zoom, playhead, tabs — never document content, history or the active gesture.

Boundaries:
- Demo data is created only in `src/model/fixtures/`; panels receive data as parameters and never build demo content while drawing.
- The document is owned by `EditorController`; `document()` is read-only and there is no `&mut Project` escape hatch. Panels return typed actions; only `EditorApp::apply_actions` calls the controller. A second entry point exists only for whole documents from outside: `Project::restore` (project file).
- History, savepoint and the active gesture live inside the controller, never in UI state or in the project file.
- The project file holds document content only (settings, sources, tracks, clips, ranges, style, markers). Save status lives in the controller (`SaveState` with five values), the project path lives in `app::save_flow::SaveFlow`, and workspace settings (autosave toggle included) never enter the file; persisting them is step 08.
- A save result is applied only by matching `SaveTicket`, and the savepoint baseline is the snapshot that was written, not the current document.
- Media services are a contract + controllable mock (`src/media/`, step 05); no live request is submitted from the window yet, and the preview still paints `widgets::scene::concert_frame` instead of a decoded frame (steps 12–13).
- Frames cross the boundary as domain pixels (`media::FrameImage`); `egui::TextureHandle` lives only in `app::presentation::FramePresentation`.
- Visible timeline range is presentation: it stays in UI state, never in the document (step 09).

Invariants:
- No CapCut trademark in UI strings (test in `config`).
- Identifiers in English; comments in Russian; visible labels English to match CapCut desktop.
- Widgets are painter-drawn; avoid stock egui buttons for chrome. Never toggle a widget's `Sense` between frames (egui loses the click); express unavailability with `Availability` + the panel refusing the action.
- Control state is typed: phase via `widgets::control::InteractionPhase`, model mark via `Selection`, availability via `Availability`.
- Default dataset `demo` keeps the reference look: 4 tracks, 2 clips, 1 media card.
- A clip's media kind must match the track kind (`TrackKindMismatch`); text clips live only on text tracks.
- One gesture = one history entry; `No-op` changes never create an entry; a new change after undo clears redo; history is capped at 64 entries.

Tests: `#[cfg(test)] mod tests` at the bottom of each file (or a `tests.rs`/`tests/` submodule). UI frame smoke tests, the headless click test and the gesture/drag/focus tests live in `src/app.rs::tests`; controller tests in `src/editor/tests/mod.rs`; history/gesture/savepoint acceptance tests in `src/editor/tests/history.rs`; model acceptance tests in `src/model/project/tests.rs`. Step-04 acceptance list: `docs/ui-readiness.md` §5.8; step-05: §5.9; step-06: §5.10. File/save tests: `src/project_file/tests/{round_trip,validation,storage}.rs`, `src/editor/savepoint.rs::tests`, `src/app/save_tests.rs`; shared test support lives in `src/test_support.rs` (`TempDir`, `FakeWriter`, `FlakyWriter`). Current baseline: 205 tests, `cargo check --all-targets` clean, 3 pre-existing clippy warnings, 10 files with pre-existing fmt deviations (`ui/top_bar.rs` became clean when rewritten).

Baseline visual references: `docs/baseline/ui-<fixture>-1360x780.png` (real window screenshots; headless shape dumps are NOT screenshots). Six fixtures: `demo`, `empty`, `clips-with-gaps`, `short-clips`, `mixed-media`, `vertical`. Re-captured in step 06 (File menu in the title bar; diff 217.611 px at 3% fuzz on `demo`, and a re-shot window matched the new baseline pixel-for-pixel). Earlier re-captures: step 02 (real document data) and step 04 (honest save label, dimmed Undo/Redo). Menus and modals need a second headless frame before their texts appear (egui `Area` sizing pass).

See `mem:document-model`, `mem:editor-history`, `mem:media-services`, `mem:tech_stack`, `mem:conventions`, `mem:suggested_commands`, `mem:task_completion`.
