# The door: other programs in the open project (2026-12-28)

Human-readable: `docs/core/clients.md`. Contracts: `docs/core/contracts.md`.

## Layers
- `crates/protocol` words; `crates/kernel/src/session` decides rights; `crates/channel` carries messages (local socket, stdin/stdout, WebSocket on 127.0.0.1/::1 only); `crates/client` is the SDK.
- `src/session/door/`: settings `[door]`, `connectors.json` (0600, only the SHA-256 print of a secret, cross-process lock), levels of rights, last deeds, questions to the owner. `DoorDesk::{follow, carry_out, view, questions}` is the whole API for the window.
- `src/session/project/`: `ProjectHome` keeps document, file path and generation together; nobody else may change one of them alone (rule `bypass`).
- `src/serve/`: `--serve [project] [--stdin]`, `--connectors`.
- Window: `src/ui/connections/` (page and question card), `src/app/door_desk.rs`, `src/state/connections.rs`.

## Invariants
- Both channels are off by default. A secret is shown once and never logged; `Debug` hides the secret and its print.
- Before refusing a knock or a page the door asks for fresh passes (`Door::renew_passes_by` -> `Admission::renew`), at most 4 times a second for the whole crowd (`channel/src/renewal.rs`).
- The reader thread notices that the peer is gone (POLLHUP, lost line, WebSocket goodbye) while `handle()` is still running and calls `Session::stop_delivering`: frames and sound are dropped, an edit in progress is finished. A peer that only finished speaking still gets its answers. stdin/stdout cannot tell this; there only a cut from our side stops the work. Such a reader may sleep forever after the cut, so it holds the session only weakly (`Place` owns it).
- An unreadable `connectors.json` lets nobody in and is never overwritten.
- A page connects only from an address its connector lists; Host and Origin are checked before the first message.
- Replacing the document goes under the kernel lock with the same check that promised nothing is lost.
- After a reconnect under another client number the SDK answers `OutcomeUnknown` instead of repeating an edit.
- Without a window the owner is `Away` and every question is answered "no" at once.

Tests: `src/session/door/tests.rs`, `src/app/door_tests.rs`, `src/session/project/tests.rs`, `tests/{serve,web_bench,guide}.rs`, `crates/client/tests`, `crates/channel/tests`.
