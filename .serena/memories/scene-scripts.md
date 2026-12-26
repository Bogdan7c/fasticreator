# Scene scripts (trial for the future agent, December 2026)

`fasticreator --build-scene scene.js project.fcreator` builds a project without a window; with no files it prints the handbook. Results and lessons of the trial: `docs/motion.md`. Examples (built by a test): `examples/scenes`.

- `crates/scripting`: QuickJS-NG through `rquickjs`. No net, disk, clock, `eval`; seeded `Math.random`; time and memory limits. The `Promise` intrinsic must stay: without it async functions leak and the process aborts on closing the runtime. Knows nothing about montage: the owner brings the words. Meant for the expressions of stage 3 too.
- `src/scene/words.js`: words of a script, each only records a step (JSON) with its line. `steps.rs` reads them, `build.rs` turns them into ordinary `EditorCommand`s through `EditorController` (no rules of its own). All refused steps are told at once; steps that depend on a refused one are silent.
- `values.rs` converts by the knob description; `shapes.rs` short words (`fill: "#..."`) and renamed knobs (`kind` = `form`, `arc_start` = `start`); `titles.rs`, `motions.rs`; `materials.rs` files, SVG, synchronous tracking (ordinary tracker only).
- `handbook.md` + `handbook.rs`: the handbook is generated from knob descriptions; a test checks that every named option is accepted.
- Places are the pivot of a new clip in project pixels from the middle of the frame. A text with left/right alignment is held by the edge of its letters, because a title block is as wide as the frame.
- Not done on purpose: MCP, a button in the window, eyes (a frame at any moment and layout checks): the common core entry comes in 4.Core (`docs/core/plan.md`), MCP is postponed until after 3D.
