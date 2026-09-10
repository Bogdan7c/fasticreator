# OpenCut

Rust/egui desktop editor whose UI is a static visual copy of CapCut desktop (not a brand clone: app name stays OpenCut).

Plan and current status live in `docs/ui-readiness.md` (21-step plan, boundaries, baseline commands/warnings, known limitations, open decisions). Update it after each step. Steps 01 (fixtures + baseline) and 02 (document model: ids/time/settings/media) are done; next is 03 (editor controller).

Document model details (types, invariants, rounding rule, per-module API): `mem:document-model`.

Source map:
- `src/main.rs` — native window, decorations off, custom title bar; parses `--fixture <name>` / `--list-fixtures` and picks the dataset.
- `src/app.rs` — `EditorApp` owns config, `UiState`, `Box<dyn EditorBackend>`; `with_fixture(config, fixture)` selects a dataset; `compose(&mut Ui)` draws the whole frame and is called both by `eframe::App::ui` and by the headless frame test. `compose` reads `project.settings()` and `project.content_duration()` once per frame.
- `src/backend.rs` — `trait EditorBackend { project(), project_mut(), library() }` + `StubBackend` owning one `Fixture`.
- `src/model/` — `project`, `ids`, `time`, `rational`, `settings`, `media`, `clip_style`, `error`, `library`, `fixtures/` (see `mem:document-model`).
- `src/model/fixtures/` — all demo data: `mod.rs` (`FixtureId`, `CliRequest`, `parse_args`, `usage`, `Fixture`), `documents.rs`, `catalogs.rs`.
- `src/config.rs` — colors, panel sizes, labels. Accent cyan ~#00C9CC. No media/aspect constants here: frame size and fps belong to `ProjectSettings`.
- `src/ui/` — `top_bar`, `left_library`, `preview`, `inspector`, `timeline`, `status_bar`.
- `src/widgets/` — painted icons (`icons`, `timeline_icons`), `control` state layer, `chrome` controls, `cards`, `clip`, `scene`.
- `src/state/` — `UiState` sub-states per zone (library, inspector, timeline, player) + selection/notice; `format_timecode(Time, FrameRate)`.

Boundaries:
- Demo data is created only in `src/model/fixtures/`; panels receive data as parameters (`left_library::show(..., cards: &[AssetCard])`) and never build demo content while drawing.
- Document mutations go through `Project` methods addressed by `ClipId`/`TrackId`; panels still receive `&mut Project` (no controller yet, step 03) and the inspector receives `&mut Clip`.
- No media services yet (step 05); preview is a painted scene (`widgets::scene::concert_frame`), not a decoded frame.
- Visible timeline range is presentation: it stays in UI state, never in the document (step 09).

Invariants:
- No CapCut trademark in UI strings (test in `config`).
- Identifiers in English; comments in Russian; visible labels English to match CapCut desktop.
- Widgets are painter-drawn; avoid stock egui buttons for chrome.
- Control state is typed: phase via `widgets::control::InteractionPhase`, model mark via `Selection`.
- Default dataset `demo` keeps the reference look: 4 tracks, 2 clips, 1 media card.

Tests: `#[cfg(test)] mod tests` at the bottom of each file. UI frame smoke tests live in `src/app.rs::tests` (headless full frame via `Context::run_ui`; asserts panel markers and that drawing does not mutate `Project`). Model acceptance tests for step 02 are listed in `docs/ui-readiness.md` §5.2.

Baseline visual references: `docs/baseline/ui-<fixture>-1360x780.png` (real window screenshots; headless shape dumps are NOT screenshots). Six fixtures: `demo`, `empty`, `clips-with-gaps`, `short-clips`, `mixed-media`, `vertical`.

See `mem:document-model`, `mem:tech_stack`, `mem:conventions`, `mem:suggested_commands`, `mem:task_completion`.
