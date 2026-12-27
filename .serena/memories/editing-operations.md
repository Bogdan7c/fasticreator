# Montage functions

User-facing table with all keys: `docs/editing.md`. Update it when a shortcut changes.

Route: key/menu/button -> `ui/editor_request.rs` (one table of shortcuts, scope and labels) -> `app/editor_actions.rs` -> `app/edit_operations.rs` (chooses target clips, turns timeline modes into document policies) -> `EditorCommand` -> `model/project/*`. Consequences of an edit are computed only by the document.

Owners in `crates/document/src/model/project`:
- `source_edits.rs` — library to timeline: `place_source(media, SourceEdit::{Connect,Insert,Append,Overwrite}, at, links)`, `connect_clip`, `place_for_new_track`, `open_space`, `clear_range`.
- `operations.rs`, `split.rs`, `ripple.rs`, `placement.rs` — trim to playhead, blade, gaps, moves.
- `fine_trim.rs` — roll, slip, slide: `plan_fine_trim` fixes the participants once (never re-plan mid-drag, cuts passing each other would stick), `fine_trim_room` gives remaining shift, `fine_trim` refuses beyond it. UI: `ui/timeline/fine_trim.rs`, `gesture/fine_step.rs`.
- `motion.rs` — the ONLY place for clip time <-> source time (`ClipMotion::{Forward,Reverse,Hold}`), reverse, freeze frame.
- `presence.rs` — enabled/disabled, fades.
- `creative.rs` — effects, transitions, titles. `link.rs` — linked clips. `clipboard.rs` — copy, paste, attributes; `paste_clip_effects` replaces only picture effects (unshared copies; sound effects, style, own masks stay).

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

`Project::retime_clips(paces, gap, links)` (`crates/document/src/model/project/retime.rs`) is the only path for the speed command: with the magnet the main track follows in both directions; otherwise picture/text tracks only give way (no overlap), sound tracks stay. `set_clip_speed` is a primitive that does not look at neighbours. The inspector gets the policies through `InspectorSelection::with_policies`.

## Moving onto a new track (2026-12)

`Project::plan_lift` (`model/project/magnetic_move.rs`) is the only planner for a clip that gets its own track, both for a drop outside the track list and for `ShiftPlan::NeedsTrack`. It returns `LiftPlan { start, companions }`: when a sound is lifted, its picture on the main track decides the start (magnet rearranges, without the magnet an occupied place is a conflict). `move_sound_rows` sends linked sound clips to the row under the pointer; rows are counted from the gesture snapshot. Never move a partner by the raw pointer shift: that produced overlapping clips on the main track.

## Frame grid and whole pairs (2026-12)

- `FrameRate::frame_start_at / nearest_frame_start` are the only frame rounding. Mouse moves/trims go through `gesture::frame_shift`; ruler clicks, markers, drops and the range use the same methods. Snapping to a target wins over the grid.
- Edits "at the playhead" use `EditorApp::edit_point()` (`Project::edit_point`: start of the visible frame, or a clip edge inside it), never `player.playhead()` directly. `shown_clips()` = clips whose frame is on screen; `crossing_playhead()` = clips that can be cut there.
- `trimmed_geometry` refuses clips shorter than one frame; speed-up below one frame is `ClipOpError::TooShortForSpeed`.
- Speed maths rounds: `Clip::length_for` rounds down, `Clip::fits_material` forgives less than one 48 kHz sample. Use them instead of comparing `source_range().end()` with the source length, otherwise a saved project may not open.
- A drag step is one atomic command (`actions_for_steps` builds `EditorCommand::Group`). Marquee and clicks select whole pairs via `Project::with_partners`.
- `src/app/random_edits_tests.rs` plays random montages through the real window and checks overlap, pairs, minimum length, save/open and undo. After changing edit operations run `FASTICREATOR_RANDOM_EDITS=500 cargo test -p fasticreator --bins random_edits`; a failure prints the run number and all steps.

## Neighbours moved by the preview (2026-12)

- Every drag frame is `EditorAction::Preview(command)`: the document as it was at the press plus one command. `OpenGesture::base` keeps that document, `EditorController::document_before_preview` hands it to the timeline (`ClipsContext::before_drag`), and gesture planners must plan on it, never on the drawn document. The result depends only on where the pointer is now: neighbours, keyframes, transitions and fades come back by themselves.
- Emitters of `Preview`: clip move/trim/fine trim, fade handles, transition edges, keyframe diamonds (`KeyframeDrag` keeps the address at the press and the shown one), the speed slider. A preview command must describe the whole edit, not the difference from the drawn document. An ordinary `Command` during an open gesture joins the base and the last preview command is replayed on top. Where the clip cannot land (`DragStep::Blocked`) the panel sends `PreviewNothing`: the base is shown.
- `random_edits_tests.rs` checks two path invariants: away and back changes nothing; a direct drag and a detour end in the same document.
- `home_is_closer` (`timeline/snap.rs`): snapping never pulls an edit that is closer to its start than to the target.
- The row of the dragged clip is always processed, even outside the visible rows (`tracks.rs::dragged_row`), otherwise egui loses the drag. Autoscroll (`autoscroll_step`) works on both axes and starts only after the hand moves toward the edge.
- Draggable widgets need ids that do not depend on layout order: a slider can remove the section above itself.
- After snapping or frame rounding the group shift passes `TimelineDrag::keep_after_start` again: rounding looks at the grabbed clip only.
- `EditorController::commit_gesture` records nothing when the document equals the state before the gesture.
- Overlap is forbidden on the main track only; other tracks are layers (`placement.rs` header).

## Effect layers
`EditorCommand::AddEffectLayer { effect, range, place }` = one undo step. UI: `ui/timeline/effect_layer.rs` (time range, ghost, edge zone) + `CreativeDrop::Layer`; app: `EffectDestination::{Clips, Layer}` in `app/creative_actions.rs`. A drop on a clip body gives the effect to the clip; past clips, on the ruler or on the upper edge of a row of the suitable kind makes a layer. Tests: `app/effect_layer_tests.rs`.
- No piece shorter than a frame: `remove_range` widens itself to clip edges closer than a frame (`without_scraps`, retimed clips end between frames), `remove_ranges` merges ranges that close; `split_clips` refuses to cut that near an edge. Inner multi-step edits use `split_anywhere`.
- Autosave never writes an open gesture: `EditorController::begin_autosave` takes `history.current()` while a gesture is open (a clip under the hand, an unapplied crop). `begin_save` (Ctrl+S, closing) writes what is on screen.

## Occupied places (2026-12-26)

- `model/project/occupied.rs` answers for a clip led onto another clip; it never edits, commands do. `settle_aside` moves the gesture's clips of one kind together to the nearest free row or returns `NewRow`s; `settle_over` (setting "Replace") returns `TakenSpot`s, but only for the kind led by hand, linked sound still goes aside; `pressed_start` = edge to edge after a small overlap; `row_for_new` for library drops.
- `gesture/move_step.rs::MovePlan::without_covering` is the only caller for drags; it runs after every planner (magnet, shift, lift). `PendingTrack { rows, companions, spots }` is applied on release. Commands: `MoveToNewTrack(NewRow)`, `ClearSpot { spot, keep, links }` (goes before the moves in one `Group`).
- Sounds of two main-track pictures may overlap (J/L cuts): `sounds_may_meet`. Everything else on one track must not. Trims of pictures/titles and `fine_trim` slides stop at a neighbour on every track, sound edges do not.
- Setting: `workspace/occupied.rs`, `[occupied]`, page Settings → Timeline, reaches the timeline through `TimelineOptions` → `EditModes`.
- Row heights during a drag come from the document before the drag (`fill_row_offsets`), otherwise an emptied effect-layer row grows under the pointer and the clip flips between rows.
- `random_edits_tests::newly_covered` checks that a move hides nobody.
