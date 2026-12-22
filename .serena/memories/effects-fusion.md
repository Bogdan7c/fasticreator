# Picture effects and pass fusion (December 2026)

Human-readable: `docs/effects.md` (how to write an effect, module table, timings).

- One effect = one WGSL file in `render/shaders/effects` with `fn pixel` (own point only, fusable) or `fn area` (reads neighbours, starts a pass) and optional `struct Params`. The kind is read from the file (`fusion/source.rs`), never declared in Rust.
- `render/effects.rs` maps `VideoEffect` to `Step`s with parameters BY NAME; a missing, extra or wrongly sized field is a compile error of that effect.
- `fusion/chain.rs::Chain`: `from_source(develop step)` or `over(canvas)`; `push` draws the accumulated steps only before an `area` effect or above `MAX_TEXTURES`. Develop and adjustment-layer strength are ordinary steps.
- `fusion/mod.rs::Programs` caches by files + picture count + parameter shapes. `RenderPace::Live` never waits (steps are drawn one by one until the background thread is done), `Offline` (export, thumbnails, tests) waits.
- Broken effect drops out alone and lands in `LayerIssue`; on hot reload a typo keeps the previous version.
- Tests without video in `fusion/tests.rs` also run on lavapipe; tests with video cannot (no DMA-BUF import there).

Owner's plans to keep open: effects written by an MCP agent straight into the catalogue, DaVinci-level grading, compute shaders, neural processing, tracking. Missing pieces are listed at the end of `docs/effects.md`.
