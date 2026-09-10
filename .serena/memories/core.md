# OpenCut

Rust/egui desktop editor whose UI is a static visual copy of CapCut desktop (not a brand clone: app name stays OpenCut).

Plan and current status live in `docs/ui-readiness.md` (21-step plan, boundaries, baseline commands/warnings, known limitations, open decisions). Update it after each step. Steps 01 (fixtures + baseline), 02 (document model: ids/time/settings/media), 03 (editor controller: typed commands, single mutation point), 04 (undo/redo, gesture transactions, savepoint/dirty), 05 (media service contract `src/media/`, controllable mock, frame presentation adapter), 06 (versioned project file, round-trip Save/Open, five save states, background atomic write, File menu, unsaved-changes dialog, working autosave), 07 (full input controls: independent selected/available/focused marks, disabled blocks mouse + keyboard with a reason, real numeric field with typing/drag/precision/step/units/range/mixed, visible keyboard focus, accessibility names) and 08 (adaptive workspace layout: resizable panels with agreed limits, scrolling inspector/toolbars/tab strips, workspace settings file, UI scale menu, window edge resize handles) are done; next is 09 (timeline geometry: `TimelineTransform`).

Document model details (types, invariants, per-module API): `mem:document-model`. History, gestures, savepoint and the UI action route: `mem:editor-history`. Control-layer contract and the numeric field: `mem:conventions` (section "Input control rules"). Workspace layout ownership, limits, overflow strips and window chrome: `mem:workspace-layout`.

Source map:
- `src/main.rs` — native window (decorations off, custom title bar), `--fixture`/`--window WxH`/`--workspace <file>`/`--list-fixtures` parsed into `model::fixtures::RunRequest`/`CliRequest`, `EditorApp::start(config, run)`, declares modules.
- `src/app/` — `mod.rs` holds `EditorApp` (config, `UiState`, `EditorController`, `Box<dyn EditorBackend>`, `Workspace`; `compose(&mut Ui)` draws the whole frame for both the window and headless tests; `ensure_theme` applies the theme once per context; `apply_actions`/`apply_top_bar_actions` execute typed actions, including viewport commands). `layout.rs` builds the panels from the layout plan. Tests: `tests.rs` (frames, clicks, drags), `layout_tests.rs` (layout/scale/panel widths), `media_tests.rs`, `save_tests.rs`.
- `src/workspace/` — layout settings owner: `settings.rs` (TOML fields, `UiScale`, `PanelId`), `limits.rs` (`PanelPlan`, `PanelVisibility`), `store.rs` (`WorkspaceStore`, `WorkspaceError`, TOML `encode`/`decode`), `mod.rs` (`Workspace`, `LayoutAction`, debounced write, scale application, `take_new_complaint`), `tests.rs`.
- `src/atomic_file.rs` — one atomic byte-level file replace (temp file next to target, fsync, rename) shared by the project file and the workspace file.
- `src/editor/` — the single mutation point: `command.rs`, `controller.rs`, `outcome.rs`, `error.rs`, `history.rs`, `savepoint.rs`, `gesture.rs`, `action.rs` (`EditorAction`), tests in `tests/mod.rs` + `tests/history.rs`.
- `src/backend.rs` — `trait EditorBackend { library() }` + `StubBackend` holding only the fixture's `LibraryCatalog`.
- `src/project_file/` — versioned project file (step 06) + `src/app/save_flow.rs`, `src/app/save_worker.rs`, `src/app/picker.rs`, `src/ui/file_menu.rs`, `src/ui/confirm.rs`. Details: `mem:project-file`.
- `src/media/` — media service boundary (step 05), egui-free; `src/app/presentation.rs` owns the egui textures. See `mem:media-services`.
- `src/model/` — `project/` (`mod.rs` read API, `editing.rs` owner commands, `restore.rs`, `tests.rs`), `ids`, `marker`, `time`, `rational`, `settings`, `media`, `clip_style`, `error`, `library`, `fixtures/` (also the CLI: `Fixtures`, `RunRequest`, `parse_args`, `usage`). `Speed` exposes `from_multiplier`/`from_ratio`/`ratio`/`multiplier` (its display label was removed in step 07).
- `src/config.rs` — theme colors, `LayoutConfig` (heights/widths, minimums for panels and center, `TARGET_CENTER_WIDTH`, shares for tiny windows), labels. Frame size and fps belong to `ProjectSettings`.
- `src/ui/` — `top_bar` (pinned block + scrolling strip, `TopBarAction`), `left_library` (scrolling tab row, adaptive grid), `preview` (`fit_frame` geometry), `inspector` (scrolling body, scrolling tab/subtab/align rows), `timeline` (toolbar with pinned right block), `status_bar`, `layout_menu`, `window_frame`, `notices` (all user-visible English texts).
- `src/widgets/` — `control`, `number_field`, `chrome` (painted controls + `export_button_size`/`outline_button_size`), `menu` (shared popup chrome), `overflow` (`overflow_bar`, `bar_with_pinned_right`), `cards`, `clip`, `scene`, `icons`, `timeline_icons`.
- `src/state/` — `UiState` sub-states per zone + selection/notice; presentation only, never document content, history or the active gesture.

Boundaries:
- Demo data is created only in `src/model/fixtures/`; panels receive data as parameters and never build demo content while drawing.
- The document is owned by `EditorController`; `document()` is read-only and there is no `&mut Project` escape hatch. Panels return typed actions; only `EditorApp::apply_actions` calls the controller. A second entry point exists only for whole documents from outside: `Project::restore` (project file).
- History, savepoint and the active gesture live inside the controller, never in UI state or in the project file.
- Save status lives in the controller (`SaveState`), the project path in `app::save_flow::SaveFlow`; layout state (panel sizes/visibility, UI scale) lives in `workspace::Workspace` and in `~/.config/opencut/workspace.toml`, never in the project file.
- Media services are a contract + controllable mock; the preview still paints `widgets::scene::concert_frame` instead of a decoded frame (steps 12–13).
- Frames cross the boundary as domain pixels; `egui::TextureHandle` lives only in `app::presentation::FramePresentation`.
- Control availability and keyboard focus belong to the control layer: a panel passes `Availability` (with reason) and the control blocks input itself; panels must not re-check availability, and the widget id must not depend on availability.
- Layout changes go only through `LayoutAction` (menu Layout → app → `Workspace::apply`); panels read sizes/limits from `Workspace::slot`, never compute them.
- Visible timeline range is presentation: it stays in UI state, never in the document (step 09).

Invariants:
- No CapCut trademark in UI strings (test in `config`).
- Identifiers in English; comments in Russian; visible labels English to match CapCut desktop.
- Widgets are painter-drawn; avoid stock egui buttons for chrome (stock `TextEdit` inside a drawn field is allowed).
- Control state is typed and its marks are independent: phase, model mark, availability (with reason), keyboard focus; `ControlState::{of, from_marks}` are the only constructors. `Sense` never changes between frames.
- The center zone never gets a zero or negative size: `PanelPlan` clamps panels, gives a hidden panel zero size, and computes the inspector ceiling from the already-clamped library size.
- A panel's content must not widen the panel: the panel is sized from its content, so overflowing rows must scroll (or reduce their item count) and each panel closure ends with `ui.take_available_space()`.
- A layout bar must allocate its row in the parent layout; drawing into a `Ui::new_child` alone overlays the next content and steals its hover/clicks.
- Default dataset `demo` keeps the reference look: 4 tracks, 2 clips, 1 media card; the default frame (no selection) is pixel-identical to `docs/baseline/ui-demo-1360x780.png`.
- A clip's media kind must match the track kind; text clips live only on text tracks.
- One gesture = one history entry; `No-op` changes never create an entry; a new change after undo clears redo; history is capped at 64 entries. Typing a number commits once and is not a gesture.
- A property row stores its value at the precision the field shows (`NumberSpec::normalize_value`).

Tests: `#[cfg(test)] mod tests` at the bottom of each file (or a `tests.rs`/`tests/` submodule). UI frame smoke tests, headless click/drag/focus tests and the numeric-field route tests live in `src/app/tests.rs`; layout/scale tests in `src/app/layout_tests.rs`; control-layer contract tests in `src/widgets/control.rs`; numeric field tests in `src/widgets/number_field.rs`; timeline toolbar keyboard/mouse tests in `src/ui/timeline.rs`; controller tests in `src/editor/tests/mod.rs`; history/gesture/savepoint acceptance in `src/editor/tests/history.rs`; model acceptance in `src/model/project/tests.rs`. Acceptance lists: step 04 `docs/ui-readiness.md` §5.8, 05 §5.9, 06 §5.10, 07 §5.11, 08 §5.12. Current baseline: 272 tests, `cargo check --all-targets` clean, 2 pre-existing clippy warnings, 3 files with pre-existing fmt deviations (`ui/status_bar.rs`, `widgets/{icons,scene}.rs`).

Baseline visual references: `docs/baseline/ui-<fixture>-1360x780.png` plus step-08 shots at 1200×640 / 1366×768 and UI scale 125/150 % (real window screenshots; headless shape dumps are NOT screenshots). Six fixtures: `demo`, `empty`, `clips-with-gaps`, `short-clips`, `mixed-media`, `vertical`. Step 08 did not re-capture the 1360×780 set: the composition is unchanged (the top-bar button order was verified against the old shots by reading them). Menus and modals need a second headless frame before their texts appear (egui `Area` sizing pass).

See `mem:document-model`, `mem:editor-history`, `mem:media-services`, `mem:workspace-layout`, `mem:tech_stack`, `mem:conventions`, `mem:suggested_commands`, `mem:task_completion`.
