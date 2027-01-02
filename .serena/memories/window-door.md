# The window for other programs (2026-12-28)

What is open, chosen and playing in the editor window, and wishes about it. Contract: `docs/core/contracts.md`, section 12. For outsiders: `docs/core/clients.md`, "Окно и показ". The door itself: `mem:door`.

## The window is switched only by the person
A program never changes the selection, the range, an open tool or the place (variant, montage, look, format, table), and never starts the trial without pauses: thirty keys of the person act on them. It points (`window.point_at`, also at a place): the window lights the thing up and writes who, at what and why; `Show` is a click of the person, and only then the window goes there, selects and opens. Directly it asks only `player.play/pause/seek` and `voice.record/stop` (see `mem:voice-recording`; `voice.stop` passes `busy` because the window knows whose recording it is); the test `playing_changes_nothing_but_time` compares the whole `UiState` and `ClientView`. Do not bring back a wish that switches something.

## Where
- Words: `protocol::window` (`WindowState`, `PointAt`, `PointTarget`, `PlayerPlay`, `PlayerSeek`, `WindowBusy`), event `EventBody::WindowChanged`. SDK: `crates/client/src/window.rs`.
- Port: `src/session/window` (`WindowPort` for the window, `NoWindow` for the service). `WindowDesk` holds the last picture; reading never waits for a frame and never wakes the window. The playhead between frames is counted from `Walk`.
- Road of a wish: `WindowPort::perform` (the place the program saw goes into `Asker::place`) -> `Errands::ask_window` (queue, wake) -> `EditorApp::follow_door` -> `fulfil` (`src/app/window_desk/wishes.rs`) -> `tell_window_after` -> answer. The picture is put on the desk before the answer. `voice.record` alone is answered later, by another frame: see `mem:voice-recording`.
- Window side: `src/app/window_desk/`: `sight` (cheap picture and its translation), `busy`, `named` (where an object is), `playing`, `pointing`.
- The port is the third program port: `ProgramPorts::of(settings).and(shelves).and(window)`, the same order in the service.
- Notes and highlights: state `src/state/pointing.rs` (`PointingBoard`), the line in the status bar `src/ui/program_notes.rs`, dashed frames `src/ui/timeline/pointing_marks.rs`, sizes `LayoutConfig::pointing`.
- Pace of news: `[clients]` `window_milliseconds`, `playhead_milliseconds`.

## Invariants
- A wish is checked whole before anything moves; then it ends in the same owner function as the hand. No second implementation. "Play or pause" of the person is `Play`/`Pause` (`PlaybackBridge::resolved`).
- What the person pressed goes first: a frame with his input (`has_person_acted`) does no wishes at all.
- The hand is first: gesture, crop, typing, question, voice, armed motion recording, the trial without pauses -> `window.busy` with `doing` for everything but `window.point_at`, `player.pause` included. Opening another project asks the same `busy_with`.
- Time belongs to the place the program saw (`version`, or the picture at the time of asking). Another place at the time of doing -> `window.moved`. `window.point_at` without `place` is compared too; `player.pause` and a named `place` are not.
- `Show` answers only for the note it was pressed on: `Note::number` is part of the egui id of the right side of the status bar. While the person has something unfinished (`show_waits_for`, the same `unfinished` as `busy_with`, without the pressed button, the trial and the cursor in a search box: `chrome::is_searching`) it is off with the reason beside it. What it showed becomes the last choice, so Delete is about it; a shown place leaves no target.
- A clip may carry both the mark of "Take changes" (`variant_marks`) and a highlight: the highlight goes around the mark (`variant_marks::around`). `Show` never closes the panel by itself; going to a variant is `show_variant`, the road of the menu.
- One highlight per connector (`Note::by`); it outlives the program and goes out when the connector is shut out (`DoorDesk::lets_in`). `follow_pointing` drops every frame what is gone and where the person already is.
- The project is checked twice: in the kernel when the wish is admitted, in the window when it is done (`check_project`).
- News of different authors are never folded together, and each tells the state its own author left. At rest there is no news and no work but one comparison; the selection is behind an `Arc` and compared by pointer.
- `UiState::forget_project` destructures every field: a new field does not compile until someone decides whether it survives a change of project. Drafts in egui memory: `EditorApp::forget_drafts`; late files: `file_watch::ProjectTurn`, and for another variant `file_requests::AskedIn`; rate and stop of playback: `PlaybackBridge::replace_document`.
- A program never starts listening to speech.
- Every `session` row of the inventory has `wishes` or a reason in `notes`; guarded by `tests/architecture/window.rs`.
- Every step of the window frame (`compose_content` in `src/app/mod.rs`) has a row with a reason in `docs/core/pump.md`; guarded by `tests/architecture/frame.rs` (rule `frame`). Work ordered by a person must end without frames: `Clerk::pursue`. Panels run after the owners, so what a panel accepted is handed over in the same frame by `send_off_hand_wishes` (`src/app/hand_wishes.rs`); The stand gives a minimized window no frames after a press: a test that needs one before the next action draws it via `Window::catch_up`, and such a frame must order, cancel, edit and set nothing (`src/app/editing_tests/after_press.rs`); a queued click is delivered by one step (`deliver`). A lost window ends a drag without a frame (`finish_abandoned_drag`, called from `src/shell/native.rs`); `pursue` repeats are put off by foreign edits for at most 3 s.

Tests: `src/app/window_tests/` (live window + real client; the guide's conversation included), `src/session/window/tests.rs`, `crates/kernel/tests/window.rs`, `src/app/new_project_tests.rs`, `tests/serve.rs` (no window). Conversations of the guide are repeated by `tests/service/dialogs.rs` for both.
- Connections card folders: the card shows `Connector::folders` itself (labelled `off` when no file right acts) and changes it only through `SetFolders`; file grants outside that list are dropped on read (`roles::drop_unseen_folders`). Wear and role removal share `connectors::dress`. A chosen step resets the card switches to `Access::usual(level)`.
