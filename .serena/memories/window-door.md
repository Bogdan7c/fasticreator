# The window for other programs (2026-12-28)

What is open, chosen and playing in the editor window, and wishes about it. Contract: `docs/core/contracts.md`, section 12. For outsiders: `docs/core/clients.md`, "Окно и показ". The door itself: `mem:door`.

## Where
- Words: `protocol::window` (`WindowState`, `WindowShow`, `WindowChoice`, `RangeChoice`, `PlayerPlay`, `PlayerSeek`, `WindowBusy`), event `EventBody::WindowChanged`. SDK: `crates/client/src/window.rs`.
- Port: `src/session/window` (`WindowPort` for the window, `NoWindow` for the service). `WindowDesk` holds the last picture; reading never waits for a frame and never wakes the window. The playhead between frames is counted from `Walk`.
- Road of a wish: `WindowPort::perform` -> `Errands::ask_window` (queue, wake) -> `EditorApp::follow_door` -> `fulfil` (`src/app/window_desk/wishes.rs`) -> `tell_window_after` -> answer. The picture is put on the desk before the answer.
- Window side: `src/app/window_desk/`: `sight` (cheap picture and its translation), `busy`, `named` (where an object is), `showing`, `choosing`, `playing`.
- Pace of news: `[clients]` `window_milliseconds`, `playhead_milliseconds`.

## Invariants
- A wish is checked whole before anything moves; then it ends in the same owner function as the hand. No second implementation. "Play or pause" of the person is `Play`/`Pause` (`PlaybackBridge::resolved`).
- The hand is first: gesture, crop, typing, question, voice, armed motion recording -> `window.busy` with `doing`. Play and pause wait only for a question and a voice recording. Opening another project asks the same `busy_with`.
- Delete of the person is computed in one place, `src/app/delete_aim.rs`. When a program changes the selection (`with_the_hand_kept`), `UiState::delete_hold` keeps the former target with its seat until the person clicks or chooses something. Any new way to select by hand must call `release_delete`; any new thing Delete can remove needs a `DeleteTarget` variant.
- The project is checked twice: in the kernel when the wish is admitted, in the window when it is done (`check_project`).
- News of different authors are never folded together. At rest there is no news and no work but one comparison.
- `UiState::forget_project` destructures every field: a new field does not compile until someone decides whether it survives a change of project.
- A program never starts listening to speech and never opens the inspector; it does open the library panel for words, through the settings action (`reveal_panel`).
- Every `session` row of the inventory has `wishes` or a reason in `notes`; guarded by `tests/architecture/window.rs`.

Tests: `src/app/window_tests/` (live window + real client; the guide's conversation included), `src/session/window/tests.rs`, `crates/kernel/tests/window.rs`, `src/app/new_project_tests.rs`, `tests/serve.rs` (no window). Conversations of the guide are repeated by `tests/service/dialogs.rs` for both.
