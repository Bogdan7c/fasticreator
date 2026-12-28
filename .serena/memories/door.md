# The door: other programs in the open project (2026-12-28)

Human-readable: `docs/core/clients.md`. Contracts: `docs/core/contracts.md`.

## Layers
- `crates/protocol` words; `crates/kernel/src/session` decides rights; `crates/channel` carries messages (local channel, stdin/stdout, WebSocket on 127.0.0.1/::1 only); `crates/client` is the SDK.
- Local channel per system: `crates/channel/src/local/{unix,windows,elsewhere}.rs`, the seat and the talk are common (`seating.rs`); the SDK mirrors it in `crates/client/src/line/local/`. Windows uses `crates/pipes` (empty crate elsewhere): blocking `PipeEnd` with timeouts and a cut over `interprocess` + `tokio`, no `unsafe` and no async outside it.
- `src/session/door/`: settings `[door]`, `connectors.json` (0600, only the SHA-256 print of a secret, cross-process lock), levels of rights, last deeds, questions to the owner. `DoorDesk::{follow, carry_out, view, questions}` is the whole API for the window.
- `src/session/project/`: `ProjectHome` keeps document, file path and generation together; nobody else may change one of them alone (rule `bypass`). `Scribe` (`scribe.rs`) is the one thread that writes on request and counts the autosave period, the same for the window and the service; it never needs a frame.
- `src/session/project/copies.rs`: `Work`, `KeptCopy`, recognised by the hidden note `.name.note` (former file, told or not, SHA-256 print of the copy). Print differs or the note is broken: an ordinary project, never removed. `Work` holds every branch (`Host::work`). `KeptCopy` knows the `Moment` it holds; `is_not_needed(saved)` removes it only when the saved snapshot is not older, the shown branch included. `ProjectHome::is_safe_in_file/is_safe_in_copy` check the number of the project (`Reached`, `Work.turn`): another one may be open by then. `ProjectHome` owns the copies of the open project (`copies`), so any covering save removes them. A copy opens as `DocumentOrigin::Rescued`: dirty, no file of its own.
- `src/session/project/places.rs`: `SafePlaces` (personal `Unsaved projects`, beside the project, private folder in the system temp), `Lifetime`: a system temp folder on tmpfs is `UntilRestart`, which is not "saved" (`ending::NotSafe`), the window keeps asking. `Lost` notes `.name.pid.lost`. Rights of a copy and its note: 0600 and no wider than the project. Every place is waited for with a limit (`in_time.rs`).
- `src/ending/`: the end asked for by the system, shared by the window and the service. `Stop` (signals), `LastSave` (own file, else a copy; every disk wait has a limit). The text of the file is put together before the wait (`Saving::prepare`, `Work::prepare`, `PreparedFile`): with 32 branches of 3000 clips it takes 0.8–1 s, longer than a hurried disk is given. Window part: `src/app/ending.rs`; questions about files and copies: `src/app/kept_work.rs`, `src/app/save_flow/stuck.rs`.
- `src/serve/`: `--serve [project] [--stdin]`, `--connectors`.
- Window: `src/ui/connections/` (page and question card), `src/app/door_desk.rs`, `src/state/connections.rs`.
- The state of the window and wishes about it: `mem:window-door`.

## Invariants
- Both channels are off by default. A secret is shown once and never logged; `Debug` hides the secret and its print.
- Before refusing a knock or a page the door asks for fresh passes (`Door::renew_passes_by` -> `Admission::renew`), at most 4 times a second for the whole crowd (`channel/src/renewal.rs`).
- The reader thread notices that the peer is gone (POLLHUP, lost line, WebSocket goodbye) while `handle()` is still running and calls `Session::stop_delivering`: frames and sound are dropped, an edit in progress is finished. A peer that only finished speaking still gets its answers. stdin/stdout cannot tell this; there only a cut from our side stops the work. Such a reader may sleep forever after the cut, so it holds the session only weakly (`Place` owns it).
- Windows pipe: random name, owner-only DACL plus a medium label (`ONLY_THE_OWNER`), no remote clients. The name lies in `editor-<pid>.pipe` inside `%LOCALAPPDATA%\fasticreator`; the editor holds that file open (nobody can write or delete it). `pipes::connect` first connects, then checks that the file is still held and still has the same name: only then the secret is sent. So the door drops the `Sign` before the listener, never after. Folders outside `%LOCALAPPDATA%` are refused (an ACL cannot be read safely).
- A pipe has no halves: end of reading = the peer is gone. `Sink::close` cuts the whole pipe, and what was sent before is still delivered. `PipeEnd::is_left` reads ahead up to 64 KiB to notice a leaving peer. Never write zero bytes into a pipe: the reader takes it for the end.
- Futures are polled in our own `Cut::wait` (park/unpark) under `tokio::task::unconstrained`: without it a caller inside a foreign tokio task sleeps forever after ~128 calls.
- Why not AF_UNIX on Windows: `afunix.sys` loses wake-ups of a blocked read (contracts.md, section 8).
- An unreadable `connectors.json` lets nobody in and is never overwritten.
- A page connects only from an address its connector lists; Host and Origin are checked before the first message.
- Replacing the document goes under the kernel lock with the same check that promised nothing is lost.
- After a reconnect under another client number the SDK answers `OutcomeUnknown` instead of repeating an edit.
- Trouble with the project file reaches everyone the same way: event `file_trouble`, `situation.file_trouble`, reasons `file.changed_outside` (conflict), `file.open_elsewhere` and `file.lock_unreadable` (not_allowed_here). The window also shows it in the top bar (`file_label`).
- At the end a separate thread saves before the main one is asked: a hung window loses nothing. Work that fits nowhere is not dropped: `Farewell::PersonDecides` keeps the window with a question. Use `terminal::say` there, never `eprintln!`: with the terminal closed it panics.
- With autosave off the window never writes its own file at the end, only a copy; the service always writes its own file.
- Without a window the owner is `Away` and every question is answered "no" at once.

Tests: `src/session/door/tests.rs`, `src/app/door_tests.rs`, `src/session/project/tests.rs`, `src/app/ending_tests.rs` (the window as a real child process: re-runs the test binary with `FASTICREATOR_TEST_WINDOW`), `tests/{serve,one_writer,web_bench,guide}.rs`, `crates/client/tests`, `crates/channel/tests` (`local.rs`, `leaving.rs` run on every system through `common/caller.rs`; `local_unix.rs`, `local_windows.rs` for the rest), `crates/pipes/tests`.
Windows tests also run under Wine: target `x86_64-pc-windows-gnu`, own `WINEPREFIX`, no display. Wine ignores `FILE_FLAG_FIRST_PIPE_INSTANCE`, so only `listener::tests::a_taken_name_is_never_shared` fails there.
