# Montage functions

User-facing table with all keys: `docs/editing.md`. Update it when a shortcut changes.

Route: key/menu/button -> `ui/editor_request.rs` (one table of shortcuts, scope and labels) -> `app/editor_actions.rs` -> `app/edit_operations.rs` (chooses target clips, turns timeline modes into document policies) -> `EditorCommand` -> `model/project/*`. Consequences of an edit are computed only by the document.

Owners in `src/model/project`:
- `source_edits.rs` — library to timeline: `place_source(media, SourceEdit::{Connect,Insert,Append,Overwrite}, at, links)`, `connect_clip`, `place_for_new_track`, `open_space`, `clear_range`.
- `operations.rs`, `split.rs`, `ripple.rs`, `placement.rs` — trim to playhead, blade, gaps, moves.
- `motion.rs` — the ONLY place for clip time <-> source time (`ClipMotion::{Forward,Reverse,Hold}`), reverse, freeze frame.
- `presence.rs` — enabled/disabled, fades.
- `creative.rs` — effects, transitions, titles. `link.rs` — linked clips. `clipboard.rs` — copy, paste, attributes.

Rules:
- Linked picture and sound move together under `LinkPolicy::PreserveLinks`.
- Insert/Append/Overwrite act on the main track and refuse if it is locked; a sound-only file never moves the picture.
- After placing material the playhead goes to the end of the inserted clip.
- UI drop on an occupied place creates a track above (video).
- `consume_key`: most specific chord first, otherwise a shorter chord eats it.
