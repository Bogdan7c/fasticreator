# Keyframe curves, protected ends, repeats (2026-12-25, stage 1 step 4)

## Model
- `project/ends.rs`: `ClipEnds{ByKind, Loose, Kept(EndMarks{Auto, Placed})}` per clip, habit `KeepEnds{Graphics, Everything, Nothing}` in `ProjectSettings`. `trim_clip` asks `Clip::kept_ends(habit)` and calls `stretch_between_ends`, otherwise keys stay on frames. Auto middle = the longest gap without keys, only if not shorter than entrance and exit. Repeating tracks are ignored there and never moved (`RepeatedKeys::StayWithin`).
- `keyframe/graph.rs`: `Graph::of(TrackRef)`; height is `Value`, `Distance` (Position: passed way) or `Steps`. `tip` / `pulled` / `with_reach` translate handles to `Easing` in values or speed. UI never computes easing itself.
- `keyframe/spring.rs`: `Easing::Spring(Spring{bounce, from, to})`; frequency derives from bounce, always settles; `from..to` is the part left after a cut (reversed when from > to).
- `keyframe/repeat.rs`: `KeyframeTrack.repeat: Option<Repeat{way, from}>`, `cycle()` needs two keys. `evaluate` folds time; `window` writes out the visible passes (`unrolled`) when the start of the pass is cut off. `from_keys` drops the repeat: whoever rebuilds a track must restore it. Not allowed for contour poses and Volume (`KeyframeParameter::can_repeat`).
- Key moves are only group moves: `EditorCommand::MoveClipKeyframes{keys, by: TimeShift}` (all or nothing).

## UI
- `state/key_desk.rs` (`TimelineState::keys`): open, view, active and hidden curves, selection of many keys of ONE clip, drag. Remembered in `workspace.toml` as `key_panel`.
- `ui/timeline/keyframes/`: `mod, header, lanes, curves, strokes, plot, hand, ends, marks`. Places inside the panel are drawn by `place_in` (`new_child`), never `scope_builder`: that moves the parent cursor and the panel grows each frame.
- `ui/key_menu.rs` is shared by inspector, lanes, graph and picture; `show_for` applies easing/delete to all selected keys. The menu must not change its height while a handle is dragged.
- `curve_shelf.rs` (`UiState::curves`, `curves.json`): menus leave requests with `ask`, `follow_curve_requests` passes them to the owner of the shelves (`mem:shelves`).

## Tests
`app/curve_tests.rs` (window), `keyframe/{graph,spring}.rs`, `keyframe/repeat_tests.rs`, `project/ends_tests.rs`, `project_file/tests/motions.rs`, random edits include ends and group moves.
