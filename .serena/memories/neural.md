# Neural module (`crates/neural`, December 2026)

Human-readable: `docs/neural.md`. Owner decision: own module on own Vulkan, GPU only, no CPU fallback, one module for sound and video.

- `Network` (weights + pipelines, immutable, shared) vs `Session` (all state between pieces). Constant rows per run (`STEPS`) baked into WGSL; layout is rows x places x channels, channels last, so reshapes are views (`reshape`, `flatten`) over one storage.
- `NetworkBuilder` generates buffer declarations and `NAME_start`; layers `linear`, `conv` (causal in time), `gru`, `add`; custom WGSL through `operation`. Weights f16 in safetensors, linear/GRU inputs must be a multiple of 8.
- `remember(tensor, rows)` keeps the tail of the previous run; must be <= steps.
- `Neural` = one worker thread; `Job::step` submits one short piece (tens of ms), two pieces in flight; order by (`Urgency`, arrival) before every piece. Dropping `Ticket` cancels. Panic or shutdown answers `Stopped`.
- `Shelf` = model manager; `Desk::model::<M>()`; idle 60 s or memory pressure -> evicted, a model in use never.
- `voice`: DeepFilterNet3 (MIT/Apache), all signal processing on the GPU too, 48 kHz mono, latency 3 rows cut by `CleanVoice`. Streaming semantics: the net also sees the first two rows (like libDF), the reference in `models/voice/convert.py` does the same.
- Measured on the 780M: -54.6 dB from the original (price of f16 weights), 93x realtime, picture latency unchanged under load.
- Tests: `tests/engine.rs` (priority, cancel, eviction, state, buffer exchange), `tests/voice.rs` (reference; ignored speed measures).

Next: clip-level "clean voice" in the editor (stage 4 of `mem:sound`).
