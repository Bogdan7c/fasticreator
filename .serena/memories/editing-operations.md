# Montage functions

User-facing table with all keys: `docs/editing.md`. Update it when a shortcut changes.

Route: key/menu/button -> `ui/editor_request.rs` (one table of shortcuts, scope and labels) -> `app/editor_actions.rs` -> `app/edit_operations.rs` (chooses target clips, turns timeline modes into document policies) -> `EditorCommand` -> `model/project/*`. Consequences of an edit are computed only by the document.

Owners in `src/model/project`:
- `source_edits.rs` — library to timeline: `place_source(media, SourceEdit::{Connect,Insert,Append,Overwrite}, at, links)`, `connect_clip`, `place_for_new_track`, `open_space`, `clear_range`.
- `operations.rs`, `split.rs`, `ripple.rs`, `placement.rs` — trim to playhead, blade, gaps, moves.
- `fine_trim.rs` — roll, slip, slide: `plan_fine_trim` fixes the participants once (never re-plan mid-drag, cuts passing each other would stick), `fine_trim_room` gives remaining shift, `fine_trim` refuses beyond it. UI: `ui/timeline/fine_trim.rs`, `gesture/fine_step.rs`.
- `motion.rs` — the ONLY place for clip time <-> source time (`ClipMotion::{Forward,Reverse,Hold}`), reverse, freeze frame.
- `presence.rs` — enabled/disabled, fades.
- `creative.rs` — effects, transitions, titles. `link.rs` — linked clips. `clipboard.rs` — copy, paste, attributes.

Mouse on tracks (`src/ui/timeline`): `drop_creative.rs` receives `CreativeEntry` payload from library tiles and reports `CreativeDrop` (the app applies it with the same rules as a click), `fade_handles.rs` (Select tool only), `transitions.rs` edge drag, `drop_media.rs` media cards.

Time range (I/O): `state/time_selection.rs` (UI state, not in the document), `app/range_actions.rs`, `ui/timeline/range_band.rs`, `Project::remove_range` ripples all unlocked tracks by the same length and refuses (`LinkedTrackLocked`) if a partner of an affected clip is on a locked track; `TransportAction::PlayRange` stops at the end in `playback_bridge.rs`.

Rules:
- Linked picture and sound move together under `LinkPolicy::PreserveLinks`.
- Insert/Append/Overwrite act on the main track and refuse if it is locked; a sound-only file never moves the picture.
- After placing material the playhead goes to the end of the inserted clip.
- UI drop on an occupied place creates a track above (video).
- `consume_key`: most specific chord first, otherwise a shorter chord eats it.
- `split_clips` with `PreserveLinks`: a partner lying entirely right of the cut stays linked to the right half.
- Text clips have no source material: `trimmed_geometry` never limits them by source start.
- `model/project/ripple_start.rs::ripple_trim_start`: подрезка начала с магнитом. Клип остаётся на месте, хвост едет; план считается от снимка (`PlannedClip::duration`) и репетируется на копии документа. `gesture/trim_step.rs::reach` доводит край ровно до предела делением пополам.
- `model/project/magnetic_move.rs::plan_magnetic_move`: перенос с магнитом. Клипы главной дорожки переставляются (граница — середина соседа), уход на другую дорожку смыкает монтаж, приход раздвигает. Места считаются от снимка жеста. `RippleEdit` теперь только про подрезку. `plan_shift` двигает по строкам только клипы рода ведущего (картинка/звук). Новую дорожку за краем списка заводит отпускание: `drag.rs::PendingTrack` + `RowUnderPointer`.
- Переходы, исчезнувшие посреди жеста, возвращает `EditorController::apply` из снимка `OpenGesture::transitions_at_begin`.

## Retiming (2026-12)

`Project::retime_clip(clip, speed, gap, links)` (`src/model/project/retime.rs`) is the only path for the speed command: with the magnet the main track follows in both directions; otherwise picture/text tracks only give way (no overlap), sound tracks stay. `set_clip_speed` is a primitive that does not look at neighbours. The inspector gets the policies through `InspectorSelection::with_policies`.

## Moving onto a new track (2026-12)

`Project::plan_lift` (`model/project/magnetic_move.rs`) is the only planner for a clip that gets its own track, both for a drop outside the track list and for `ShiftPlan::NeedsTrack`. It returns `LiftPlan { start, companions }`: when a sound is lifted, its picture on the main track decides the start (magnet rearranges, without the magnet an occupied place is a conflict). `move_sound_rows` sends linked sound clips to the row under the pointer; rows are counted from the gesture snapshot. Never move a partner by the raw pointer shift: that produced overlapping clips on the main track.
