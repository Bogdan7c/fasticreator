# Colour scopes and picture readings

- Engine: `crates/media-engine/src/scopes` — `ScopePainter::{draw, probe, read}`. Compute shaders `count` → `summary` → `paint`; one bins buffer reused by all orders (layout in `shaders/bins.wgsl`, mirrored by `shaders.rs::bins`). `Pending<T>::poll` never waits. Independent of the player.
- Shared numbers (`LAST_STEP`, `PARADE_MARGIN`, `FALSE_COLOR_STEPS`, `chroma`, `luma`) live in `scopes/signal.rs` and are generated into WGSL; do not copy them into shaders or UI.
- Every wave column must receive the same number of counted points (`points_per_column`), otherwise a grid shows through the trace.
- App owner: `src/app/scope_desk.rs`. UI writes wishes into `state::scopes::ScopesState` while drawing; `follow_scopes` serves them before the next window frame from `PresentedFrame::source()`, `catch_up_scopes` asks for a repaint when wishes changed. No wishes — no GPU work.
- UI: `src/ui/scopes` (`mod.rs` panel in place of the library, `graph.rs` one scope, `on_picture.rs` overlay + small scope + hint, `words.rs` colour in words).
- Settings: `workspace::scopes::ScopeSettings` (`[scopes]` in the workspace TOML). Library slot is visible when the library or the scopes are.
- Small scope while a knob is held: the kind comes from `Knob::scope()` (wheels: colour → vectorscope, brightness → waveform); `NumberRow::is_dragged` → `Edits::scope` → `InspectorOutcome::scope` → `ScopesState::adjusting`.
- Tests: `scopes/tests.rs` (known pictures), `src/app/scope_desk_tests.rs` (real GPU + real window).
- Plan and what is missing: `docs/grading.md`.
- Other looks of the same frame: `engine/frame_look.rs::FrameLook` (`WithoutEffects`, `Bare`, `Reach` = white-on-black place of a correction) built by `TimelineBuilder::build_look`; the player draws them beside the frame (`playback::{Programme, SideView, ViewTag, ViewPace}` → `RenderedFrame.views` → `PresentedFrame::view`). `app/frame_looks.rs::wanted_looks` decides which; it must not depend on the playhead (would rebuild the montage at every cut). `ScopePainter::draw` takes `Subject {picture, within, before}`.
- `FrameLook::ToolInput` = the clip's picture as one tool of a correction receives it (own knobs of the tool and later ones reset, later effects, masks and upper layers dropped). `app/color_probe.rs::ColorProbe` reads one point of a picture (used for the pointer on scopes and for the hand).
