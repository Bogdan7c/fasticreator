# OpenCut

Rust/egui desktop editor whose UI is a static visual copy of CapCut desktop (not a brand clone: app name stays OpenCut).

Plan and current status live in `docs/ui-readiness.md` (21-step plan, boundaries, baseline commands/warnings, known limitations, open decisions). Update it after each step.

Source map:
- `src/main.rs` — native window, decorations off, custom title bar; parses `--fixture <name>` / `--list-fixtures` and picks the dataset.
- `src/app.rs` — `EditorApp` owns config, `UiState`, `Box<dyn EditorBackend>`; `with_fixture(config, fixture)` selects a dataset, `new(config)` = default; `compose(&mut Ui)` draws the whole frame and is called both by `eframe::App::ui` and by the headless frame test.
- `src/backend.rs` — `trait EditorBackend { project(), project_mut(), library() }` + `StubBackend` owning one `Fixture`.
- `src/model/fixtures/` — all demo data: `mod.rs` (`FixtureId`, `CliRequest`, `parse_args`, `usage`, `Fixture`, dispatch), `documents.rs` (project/track/clip content per scenario), `catalogs.rs` (library cards per scenario).
- `src/config.rs` — colors, panel sizes, labels. Accent cyan ~#00C9CC. Control state colors live here.
- `src/ui/` — `top_bar`, `left_library`, `preview`, `inspector`, `timeline`, `status_bar`.
- `src/widgets/` — painted icons (`icons`, `timeline_icons`), `control` state layer, `chrome` controls, `cards`, `clip`, `scene`.
- `src/model/` — `project` (tracks/clips/ClipStyle), `library` (tabs/cards/`LibraryCatalog`).
- `src/state/` — `UiState` sub-states per zone (library, inspector, timeline, player) + selection/notice.

Boundaries:
- Demo data is created only in `src/model/fixtures/`; panels receive data as parameters (`left_library::show(..., cards: &[AssetCard])`) and never build demo content while drawing.
- Fixtures use the existing model types only; unsupported scenarios (e.g. vertical project needs project frame size) are recorded in `docs/ui-readiness.md` and added in the step that extends the model, never as a second model.
- No editor controller yet (step 03): panels still mutate the document via `EditorBackend::project_mut()`.
- No media services yet (step 05); preview is a painted scene (`widgets::scene::concert_frame`), not a decoded frame.

Invariants:
- No CapCut trademark in UI strings (test in `config`).
- Identifiers in English; comments in Russian; visible labels English to match CapCut desktop.
- Widgets are painter-drawn; avoid stock egui buttons for chrome.
- Control state is typed: phase via `widgets::control::InteractionPhase`, model mark via `Selection`.
- Default dataset `demo` preserves the reference look exactly (4 tracks, 2 clips, 1 media card).

Tests: `#[cfg(test)] mod tests` at the bottom of each file. UI frame smoke test: `src/app.rs::tests::full_frame_paints_every_panel_without_touching_document` (headless full frame via `Context::run_ui`, checks panel markers and that drawing does not mutate `Project`); `every_fixture_renders_its_document` renders each dataset.

Baseline visual references: `docs/baseline/ui-<fixture>-1360x780.png` (real window screenshots; headless shape dumps are NOT screenshots).

See `mem:tech_stack`, `mem:conventions`, `mem:suggested_commands`, `mem:task_completion`.
