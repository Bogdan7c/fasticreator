# OpenCut

Rust/egui desktop editor whose UI is a static visual copy of CapCut desktop (not a brand clone: app name stays OpenCut).

Plan and current status live in `docs/ui-readiness.md` (21-step plan, boundaries, baseline commands/warnings, known limitations, open decisions). Update it after each step. Steps 01 (fixtures + baseline), 02 (document model), 03 (editor controller), 04 (undo/redo, gesture transactions), 05 (media service contract + mock), 06 (versioned project file, save states), 07 (full input controls), 08 (adaptive layout), 09 (timeline geometry), 10 (selection, move, trim, scrubbing) and 11 (snapping, linked clips, main-track magnet, markers) are done; next is 12 (media library and import path).

Document model details (types, invariants, per-module API): `mem:document-model`. History, gestures, savepoint and the UI action route: `mem:editor-history`. Control-layer contract and the numeric field: `mem:conventions` (section "Input control rules"). Workspace layout ownership: `mem:workspace-layout`. Timeline input, snapping, magnet, links and markers: `mem:timeline-interaction`, `mem:snapping-links-markers`.

Source map:
- `src/main.rs` — native window (decorations off, custom title bar), `--fixture`/`--window WxH`/`--workspace <file>`/`--list-fixtures` parsed into `model::fixtures::RunRequest`/`CliRequest`, `EditorApp::start(config, run)`, declares modules.
- `src/app/` — `mod.rs` holds `EditorApp` (config, `UiState`, `EditorController`, `Box<dyn EditorBackend>`, `Workspace`; `compose(&mut Ui)` draws the whole frame for both the window and headless tests; `apply_actions`/`apply_timeline_actions` execute typed actions; `follow_change` reacts to `DocumentChange` including markers). Tests: `tests.rs`, `layout_tests.rs`, `media_tests.rs`, `save_tests.rs`, `gesture_tests.rs` (step 10), `edit_modes_tests.rs`/`link_tests.rs`/`marker_tests.rs` (step 11).
- `src/workspace/` — layout settings owner (TOML fields, `UiScale`, `PanelId`, `PanelPlan`, `WorkspaceStore`).
- `src/atomic_file.rs` — one atomic byte-level file replace shared by project and workspace files.
- `src/editor/` — the single mutation point: `command.rs`, `controller.rs`, `outcome.rs`, `error.rs`, `history.rs`, `savepoint.rs`, `gesture.rs`, `action.rs`.
- `src/backend.rs` — `trait EditorBackend { library() }` + `StubBackend`.
- `src/project_file/` — versioned project file + `src/app/save_flow.rs`, `save_worker.rs`, `picker.rs`, `src/ui/file_menu.rs`, `src/ui/confirm.rs`.
- `src/media/` — media service boundary (egui-free)+ mock; `src/app/presentation.rs` owns egui textures.
- `src/model/` — `project/` (`mod.rs` read API, `editing.rs` owner commands, `placement.rs` placement plans, `link.rs` linked-pair plans, `ripple.rs` main-track magnet, `restore.rs`, `tests.rs`), `ids` (`ClipId`/`TrackId`/`MediaId`/`MarkerId`/`LinkGroupId`), `marker`, `time`, `rational`, `settings`, `media`, `clip_style`, `error`, `library`, `fixtures/`.
- `src/config.rs` — theme colors, `LayoutConfig` (panel sizes/minimums, `TIMELINE_SNAP_THRESHOLD_PX`), labels. Frame size and fps belong to `ProjectSettings`.
- `src/ui/` — `top_bar`, `left_library`, `preview`, `inspector`, `timeline/` (`mod.rs`, `toolbar.rs`, `ruler.rs`, `marker_editor.rs`, `tracks.rs`, `clips.rs`, `grab.rs`, `rows.rs`, `scrollbar.rs`, `delete.rs`, `gesture/` directory), `status_bar`, `layout_menu`, `window_frame`, `notices`.
- `src/timeline/` — window-free timeline geometry: `view.rs`, `ruler.rs`, `layout.rs`, `scrollbar.rs`, `snap.rs` (snapping math).
- `src/widgets/` — `control`, `number_field`, `chrome`, `menu`, `overflow`, `cards`, `clip`, `scene`, `icons`, `timeline_icons`.
- `src/state/` — `UiState` sub-states per zone + `selection`, `drag`, `marker` (marker selection/gesture); presentation only, never document content, history or the active gesture.

Boundaries:
- Demo data is created only in `src/model/fixtures/`; panels receive data as parameters and never build demo content while drawing.
- The document is owned by `EditorController`; `document()` is read-only and there is no `&mut Project` escape hatch. Panels return typed actions; only `EditorApp::apply_actions` calls the controller. A second entry point exists only for whole documents from outside: `Project::restore` (project file).
- History, savepoint and the active gesture live inside the controller, never in UI state or in the project file.
- Save status lives in the controller (`SaveState`), the project path in `app::save_flow::SaveFlow`; layout state lives in `workspace::Workspace` and `~/.config/opencut/workspace.toml`.
- Media services are a contract + controllable mock; the preview still paints `widgets::scene::concert_frame` (steps 12–13).
- Control availability and keyboard focus belong to the control layer: a panel passes `Availability` (with reason) and the control blocks input itself.
- Layout changes go only through `LayoutAction`/`WorkspaceAction` (menu Layout → app → `Workspace::apply`).
- Visible timeline range is presentation: `state::timeline::TimelineState` (+ `frozen_scale` while a gesture is open) and `TimelineView`; never in the document or in `workspace.toml`. All time↔pixel maths lives in `timeline::*`; snapping lives in `timeline::snap`.
- Linked clips are explicit document data (`Clip::link`), never inferred from neighbours; link consequences are planned by `model::project::link` and applied as one `EditorCommand::Group`.
- The main-track magnet is a read-only plan (`model::project::ripple`): it returns typed steps or a refusal, and the caller applies them as one action.

Invariants:
- No CapCut trademark in UI strings (test in `config`).
- Identifiers in English; comments in Russian; visible labels English to match CapCut desktop.
- Widgets are painter-drawn; avoid stock egui buttons for chrome (stock `TextEdit` inside a drawn field is allowed).
- Control state is typed and its marks are independent: phase, model mark, availability (with reason), keyboard focus.
- The center zone never gets a zero or negative size; a panel's content must not widen the panel.
- Default dataset `demo` keeps the reference look: the default frame (no selection) differs from `docs/baseline/ui-demo-1360x780.png` only by the step-11 toolbar button (153.362 px at fuzz 3 %; toolbar row only).
- A clip's media kind must match the track kind; text clips live only on text tracks.
- One gesture = one history entry; `No-op` changes never create an entry; a new change after undo clears redo; history is capped at 64 entries. Typing a number commits once and is not a gesture.
- Snapping threshold is measured in screen points and converted through `TimelineView`; the choice among nearby targets is deterministic (distance in ticks → kind weight → time).
- A linked group always spans different tracks; a malformed file with two members on one track is rejected by `Project::restore`.
- With the magnet on, edits stay on one (main) track: a track change or a multi-track group move is refused, never half-applied.

Tests: `#[cfg(test)] mod tests` at the bottom of each file (or a `tests.rs`/`tests/` submodule). Acceptance lists: step 04 §5.8, 05 §5.9, 06 §5.10, 07 §5.11, 08 §5.12, 09 §5.13, 10 §5.14, 11 §5.15. Current baseline: 413 tests, `cargo check --all-targets` clean, 2 pre-existing clippy warnings (`state/ui_state.rs`, `widgets/chrome.rs`), 3 pre-existing fmt deviations (`ui/status_bar.rs`, `widgets/{icons,scene}.rs`).

Baseline visual references: `docs/baseline/ui-<fixture>-1360x780.png` plus named sizes/scales (1200×640, 1366×768, 1920×1080, UI scale 125/150 %, `ui-demo-1200x640-selected-clip.png`). All were re-captured in step 11. Helper `/tmp/shot.sh <fixture> <WxH> <scale> <out.png>` parks the cursor via KWin and captures with `spectacle -b -n -a`; the flat workspace TOML is written by the script. Screenshots are only reproducible with the pointer parked away from the window (egui draws tooltips where the cursor is).

See `mem:document-model`, `mem:editor-history`, `mem:media-services`, `mem:workspace-layout`, `mem:timeline-geometry`, `mem:timeline-interaction`, `mem:snapping-links-markers`, `mem:tech_stack`, `mem:conventions`, `mem:suggested_commands`, `mem:task_completion`.
