# Compound clips (2026-12)

## Model: `src/model/project/compound/`
- `SequenceId::{Root, Compound(id)}`. `Project` holds the open sequence in its ordinary fields and the others on a shelf (`Arc<Montage>`), so every old command edits "the open montage" unchanged. `enter_sequence` swaps, `opened_at(seq)` gives a copy, `montage(seq)`, `sequences()`, `clips_everywhere()` read all of them. Code that must see the whole project (relink, history selection, media in use) uses `clips_everywhere()`, never `tracks()`.
- Track, clip, transition and mask ids are unique across all sequences.
- `Material::{Media, Compound}` is what a clip shows; `Clip::has_material()` replaces "is a media clip" where both count. `whole_clip(material, at)` builds the clip for placing.
- `fold.rs`, `unfold.rs` (`LostOnUnfold` lists what could not be carried over), `detach.rs` (make independent), `follow.rs` (a clip that shows the whole content follows its length, a trimmed one stays), `library.rs` (names, remove only when unused).
- A compound never contains itself: `ensure_compound_fits` / `ClipOpError::CompoundIntoItself`.

## Editor
`EditorCommand::Compound(CompoundEdit)`. Entering is not an edit (no history, no dirty flag); it is refused while a gesture is open (`EnterError`). History remembers the sequence of each change, undo goes there.

## File: format version 5 (`project_file/compounds.rs`), written only when compounds exist.

## Playback and export
- `PlaybackPlan{montage, compounds}`; `every_montage()` walks all. `engine/timeline.rs` shares one `Arc<Timeline>` per compound.
- Engine: `timeline::Material::{File, Montage(Arc<Timeline>)}`. Pictures of nested montages are composed on the GPU into a transparent canvas (`render/mod.rs::nested_picture`), readers are keyed by `ClipPath`. Sound: `audio/nested.rs`; a changed content makes the reader seek again (`refresh`).
- Export always snapshots `opened_at(Root)`.

## UI
- `state/sequence.rs::SequenceTrail`: path, remembered zoom/playhead of each sequence, `window()` = the piece visible outside. The document decides what is open; `EditorApp::follow_sequence` (called from `resync_selection`) brings the UI after it. All transitions are in `app/sequences.rs`.
- `ui/timeline/path_bar.rs` (path, shading), `compound_body.rs` (frames and waveforms taken from inner files, no extra GPU work), `ui/inspector/compound.rs`, library cards `CardKey::Compound`, drag payload `DraggedMaterial(Material)`.
- Tests: `app/compound_tests.rs`, `random_edits_tests.rs` (`Montage::Nested`), `editor/tests/compounds.rs`, `project_file/tests/compounds.rs`, engine `render/nested_tests.rs`, `audio/tests.rs`.
