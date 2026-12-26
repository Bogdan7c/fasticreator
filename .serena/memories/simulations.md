# Particles and the simulation clock (stage 4, step 3)

A clip of its own kind; every particle lives in video memory, the CPU sends one record per fixed step.

## Model
- `src/model/simulation` (`Simulation{preset, values, keyframes, past, source, picture, forces}`; `ParticleKnob` in the order of `knobs.toml`; forces have ids `force-N-…`, at most 8; `presets.toml` = library tiles, sizes given for 1080p and fitted by `ParticlePreset::simulation(frame)`). `ClipContent::Simulation`, `KeyframeParameter::Simulation(Id)`.
- Such a clip `has_material()` but has no length of it: `ORIGIN` = 1 hour of source time, so the left edge can be pulled out. Trimming the start keeps the cut keys in `PastKeys` (particles born before the cut still need them); growing back returns them (`recall` -> `give_back`).
- Owner `src/model/project/simulations.rs`. `particle_clips()` = clips used as a particle picture: hidden on the screen, marked "particle" on the timeline (`ShownAs`), not clickable.
- Commands `src/editor/particles_edit.rs`. File `src/project_file/particles.rs`.

## Engine
- `media-engine/src/timeline/dust.rs` (`DustSource`, `DustStep`, `DustLook`, `DustContent`), records and prefix prints in `timeline/dust/history.rs`: a state is good while its print matches, so an edit recomputes only from its place.
- `render/dust.rs`, `render/dust/store.rs` (states, snapshots, long catch-up split into submissions because amdgpu kills a compute job after 2 s), shaders `dust_shared/dust_step/dust.wgsl`. 60 steps per second whatever the fps. A jump costs one lifetime, never the whole clip: therefore no readiness strip here.
- `DustStep.wraps` (knob "Keep it full"): what leaves one end of a line or box source comes back at the other.
- Bridge `src/engine/timeline/simulations.rs` (`ClipDust`; meanings of 100 % in `mod full`), picture card `src/engine/plan/particle.rs`. The picture of a particle is drawn without mattes (a cycle otherwise).

## UI
- Tiles `CreativeEntry::Particles(preset id)`, art `widgets/particle_art.rs` flies by the same knobs; creation in `app/creative_actions.rs` (`is_aimed` presets take the drop point, others cover the frame). Inspector `ui/inspector/particles.rs`, canvas `ui/preview/particles_canvas.rs`, `state/particle_desk.rs`. Picture from the disk: `app/particle_picture.rs` waits for the import.

Tests: `engine/particles_tests.rs` (document to pixels; `a_crowd_costs` is an ignored measurement), `model/simulation/tests.rs`, `project_file/tests/particles.rs`, `render/dust_tests.rs` (`dust_lab` draws a sheet), `app/random_particles_tests.rs`. Always run `media-engine dust` on the Radeon too.
