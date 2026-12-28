# Clip masks (mattes) and pins

## Clip mask: a clip seen only inside another clip
- Model `crates/document/src/model/matte.rs` (`Matte{pieces, reading, is_inverted, shows_source}`), rules and upkeep `crates/document/src/model/project/mattes.rs`: `mattes_for` (nearest above first), `clip_under`, `cut_by`, `hidden_mattes`, `set_clip_matte` (refuses circles), `with_mattes` (folding takes the mask along), `replace_mattes`, `share_mattes` (split), `drop_lost_mattes` (called from `drop_lost_parents`), `Clip::move_matte` (copies).
- A source must have a picture (`Clip::has_picture`: no group, no adjustment, no sound); the cut clip may be an adjustment layer too.
- Command `FamilyEdit::SetMatte`; `EditorActionRequest::ToggleMaskBelow` (clip menu); UI `ui/inspector/matte.rs`.
- Engine bridge `crates/engine/src/timeline/picture.rs` (`MontagePicture`): builds visual tracks; the mask travels inside the cut clip (`VisualClip.matte: LayerMatte{tracks,..}`), because hidden tracks and clips never reach the engine. The eye of the mask's track does not switch the mask off, a disabled clip does.
- `media-engine`: `timeline/matte.rs::drawn_tracks()` — every walker over clips (files, copies, cutouts, veils, losses) must use it, not `visual_tracks`. Drawing `render/matte.rs` + `matte.wgsl`; the picture is cached per frame.

## Pins (puppet)
- Model `crates/document/src/model/pins` (`Pins{rests, values, keyframes}`), `KeyframeParameter::Pin(Id)`, ids `pin-3`, `pin-3-turn`, `pin-3-size`, `stiffness`, `mesh`; one description is shared, so `Knob::called(id, name)` must be used before writing keys. The knob stores a shift from the rest place. Owner methods `crates/document/src/model/project/pinning.rs`, commands `crates/document/src/editor/pin_edit.rs`.
- UI: tool state `state/pin_tool.rs`, `ui/preview/pins_canvas.rs`, `ui/inspector/pins.rs` (`KnobOwner::Pins`), keys `app/pin_actions.rs`.
- Engine: `VisualClip.pins: Arc<dyn PinsSource>`; `render/pins.rs`, `pins.wgsl` (coverage -> distance through the opaque -> evened -> spread into empty places -> node places by rigid MLS with screening: a pin reached only through another pin hardly acts), `pins_mesh.wgsl` (vertex stage reads a texture: texture bindings are visible to both stages). Distances depend only on rest places, so motion blur reuses them; only places and mesh are redone per moment.
- With pins the layer is a whole canvas (`Layer::whole`), masks that ride with the clip are drawn on the picture and bend with it.
- Numbers `BEHIND`/`ASIDE` are repeated in `Pins::rest_under` (finding the rest place under a click on a bent picture); it does not see gaps.
- Always look at a contact sheet after touching the shaders: numeric tests do not catch ragged edges.

Tests: `model/project/mattes_tests.rs`, `model/pins/tests.rs`, `render/{matte,pins}_tests.rs`, `app/{matte,pin}_tests.rs`, `project_file/tests/compounds.rs`, random edits in `app/random_groups_tests.rs`.
