# GPU layer (raw Vulkan, December 2026)

Human-readable overview: `docs/gpu.md`.

- `crates/gpu` is the only code that knows Vulkan. `Gpu` is cheap to clone and usable from any thread; one queue under a mutex, timeline semaphore for progress, finished resources are dropped in `collect()`.
- Invariant: between recordings every texture rests in the "sampled" state. `Recorder` inserts barriers itself; imported DMA-BUF planes are acquired automatically and given back with `release`.
- A new texture has undefined content (wgpu used to zero it): the first pass must clear it.
- `Graph` = list of draws; culls unused ones, reuses canvases of the same size and format; `CanvasPool` lives in `FrameRenderer` between frames.
- Shader contract: group 0, textures from binding 0, sampler after them, parameters `var<immediate>` up to 128 bytes OR `var<storage, read>` at the binding after the sampler (any size). `Pass::set_parameters` picks the place from reflection; nested fields are named `step_1.gain`.
- Effects and pass fusion: `mem:effects-fusion`.
- Hot reload: `FASTICUT_SHADERS=<folder>`; a broken shader keeps the previous pipeline. The player polls the folder on pause (`SHADER_POLL`).
- `Purpose` names every allocation for `Gpu::memory()`; decoder memory is an estimate (`DECODER_SURFACES` in `render/mod.rs`).
- Strict validation: `FASTICUT_GPU_CHECK=1`; tests use it by default (`media_engine::test_support::gpu`), `read_texture` fails on any complaint. `FASTICUT_GPU_CHECK=0` for speed measures.
- `src/painter`: egui meshes -> one pass. `Finish::Screen` dithers, `Finish::Repeatable` (snapshots) filters textures by hand so goldens do not depend on the driver. Paint callbacks are not supported.
- New Vulkan code runs first on lavapipe with validation, then on the Radeon with a kernel log check.

Not done yet: timings and memory in the UI, labels per clip, eviction rules, linear colour/ACES.
