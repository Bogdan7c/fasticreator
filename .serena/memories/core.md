# OpenCut

Rust/egui desktop editor whose UI is a static visual copy of CapCut desktop (not a brand clone: app name stays OpenCut).

Plan and current status live in `docs/ui-readiness.md` (21-step plan, boundaries, baseline commands/warnings, known limitations, open decisions). Update it after each step. Steps 01 (fixtures + baseline), 02 (document model: ids/time/settings/media), 03 (editor controller: typed commands, single mutation point), 04 (undo/redo, gesture transactions, savepoint/dirty), 05 (media service contract `src/media/`, controllable mock, frame presentation adapter), 06 (versioned project file, round-trip Save/Open, five save states, background atomic write, File menu, unsaved-changes dialog, working autosave) and 07 (full input controls: independent selected/available/focused marks, disabled blocks mouse + keyboard with a reason, real numeric field with typing/drag/precision/step/units/range/mixed, visible keyboard focus, accessibility names) are done; next is 08 (adaptive workspace layout).

Document model details (types, invariants, per-module API): `mem:document-model`. History, gestures, savepoint and the UI action route: `mem:editor-history`. Control-layer contract and the numeric field: `mem:conventions` (section "Input control rules").

Source map:
- `src/main.rs` — native window, decorations off, custom title bar; parses `--fixture <name>` / `--list-fixtures` and picks the dataset; declares modules.
- `src/app/` — `mod.rs` holds `EditorApp` (owns config, `UiState`, `EditorController`, `Box<dyn EditorBackend>`; `with_fixture(config, fixture)` splits the fixture into document (controller) + library (backend); `compose(&mut Ui)` draws the whole frame and is called both by `eframe::App::ui` and by headless tests. Panel calls return `Vec<EditorAction>`; `apply_actions` executes them through the controller; `history_availability(can_act, gesture_open, empty_reason)` builds the availability of the Undo/Redo buttons with its reason; `follow_change`/`follow_gesture_input`/`close_orphan_gesture`/`resync_selection` map controller results to UI state; `pump_media` drives the media service each frame. Frame-level tests: `tests.rs`; media-path tests: `media_tests.rs`; save-path tests: `save_tests.rs`.
- `src/editor/` — the single mutation point: `command.rs` (`EditorCommand`), `controller.rs` (`EditorController`), `outcome.rs`, `error.rs`, `history.rs`, `savepoint.rs`, `gesture.rs`, `action.rs` (`EditorAction`), tests in `tests/mod.rs` + `tests/history.rs`.
- `src/backend.rs` — `trait EditorBackend { library() }` + `StubBackend` holding only the fixture's `LibraryCatalog`.
- `src/project_file/` — versioned project file (step 06) + `src/app/save_flow.rs`, `src/app/save_worker.rs`, `src/app/picker.rs`, `src/ui/file_menu.rs`, `src/ui/confirm.rs`. Details: `mem:project-file`.
- `src/media/` — media service boundary (step 05), egui-free; `src/app/presentation.rs` owns the egui textures. See `mem:media-services`.
- `src/model/` — `project/` (`mod.rs` read API, `editing.rs` owner commands, `restore.rs`, `tests.rs`), `ids`, `marker`, `time`, `rational`, `settings`, `media`, `clip_style`, `error`, `library`, `fixtures/`. `Speed` exposes `from_multiplier`/`from_ratio`/`ratio`/`multiplier` (its display label was removed in step 07).
- `src/config.rs` — colors (incl. `theme.text_disabled` and `theme.focus_ring`), panel sizes, labels. Frame size and fps belong to `ProjectSettings`.
- `src/ui/` — `top_bar`, `left_library`, `preview`, `inspector`, `timeline`, `status_bar`, `notices` (all user-visible English texts, incl. history unavailability reasons).
- `src/widgets/` — `control` (marks, styles, `allocate_control`, `focus_stroke`, `accessible_label`), `number_field` (numeric input), `chrome` (painted buttons/sliders/tabs/toggles/search + `draw_focus_ring`), `cards`, `clip`, `scene`, `icons`, `timeline_icons`. Library cards, clip chips, library tabs and section rows draw the shared focus ring; clip chips and tabs also report accessible names.
- `src/state/` — `UiState` sub-states per zone + selection/notice; presentation only, never document content, history or the active gesture. Numeric text drafts deliberately live in egui temp data, not here.

Boundaries:
- Demo data is created only in `src/model/fixtures/`; panels receive data as parameters and never build demo content while drawing.
- The document is owned by `EditorController`; `document()` is read-only and there is no `&mut Project` escape hatch. Panels return typed actions; only `EditorApp::apply_actions` calls the controller. A second entry point exists only for whole documents from outside: `Project::restore` (project file).
- History, savepoint and the active gesture live inside the controller, never in UI state or in the project file.
- Save status lives in the controller (`SaveState`), the project path in `app::save_flow::SaveFlow`; workspace settings (autosave toggle included) never enter the file; persisting them is step 08.
- Media services are a contract + controllable mock; the preview still paints `widgets::scene::concert_frame` instead of a decoded frame (steps 12–13).
- Frames cross the boundary as domain pixels; `egui::TextureHandle` lives only in `app::presentation::FramePresentation`.
- Control availability and keyboard focus belong to the control layer: a panel passes `Availability` (with reason) and the control blocks input itself; panels must not re-check availability, and the widget id must not depend on availability.
- Visible timeline range is presentation: it stays in UI state, never in the document (step 09).

Invariants:
- No CapCut trademark in UI strings (test in `config`).
- Identifiers in English; comments in Russian; visible labels English to match CapCut desktop.
- Widgets are painter-drawn; avoid stock egui buttons for chrome (stock `TextEdit` inside a drawn field is allowed).
- Control state is typed and its marks are independent: phase (`InteractionPhase`), model mark (`Selection`), availability (`Availability` with reason), keyboard focus (`Focus`); `ControlState::{of, from_marks}` are the only constructors.
- A disabled control gets neither mouse nor keyboard: it is allocated through `allocate_control`, stays out of the Tab order and shows its reason in the tooltip/accessible name.
- `Sense` never changes between frames, and one layout id is consumed in both the enabled and the disabled path.
- Default dataset `demo` keeps the reference look: 4 tracks, 2 clips, 1 media card; the default frame (no selection) is pixel-identical to `docs/baseline/ui-demo-1360x780.png`.
- A clip's media kind must match the track kind; text clips live only on text tracks.
- One gesture = one history entry; `No-op` changes never create an entry; a new change after undo clears redo; history is capped at 64 entries. Typing a number commits once and is not a gesture.
- A property row stores its value at the precision the field shows (`NumberSpec::normalize_value`).

Tests: `#[cfg(test)] mod tests` at the bottom of each file (or a `tests.rs`/`tests/` submodule). UI frame smoke tests, headless click/drag/focus tests and the numeric-field route tests live in `src/app/tests.rs`; control-layer contract tests in `src/widgets/control.rs`; numeric field tests in `src/widgets/number_field.rs`; timeline toolbar keyboard/mouse tests in `src/ui/timeline.rs`; controller tests in `src/editor/tests/mod.rs`; history/gesture/savepoint acceptance in `src/editor/tests/history.rs`; model acceptance in `src/model/project/tests.rs`. Step-04 acceptance list: `docs/ui-readiness.md` §5.8; step-05: §5.9; step-06: §5.10; step-07: §5.11. Current baseline: 226 tests, `cargo check --all-targets` clean, 3 pre-existing clippy warnings, 5 files with pre-existing fmt deviations (`ui/{preview,status_bar}.rs`, `widgets/{icons,scene,timeline_icons}.rs`).

Baseline visual references: `docs/baseline/ui-<fixture>-1360x780.png` (real window screenshots; headless shape dumps are NOT screenshots). Six fixtures: `demo`, `empty`, `clips-with-gaps`, `short-clips`, `mixed-media`, `vertical`. Step 07 did not re-capture them: the default frame still matches pixel-for-pixel (`compare -metric AE -fuzz 3%` = 0); the selected-clip inspector differs from the pre-step revision only in the Position row (195.683 px at 3% fuzz). Earlier re-captures: step 02, step 04, step 06. Menus and modals need a second headless frame before their texts appear (egui `Area` sizing pass).

See `mem:document-model`, `mem:editor-history`, `mem:media-services`, `mem:tech_stack`, `mem:conventions`, `mem:suggested_commands`, `mem:task_completion`.
