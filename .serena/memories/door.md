# The door: other programs in the open project (2026-12-28)

Human-readable: `docs/core/clients.md`. Contracts: `docs/core/contracts.md`.

## Layers
- `crates/protocol` words; `crates/kernel/src/session` decides rights; `crates/channel` carries messages (local socket, stdin/stdout, WebSocket on 127.0.0.1/::1 only); `crates/client` is the SDK.
- `src/session/door/`: settings `[door]`, `connectors.json` (0600, only the SHA-256 print of a secret, cross-process lock), levels of rights, last deeds, questions to the owner. `DoorDesk::{follow, carry_out, view, questions}` is the whole API for the window.
- `src/session/project/`: `ProjectHome` keeps document, file path and generation together; nobody else may change one of them alone (rule `bypass`). `Scribe` (`scribe.rs`) is the one thread that writes on request and counts the autosave period, the same for the window and the service; it never needs a frame.
- `src/session/project/copies.rs`: `Work`, `KeptCopy`, recognised by the hidden note `.name.note` (former file, told or not, SHA-256 print of the copy). Print differs or the note is broken: an ordinary project, never removed. `KeptCopy` knows the revision it holds; `is_not_needed(saved)` removes it only when the saved snapshot is not older. `ProjectHome` owns the copies of the open project (`copies`), so any covering save removes them. A copy opens as `DocumentOrigin::Rescued`: dirty, no file of its own.
- `src/session/project/places.rs`: `SafePlaces` (personal `Unsaved projects`, beside the project, private folder in the system temp), `Lifetime`: a system temp folder on tmpfs is `UntilRestart`, which is not "saved" (`ending::NotSafe`), the window keeps asking. `Lost` notes `.name.pid.lost`. Rights of a copy and its note: 0600 and no wider than the project. Every place is waited for with a limit (`in_time.rs`).
- `src/ending/`: the end asked for by the system, shared by the window and the service. `Stop` (signals), `LastSave` (own file, else a copy; every disk wait has a limit). Order everywhere: refuse edits and settings of clients (`Host::refuse_edits` + `SettingsHome::stop_accepting`, reason `session.closing`, checked under the kernel lock in `Inside::check_taken`), last save of the project, `SettingsHome::write_last`; the owner still edits, so the window saves twice. While the person parts with the project (from the request to the end of the write) `SaveFlow::follow_clients` holds clients with `NoEdits::Parting` (`window.busy`, retry); a waiting question or dialog lets them in, a question asked for the second time does not. A window that stays calls `LastWork::accept_again`. `DoorDesk::shut` parts with clients (`Door::part_with_all`, up to 1 s: published news leave first), then cuts. Window part: `src/app/ending.rs`; questions about files and copies: `src/app/kept_work.rs`, `src/app/save_flow/stuck.rs`.
- `src/serve/`: `--serve [project] [--stdin]`, `--connectors`. `following.rs`: the running service obeys changed settings (autosave, black box, channels).
- Rights to settings are in no level: `Access.settings` (`SettingsAccess`), two switches on the Connections page or `--read-settings`, `--change-settings`. Settings for outside programs: `mem:settings`.
- Window: `src/ui/connections/` (page and question card), `src/app/door_desk.rs`, `src/state/connections.rs`.

## Invariants
- Both channels are off by default. A secret is shown once and never logged; `Debug` hides the secret and its print.
- Before refusing a knock or a page the door asks for fresh passes (`Door::renew_passes_by` -> `Admission::renew`), at most 4 times a second for the whole crowd (`channel/src/renewal.rs`).
- The reader thread notices that the peer is gone (POLLHUP, lost line, WebSocket goodbye) while `handle()` is still running and calls `Session::stop_delivering`: frames and sound are dropped, an edit in progress is finished. A peer that only finished speaking still gets its answers. stdin/stdout cannot tell this; there only a cut from our side stops the work. Such a reader may sleep forever after the cut, so it holds the session only weakly (`Place` owns it).
- An unreadable `connectors.json` lets nobody in and is never overwritten.
- A page connects only from an address its connector lists; Host and Origin are checked before the first message.
- Replacing the document goes under the kernel lock with the same check that promised nothing is lost.
- After a reconnect under another client number the SDK answers `OutcomeUnknown` instead of repeating an edit.
- Trouble with the project file reaches everyone the same way: event `file_trouble`, `situation.file_trouble`, reasons `file.changed_outside` (conflict), `file.open_elsewhere` and `file.lock_unreadable` (not_allowed_here). The window also shows it in the top bar (`file_label`).
- At the end a separate thread saves before the main one is asked: a hung window loses nothing. Work that fits nowhere is not dropped: `Farewell::PersonDecides` keeps the window with a question. Use `terminal::say` there, never `eprintln!`: with the terminal closed it panics.
- With autosave off the window never writes its own file at the end, only a copy; the service always writes its own file.
- Without a window the owner is `Away` and every question is answered "no" at once.

Tests: `src/session/door/tests.rs`, `src/app/door_tests.rs` (+ `door_tests/settings.rs`), `src/session/project/tests.rs`, `src/app/ending_tests.rs` (the window as a real child process: re-runs the test binary with `FASTICREATOR_TEST_WINDOW`), `tests/{serve,serve_settings,one_writer,web_bench,guide}.rs`, `crates/client/tests`, `crates/channel/tests`.
