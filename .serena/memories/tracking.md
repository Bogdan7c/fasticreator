# Object tracking (December 2026)

Human-readable: `docs/tracking.md` (decisions, module table, model measurements), user text in `docs/editing.md`.

- Engine `crates/media-engine/src/tracking`: `Tracker` thread, `TrackOrder` (file, frame, outline, span) -> `TrackingProgress`. Classical GPU tracking, optionally guided by a network (`TrackOrder.recognition`).
- Hybrid: `guide.rs` (`Guide` decides when to ask, `LookPace`, trait `Scout`, `Sight::{Seen,Hidden,Garbled}`) + `follower.rs` (whom to believe). Motion always comes from the tracker; the network only says where/whether. `Garbled` = network memory holds a non-number: tracker goes on alone and the object is shown again with a box. Root cause of the single observed case is unknown, see `docs/tracking.md`.
- App side: `app/tracking_network.rs` (presence, download on click only, `Recognition` for orders), `engine/models.rs::ModelLibrary` (shared with speech; `fake::FakeModels`), `workspace/tracking.rs` (`[tracking]` in the settings file, no UI yet).
- Document: `model/tracking` (`MotionPath` in file time and picture-width shares, `Follow`, `repair`), `model/project/{tracking,sights,trackable,track_repair}.rs`. `Clip::shown_style_at/shown_mask_at` with `Project::sights_of` is the ONLY answer to "where is it on screen": player, handles and export.
- Poses are relative to the first outline forever. A corrected box is only a start for a new search (`TrackRepair.start`), so followers do not jump. `TrackingEdit::Mend` replaces the path only.
- `stretch_at`: shaky run = that run; sure frame = up to the path end; outside = rest of the clip. `with_neighbours` adds one known frame per side to align seams; a sure stretch gets none, or the seam would cancel the owner's correction.
- App: `app/tracking_desk.rs` (jobs, one undo per result, waits for an open gesture), `app/tracking_repair.rs`, `state/track_tool.rs` (box, fixing, running searches; never in the document), bridge `engine/object_tracking.rs` with `fake::FakeObjectTracking`.
- Drags on followed clips/masks go through `editor/follow_edit.rs` (screen position -> own knobs).
- UI: `ui/preview/{track_canvas,track_fix_canvas}.rs`, `ui/inspector/{tracks,follow}.rs`, `ui/timeline/{object_lanes,repair_bar}.rs`. Lanes make room under a track through `rows::make_room`; their owner changes only with no mouse button down.
- Tests: `app/tracking_tests.rs` (window, fake tracker), `engine/follow_tests.rs` (title and mask really move in the engine), `model/tracking/scene.rs` is the shared scene.
- Not trackable: stills, freeze frames, objects inside compound clips from outside.
- Loss rule: `Match::is_in_view` in `follower.rs` (>=80% points recognized) keeps following and re-memorizes; `Trust::Sure` still needs points to move together. Strong perspective drifts: known limit.
- Fade is counted in montage time in `model/project/sights.rs` (`Stage::ticks_to_absence`); `MotionPath` only reports `absences()` in file time.
- While a box is drawn/fixed the player shows `LivePreview::Unmasked` (`EditorApp::picture_for_tracking`); document untouched.
- A lost object fades the mask FIGURE: `MaskLook::presence` -> engine `Mask::presence` -> `mask.wgsl` (before inversion). Never fade `Opacity`: zero strength means "limits nothing", so the effect would cover the whole frame.
- Surface (planar) following: crate `crates/projection` (`Quad`, `Projection`: homographies, no deps) is shared by engine, model and UI. Engine `tracking/surface.rs` returns `Sighting.surface` + `is_surface_sure`; a tilt remembered while unconfirmed never confirms itself. Model `model/tracking/surface.rs` (`Corners`, `SurfaceSight`, `flattened`); `PathPoint.surface`, `Follow.{surface,home_corners}`, `ObjectSpec.surface` = corners placed by hand in the FIRST frame.
- Clip knobs describe the flat picture; perspective comes last: `Clip::laid_at` -> `VisualStyle.laid` -> third row (depth) in `composite.wgsl` and `mask.wgsl`. `shown_style_at` alone is not the full answer for a laid clip. UI inverts it with `ViewportTransform::on_plane`. Clip-anchored masks lie with the clip, frame-anchored do not; masks themselves cannot follow a surface.
- Switching `Follow.surface` re-attaches at the seen moment (`Project::set_clip_follow`) unless position/size/rotation have keys.
- Corners tool: `ui/preview/surface_canvas.rs`, `TrackTool::fit`; tests `app/surface_tests.rs`, `model/project/surface_tests.rs`, `render/laid_tests.rs`, `tracking/surface_{tests,video_tests}.rs`. Project file version 17 stores the corners; older files with tracked objects are refused.
- Live checks: kwin-mcp on the owner's desktop when they ask for it; screenshot only the editor's region.
