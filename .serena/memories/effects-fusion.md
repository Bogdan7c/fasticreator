# Picture effects and pass fusion (December 2026)

Human-readable: `docs/effects.md` (how to write an effect, module table, timings).

- Catalogue effects live in `crates/effect-catalog/built_in/<id>` (toml + WGSL, any number of passes) and are drawn by the generic `render/catalog.rs`; only service shaders (clip colour, LUT, masks, mix) stay in `render/shaders/effects`. One shader file has `fn pixel` (own point only, fusable) or `fn area` (reads neighbours, starts a pass) and optional `struct Params`. The signature is read from the file (`fusion/source.rs::Signature`), never declared in Rust.
- Colour spaces are declared by WGSL type names (`Light`/`Grade`/`Screen`, `*Picture` for `area`, `AnyPicture` -> `AsStored`): `mem:color`. `fusion/program.rs` inserts conversions only where neighbours differ; `chain.rs` converts the whole picture once before an `area` effect and to `Screen` at the end.
- A step may draw on a canvas of its own size (`Step::sized`): wide blur = shrink + two blur passes on a small canvas; `finish` stretches LIGHT back before converting to `Screen`.
- `VideoEffect` is only `Catalog(Settings)` or `Lut`. `render/effects.rs` adds mix and mask around either; `render/catalog.rs` turns passes into `Step`s with parameters BY NAME and converts units; one bad pass drops the whole effect; a missing, extra or wrongly sized field is a compile error of that effect.
- `fusion/chain.rs::Chain`: `from_source(develop step)` or `over(canvas)`; `push` draws the accumulated steps only before an `area` effect or above `MAX_TEXTURES`. Develop and adjustment-layer strength are ordinary steps.
- `fusion/mod.rs::Programs` caches by start/end colour space + files + input kinds + parameter shapes. `RenderPace::Live` never waits (steps are drawn one by one until the background thread is done), `Offline` (export, thumbnails, tests) waits.
- Broken effect drops out alone and lands in `LayerIssue`; on hot reload a typo keeps the previous version.
- Tests without video in `fusion/tests.rs` also run on lavapipe; tests with video cannot (no DMA-BUF import there).

Owner's plans to keep open: effects written by an MCP agent straight into the catalogue, DaVinci-level grading, compute shaders, neural processing, tracking. Missing pieces are listed at the end of `docs/effects.md`.

## Loop guard: INVARIANT
- `fusion/guard.rs` puts a check into every loop. The budget MUST come from the buffer (`program.loop_budget`), never from a constant: Mesa `nir_opt_loop_unroll` deletes loop exits with a known trip count in favour of the smallest one, and miscounts float counters stuck by rounding. A constant budget hung the Radeon and reset KWin on 2026-12-23.
- `an_endless_loop_ends` runs only when `Gpu::is_software()`. Never let endless loops reach the real GPU. Lavapipe stops loops by itself, so it does not prove the guard; check RADV output with Mesa's amdgpu `drm-shim` (`AMDGPU_GPU_ID=phoenix`, `RADV_DEBUG=shaders`) after touching the guard.
- Generic tests of unknown effects: `render/catalog_tests.rs`; shared bench `fusion/bench.rs`.

## Masks and blend modes (2026-12)
- `render/mask.rs` turns a list of shapes into ONE `R16Float` picture; whoever applies it knows nothing about shapes, so a tracked or neural mask can be substituted there. `MaskCache` keeps a still mask from its second use; a moving one is drawn every frame. `MAX_SEGMENTS` = 256 is repeated in `mask.wgsl`.
- Colour masks (`MaskShape::Color(ColorRange)`, `render/color_mask.rs`, text `color_range.wgsl` shared with the scopes): read the INPUT of the effect, so the input is settled first and the mask is not cached; softness blurs the found place. Clip-level masks have no such input and ignore them. `VideoEffect::Stencil(f64)` paints the place of a correction white on black (`FrameLook::Reach`).
- An effect mask is a separate step `masked.wgsl` after the effect (before/after mixed by the mask, in `Grade`); a clip mask is applied in `composite.wgsl`; a layer mask in `strength_masked.wgsl` (layer without a mask: `strength.wgsl`), both in `Screen`.
- `BlendMode::Normal` keeps the fast hardware blending path, other modes take a pass that reads the canvas. Formulas: `blend_colors` in `common.wgsl`, deliberately on the display signal (`mem:color`).
- Tests: `render/look_tests.rs`, reference frames `render/reference.rs`.
