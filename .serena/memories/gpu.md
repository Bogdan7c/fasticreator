# GPU layer (raw Vulkan, December 2026)

Human-readable overview: `docs/gpu.md`.

- `crates/gpu` is the only code that knows Vulkan. `Gpu` is cheap to clone and usable from any thread; three lanes (`Lane::Picture`, `Lane::Background`, `Lane::Sound`; `sound_seat()` tells where sound sits, on the 780M next to background and provisional until `examples/sound_latency` is measured), each with its queue, timeline semaphore and in-flight list (`lane.rs`); on a one-queue GPU both share the queue mutex; finished resources are dropped in `collect()` (waits for a neighbour thread releasing the same lane) and in `tidy()` after each submit (try_lock, never waits). `own_memory` counts DEVICE_LOCAL heaps only.
- Invariant: between recordings every texture rests in the "sampled" state. `Recorder` inserts barriers itself; imported DMA-BUF planes are acquired automatically and given back with `release`.
- A new texture has undefined content (wgpu used to zero it): the first pass must clear it.
- `Graph` = list of draws; culls unused ones, reuses canvases of the same size and format; `CanvasPool` lives in `FrameRenderer` between frames.
- Shader contract: group 0, textures from binding 0, sampler after them, parameters `var<immediate>` up to 128 bytes OR `var<storage, read>` at the binding after the sampler (any size). `Pass::set_parameters` picks the place from reflection; nested fields are named `step_1.gain`.
- Compute: `Gpu::computation()` records the background lane (buffers only); `Recorder::dispatch` is a short compute inside a picture recording and the only one that may read textures; `after(submission)` waits across lanes. Contract: group 0, textures from 0, then buffers; buffer barriers come from reflection (`tape.rs`). `spirv.rs` strips ArrayStride that naga puts on workgroup arrays (invalid for spirv-val).
- Memory budget: `Gpu::add_evictable(Weak<dyn Evictable>)`; a failed allocation asks evictables and retries; background work calls `make_room` first (leaves 1/8 of the budget to the picture). `release_unused` must never wait for a lock.
- Measurement: `watch_timings(depth)` gives an independent `TimingFeed` (many readers); `set_profiling`/`take_timings` stay for old tests only. `transfers()` counts bytes to/from/within the card by reason; whoever copies outside the crate calls `note_transfer`.
- `HostInput`/`HostOutput` = shared memory without a staging copy, `Busy` while the card reads the place; `Buffer::part`. `tidy()` never touches sound, `tidy_sound()` is for pause/stop.
- `Window::fate(ticket)`: `Completed` means accepted by the presentation engine, NOT seen by a person (VK_KHR_present_wait does not promise more). A finished frame refused by the window is drawn again into the renewed output.
- `GpuFault` of a neural failure survives in `EngineError::Neural(NeuralFailure)` -> `EngineError::gpu_fault()`.
- Neural networks on top of it: `mem:neural`.
- Effects and pass fusion: `mem:effects-fusion`.
- Hot reload: `FASTICREATOR_SHADERS=<folder>`; a broken shader keeps the previous pipeline. The player polls the folder on pause (`SHADER_POLL`).
- `Purpose` names every allocation for `Gpu::memory()`; decoder memory is an estimate (`DECODER_SURFACES` in `render/mod.rs`).
- Strict validation: `FASTICREATOR_GPU_CHECK=1`; tests use it by default (`media_engine::test_support::gpu`), `read_texture` fails on any complaint. `FASTICREATOR_GPU_CHECK=0` for speed measures.
- `src/painter`: egui meshes -> one pass. `Finish::Screen` dithers, `Finish::Repeatable` (snapshots) filters textures by hand so goldens do not depend on the driver. Paint callbacks are not supported.
- New Vulkan code runs first on lavapipe with validation, then on the Radeon with a kernel log check.

Not done yet: timings and memory in the UI, labels per clip, eviction of picture caches, linear colour/ACES.

## Journal (27.12.2026)
- `crates/gpu/src/journal`, `crates/media-engine/src/journal` write to `crates/trace`; table of labels `docs/core/events.md` is checked against the code (`crates/trace/tests/events_table.rs`). `Gpu::working_for(FrameTrace)` gives a copy that signs submissions, waits and shader builds; `Gpu::numbered` turns a submission into a journal number.
- Rule: parts write about the inner job number, the whole names that number as its cause. No names or paths in records; `gpu::journal::pass_names()` is content.
- The program does not install a recorder yet. Outside work: `Programme::planned`, `WindowFrame::carry`, export helper `ExportErrand`.
- Full telemetry costs 0.14 % of a frame on the Radeon (`--example journal_cost`).
