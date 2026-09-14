# OpenCut

Rust/egui desktop editor whose UI is a static visual copy of CapCut desktop (not a brand clone: app name stays OpenCut).

Plan and current status live in `docs/ui-readiness.md` (21-step plan, boundaries, baseline commands/warnings, known limitations, open decisions). Update it after each step. Steps 01 (fixtures + baseline), 02 (document model), 03 (editor controller), 04 (undo/redo, gesture transactions), 05 (media service contract + mock), 06 (versioned project file, save states), 07 (full input controls), 08 (adaptive layout), 09 (timeline geometry), 10 (selection, move, trim, scrubbing), 11 (snapping, linked clips, main-track magnet, markers) and 12 (media library and import path) are done; next is 13 (preview and transport).

Document model details (types, invariants, per-module API): `mem:document-model`. History, gestures, savepoint and the UI action route: `mem:editor-history`. Control-layer contract and the numeric field: `mem:conventions` (section "Input control rules"). Workspace layout ownership: `mem:workspace-layout`. Timeline input, snapping, magnet, links and markers: `mem:timeline-interaction`, `mem:snapping-links-markers`. Library cards, import queue and the media drop receiver: `mem:library-media`. Media contract and mock: `mem:media-services`.

Source map:
- `src/main.rs` — native window (decorations off, custom title bar), `--fixture`/`--window WxH`/`--workspace <file>`/`--list-fixtures` parsed into `model::fixtures::RunRequest`/`CliRequest`, `EditorApp::start(config, run)`, declares modules (`mod library;` present, `mod backend;` gone).
- `src/app/` — `mod.rs` holds `EditorApp` (config, `UiState`, `EditorController`, `ImportQueue`, `MediaService`, `FramePresentation`, `SaveFlow`, `Workspace`; `compose(&mut Ui)` draws the whole frame for both the window and headless tests; `apply_actions`/`apply_timeline_actions`/`apply_library_actions` execute typed actions; `follow_change` reacts to `DocumentChange`; `follow_dropped_files`, `start_queued_probes`, `follow_import_event`, `resync_library_selection`). Tests: `tests.rs`, `layout_tests.rs`, `media_tests.rs`, `save_tests.rs`, `gesture_tests.rs`, `edit_modes_tests.rs`, `link_tests.rs`, `marker_tests.rs`, `library_tests.rs` (step 12).
- `src/library/` — media library: `tab.rs` (tabs/sections), `card.rs` (`CardKey`/`CardState`/`CardEntry`, `collect_cards`, `resolve_card`), `import.rs` (`ImportQueue`), `query.rs` (`LibraryQuery`, filter/sort/view), `drag.rs` (`DraggedMedia`).
- `src/ui/left_library/` — panel: `mod.rs`, `actions.rs` (`LibraryAction`), `cards.rs`.
- `src/ui/timeline/drop_media.rs` — media drop receiver with preview and insert command.
- `src/workspace/` — layout settings owner (TOML fields, `UiScale`, `PanelId`, `PanelPlan`, `WorkspaceStore`).
- `src/atomic_file.rs` — one atomic byte-level file replace shared by project and workspace files.
- `src/editor/` — the single mutation point: `command.rs`, `controller.rs`, `outcome.rs`, `error.rs`, `history.rs`, `savepoint.rs`, `gesture.rs`, `action.rs`.
- `src/project_file/` — versioned project file + `src/app/save_flow.rs`, `save_worker.rs`, `picker.rs`, `src/ui/file_menu.rs`, `src/ui/confirm.rs`.
- `src/media/` — media service boundary (egui-free) + mock; `src/app/import_flow.rs` — import flow; `src/app/presentation.rs` owns egui textures.
- `src/model/` — `project/` (`mod.rs` read API, `editing.rs` owner commands, `sources.rs` media sources, `placement.rs` placement plans, `link.rs`, `ripple.rs`, `restore.rs`, `tests.rs`), `ids`, `marker`, `time`, `rational`, `settings`, `media`, `clip_style`, `error`, `fixtures/`.
- `src/config.rs` — theme colors, `LayoutConfig`, `TIMELINE_SNAP_THRESHOLD_PX`. Frame size and fps belong to `ProjectSettings`.
- `src/ui/` — `top_bar`, `preview`, `inspector`, `timeline/`, `status_bar`, `layout_menu`, `window_frame`, `notices`.
- `src/timeline/` — window-free timeline geometry: `view.rs`, `ruler.rs`, `layout.rs`, `scrollbar.rs`, `snap.rs`.
- `src/widgets/` — `control`, `number_field`, `chrome`, `menu`, `overflow`, `clip`, `scene`, `icons`, `timeline_icons`.
- `src/state/` — `UiState` sub-states per zone + `selection`, `drag`, `marker`, `library`.

Boundaries:
- Demo data is created only in `src/model/fixtures/`; panels receive data as parameters and never build demo content while drawing.
- The document is owned by `EditorController`; `document()` is read-only and there is no `&mut Project` escape hatch. Panels return typed actions; only `EditorApp::apply_actions`/`apply_timeline_actions`/`apply_library_actions` call the controller. A second entry point exists only for whole documents from outside: `Project::restore` (project file).
- Library cards are a **view** on material: a card key is `CardKey::Source(MediaId)` or `CardKey::Import(ImportId)`. `AssetCard`/`LibraryCatalog`/`model/fixtures/catalogs.rs`/`EditorBackend` were deleted in step 12.
- Unfinished imports live in `ImportQueue` inside `EditorApp`, never in the document or the project file. Only a confirmed `SourceReport` becomes a `MediaSource` (command `AddMediaSource`).
- Source removal policy is typed (`MediaRemovalPolicy::RefuseWhenInUse`) and checked by `Project::plan_media_removal`; the command carries the policy.
- History, savepoint and the active gesture live inside the controller, never in UI state or in the project file.
- Save status lives in the controller (`SaveState`), the project path in `app::save_flow::SaveFlow`; layout state lives in `workspace::Workspace` and `~/.config/opencut/workspace.toml`.
- Media services are a contract + controllable mock; the preview still paints `widgets::scene::concert_frame` (step 13).
- Control availability and keyboard focus belong to the control layer: a panel passes `Availability` (with reason) and the control blocks input itself.
- Layout changes go only through `LayoutAction`/`WorkspaceAction`.
- Visible timeline range is presentation: `state::timeline::TimelineState` (+ `frozen_scale` while a gesture is open) and `TimelineView`; all time↔pixel maths lives in `timeline::*`; snapping in `timeline::snap`.
- Linked clips are explicit document data (`Clip::link`); the main-track magnet is a read-only plan (`model::project::ripple`).

Invariants:
- No CapCut trademark in UI strings (test in `config`).
- Identifiers in English; comments in Russian; visible labels English to match CapCut desktop.
- Widgets are painter-drawn; avoid stock egui buttons for chrome (stock `TextEdit` inside a drawn field is allowed).
- Control state is typed and its marks are independent: phase, model mark, availability (with reason), keyboard focus.
- The center zone never gets a zero or negative size; a panel's content must not widen the panel.
- Library: a different tab, a different filter or an empty search must never reassign the selected card (selection is by value, not by list position). A source without a path is **not** offline by itself — unavailability comes from `SaveFlow::unresolved_sources()`.
- Import order: file path → analysis → confirmed report → document source. The file extension is never presented as a confirmed codec, the name never as a duration. The report's streams become `MediaSource.streams`; a clip fixes its chosen stream (`Clip.stream`), which must exist in the source (`StreamNotInSource`) and defines the clip's material kind for track checks. The project file persists the clip stream (media clips only — a text clip claims none); a legacy file without it derives the stream from the source's primary kind (the old format knew one stream per source), so a legacy wrong-kind track keeps the old `TrackKindMismatch` reason. A source without any stream is rejected (`ModelError::EmptyStreams`). The drop takes the source's primary stream (`source.kind()`).
- Inserting a clip from the UI (`EditorCommand::InsertClip` → `Project::insert_clip_checked`) rejects overlap on the main track; `Project::add_clip` (fixtures, project file, rule tests) does not check placement.
- Default dataset `demo` keeps the reference look; all `docs/baseline/*.png` were re-captured in step 12 because the library zone changed by design.
- A clip's media kind must match the track kind; text clips live only on text tracks.
- One gesture = one history entry; `No-op` changes never create an entry; a new change after undo clears redo; history is capped at 64 entries.
- Snapping threshold is measured in screen points and converted through `TimelineView`; the choice among nearby targets is deterministic.
- A linked group always spans different tracks; a malformed file with two members on one track is rejected by `Project::restore`.
- With the magnet on, edits stay on one (main) track: a track change or a multi-track group move is refused, never half-applied.

Tests: `#[cfg(test)] mod tests` at the bottom of each file (or a `tests.rs`/`tests/` submodule). Acceptance lists: step 04 §5.8, 05 §5.9, 06 §5.10, 07 §5.11, 08 §5.12, 09 §5.13, 10 §5.14, 11 §5.15, 12 §5.16. Current baseline: 447 tests, `cargo check --all-targets` clean, 2 pre-existing clippy warnings (`state/ui_state.rs`, `widgets/chrome.rs`), 3 pre-existing fmt deviations (`ui/status_bar.rs`, `widgets/{icons,scene}.rs`).

Baseline visual references: `docs/baseline/ui-<fixture>-1360x780.png` plus named sizes/scales. Helper `/tmp/shot.sh` parks the cursor via KWin and captures with `spectacle -b -n -a` (its fixture keys are demo, empty, clips-with-gaps, short-clips, mixed-media, vertical). Screenshots are only reproducible with the pointer parked away from the window.

See `mem:document-model`, `mem:editor-history`, `mem:media-services`, `mem:library-media`, `mem:workspace-layout`, `mem:timeline-geometry`, `mem:timeline-interaction`, `mem:snapping-links-markers`, `mem:tech_stack`, `mem:conventions`, `mem:suggested_commands`, `mem:task_completion`.
