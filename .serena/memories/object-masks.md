# Object masks (cut-outs, December 2026)

Human-readable: `docs/masks.md` (owner decisions, plan of steps, how the edge is counted). Networks: `mem:neural`.

- Document: `model/mask/object.rs::MaskObject` (file time of the picked frame, box, clues in click order, reading, `ObjectEdge`), `MaskEdit::Object`. Only clips with their own file accept it.
- Engine `crates/media-engine/src/cutouts`: `film.rs` append-only film (rough and fine), one writer per film (file lock), `making.rs` both ways from the picked frame, `worker.rs::CutoutMaker` (first unfinished need wins and preempts), `scout.rs::ObjectScout` (under the mouse), `outline.rs`, `tidy.rs` (highlight only, never the mask), `make_now` for export. Raise `SHAPE_VERSION` / `EDGE_VERSION` in `cutouts/mod.rs` when the same hint must give another result.
- Recipe `engine/cutouts.rs::CutoutRecipe` (model folders, bands, detail) is part of the film name, so it travels to every helper process (`ExportTask`, `CacheTask::Montage`, `OpenMontage`). Without it a helper would look for other films.
- App: `app/object_desk.rs` (picking, corrections, progress), `app/cutout_work.rs` (what to count, when, whose turn), `app/model_pair.rs` (two networks as one download, shared with `tracking_network.rs`), `state/object_search.rs`, `ui/preview/object_canvas.rs`, `ui/inspector/{object_mask,network}.rs`, settings `workspace/object_masks.rs` + page `ui/settings/object_masks.rs`.
- While an export has work the window releases the films; the export's `Montage` helper finishes missing masks itself. Never cut out in the encoder process (decoders are closed there).
- Clues are corrections: every clue after the opening is a separate round that gets the previous mask (`Hint::round`, `Session::carry`). Asking about all points at once destroys what was already good.
- Corrections are accepted only on the frame where the object was picked.
- `LivePreview::Revealed` puts a faint whole-picture mask last; "Mask strength" would dim the object instead.
- Pointer clicks can start and end within one window frame: take modifiers from the button event, not from the frame.
- Fakes: `FakeCutoutMaking`, `FakeObjectFinding`; window tests `app/object_desk_tests.rs` need a source with a frame size (`tracking_desk::tests::opened`).
