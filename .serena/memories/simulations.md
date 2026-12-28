# Particles and the simulation clock (stage 4, steps 3-4)

A clip of its own kind; every particle lives in video memory, the CPU sends one record per fixed step.

## Model
- `crates/document/src/model/simulation` (`Simulation{preset, values, keyframes, past, source, picture, forces}`; `ParticleKnob` in the order of `knobs.toml`; forces have ids `force-N-…`, at most 8; `presets.toml` = library tiles, sizes given for 1080p and fitted by `ParticlePreset::simulation(frame)`). `ClipContent::Simulation`, `KeyframeParameter::Simulation(Id)`.
- Such a clip `has_material()` but has no length of it: `ORIGIN` = 1 hour of source time, so the left edge can be pulled out. Trimming the start keeps the cut keys in `PastKeys` (particles born before the cut still need them); growing back returns them (`recall` -> `give_back`).
- Owner `crates/document/src/model/project/simulations.rs`. `particle_clips()` = clips used as a particle picture: hidden on the screen, marked "particle" on the timeline (`ShownAs`), not clickable.
- Commands `crates/document/src/editor/particles_edit.rs`. File `crates/document/src/project_file/particles.rs`.

## Engine
- `media-engine/src/timeline/dust.rs` (`DustSource`, `DustStep`, `DustLook`, `DustContent`), records and prefix prints in `timeline/dust/history.rs`: a state is good while its print matches, so an edit recomputes only from its place.
- `render/dust.rs`, `render/dust/store.rs` (states, snapshots, long catch-up split into submissions because amdgpu kills a compute job after 2 s), shaders `dust_shared/dust_step/dust.wgsl`. 60 steps per second whatever the fps. A jump costs one lifetime, never the whole clip: therefore no readiness strip here.
- `DustStep.wraps` (knob "Keep it full"): what leaves one end of a line or box source comes back at the other.
- Bridge `crates/engine/src/timeline/simulations.rs` (`ClipDust`; meanings of 100 % in `mod full`), picture card `crates/engine/src/plan/particle.rs`. The picture of a particle is drawn without mattes (a cycle otherwise).

## UI
- Tiles `CreativeEntry::Particles(preset id)`, art `widgets/particle_art.rs` flies by the same knobs; creation in `app/creative_actions.rs` (`is_aimed` presets take the drop point, others cover the frame). Inspector `ui/inspector/particles.rs`, canvas `ui/preview/particles_canvas.rs`, `state/particle_desk.rs`. Picture from the disk: `app/particle_picture.rs` waits for the import.

Tests: `engine/particles_tests.rs` (document to pixels; `a_crowd_costs` is an ignored measurement), `model/simulation/tests.rs`, `project_file/tests/particles.rs`, `render/dust_tests.rs` (`dust_lab` draws a sheet), `app/random_particles_tests.rs`. Always run `media-engine dust` on the Radeon too.

## Meeting the footage (step 4)
- Document: `Simulation.lands_on / behind` (`MeetingKind`, `met()`), set by `Project::set_particle_meeting` (landing also fills an empty "behind"); `change_clips` keeps the lists alive on cut, copy and delete. `particle_objects_for`, `forms_around`, `mask_around`, `needs_silhouette`, `particle_obstacles`.
- `MaskOwner::Silhouette`: a second mask stack of a clip (`Clip::silhouette()`), its shape for others; it never cuts the clip. `Clip::form_masks()` = the silhouette or, without it, the clip's own masks. Any new place that walks clip masks must include it (ids, split, copy, compound renumber/merge, restore, file).
- Bridge `crates/engine/src/timeline/dust_neighbours.rs`: shot footage becomes `VisualContent::Plate` (no decoding, only mask films), other clips are drawn as they are. `Presence::looked_at`: steps older than the particle clip see the obstacle as it is when it first appears. `Leaves a trail` (`carried`, `TrailLook`): the source moves with the clip, particles live in frame space.
- Engine: `timeline/dust/neighbours.rs` (prints of silhouettes per moment, 30 a second), `render/dust/deck.rs` (signed distance fields in video memory, 384 cells, batches of 16, one batch ahead of the CPU), `dust_field.wgsl`, `dust_step.wgsl::met`. Edge velocity = centroid motion corrected by the change of distance.
- UI: `ui/inspector/particle_meeting.rs`, `ui/preview/met_canvas.rs`, outlines `app/particle_silhouettes.rs`. The mask tool works on the silhouette of another clip while the particle clip stays selected.
- Tests: `render/dust_meeting_tests.rs`, `cutouts/shown_dust_tests.rs` (ignored cost test), `engine/particles_meeting_tests.rs`, `app/particle_meeting_tests.rs`.

