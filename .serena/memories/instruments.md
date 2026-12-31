# Instruments, notes and sound effects (2026-12-28)

Human-readable: `docs/core/instruments.md` (design, studio groundwork, what the window does).

## Owners
- `crates/document/src/model/{instrument,pattern,performance,music,band,register}.rs`: project registries `instruments` and `patterns`, tempo/meter/key of the project. A clip holds `ClipContent::Instrument(Performance)`: which instrument and either a pattern (once / round) or `Hits` of other clips.
- `project/playing/{placing,edits,print}.rs`: where notes sound on the montage (`Project::placing`, `played_notes`), all edits, the print of what is heard (`played_key`).
- Nodes and their knobs come from `crates/sound`; `model/sound_nodes.rs` says which are instruments and which are clip effects.
- `crates/engine/src/timeline/{music,sound_path}.rs` turn it into graphs; `crates/engine/src/sound_graphs.rs` is the one workshop of graphs; `crates/engine/src/made_sounds.rs` lets ears and waves hear instruments (always the CPU reference).
- Window: `src/ui/timeline/notes/` (grid), `src/ui/inspector/instrument.rs`, `src/app/instrument_desk.rs`, `src/state/note_desk.rs`, settings `[notes]` (`src/workspace/notes.rs`) and `[sound_graphs]`.

## Invariants
- Pattern start stands at `Performance::ORIGIN` on the material scale; trim, split and speed change the clip window, never the notes. Halves of a split clip share pattern and instrument, a copied clip gets its own.
- A note edge is an `Anchor`: beats follow the tempo, time does not. The grid writes beats, "Free" writes time.
- Constant knob values belong to the instrument (shared by its clips), keys and leads belong to the clip.
- Unknown instruments, knobs and note properties are kept in the file and named by `not_understood`.
- A project without instruments and nodes takes the old sound path bit for bit.
- Meter (beside the tempo), pattern name and length (chip at the start of the grid header) and instrument name (inspector) are edited in the window; a number drag is one gesture, one undo (`notes/header.rs::one_gesture`). Allowed meter units: `Meter::UNITS`.
- Notes outside the scale always keep their row in the grid.

## Known gaps
Ears and waves do not hear an instrument that answers hits; named outputs are stored but there are no buses; a placed note is not played at once. See `docs/backlog.md`.

Tests: `crates/document/src/editor/tests/music.rs`, `crates/engine/src/music_tests.rs`, `crates/engine/src/export/music_tests.rs`, `src/app/note_tests.rs`, `src/app/music_handle_tests.rs`.
