# Kernel session (`crates/kernel/src/session`)

One montage opened for many clients. `Host` belongs to the program, `Session` (Clone, Send, Sync, one pointer) is what windows and adapters hold.

- **Two doors, one road.** `Session::handle(link, RequestId, Request)` serves every `protocol::Request`; own code uses typed `view / run / run_once / undo / redo / begin_gesture / preview / commit_gesture / cancel_gesture`. Differences are only parsing.
- **Short lock.** Documents are prepared, serialized and dropped outside; under the lock there are only pointers and checks. `kernel::is_under_lock()` guards ports and drops; `tests/lock_memory.rs`, `session/tests/heavy_work*`. Measure: `cargo run --release -p kernel --example lock_cost`.
- **Order:** recall -> cheap checks -> rights -> disk/port/document -> release. The first answer under an operation key is never replaced. Refusals with `may_retry`, `Forbidden` and a closed link are not remembered.
- **One-time consent** of the owner is spent by an operation (`Stage::Spent`), returns if the operation is asked to retry, disappears when it ends (`Hub::remember`).
- **Gesture** belongs to the connection that began it; one consent covers the whole gesture. `GestureLost` tells why it ended. Someone else's edit of the same objects makes the client confirm again (`gesture.recounted`).
- **Answers of services** are merged by question: `View::learned(knowledge)` -> `Host::learn(&Learned)`; answers for a former project are refused. `Host::awaited()` lists what clients wait for.
- **Ports** (`session/ports.rs`): `Clock`, files, identities, `Actions` (list, ready, access, perform), `Resources`. Files are opened only by `Asked::real(sent)`, never by the sent string.
- A crash of a port or of preparing leaves the document intact (`kernel.crashed`); a crash under the lock forbids edits (`session.damaged`), reading and saving still work.
- Protocol description: `docs/core/protocol.json` and `language.json`, checked and written by `cargo xtask language [--write]`. Every kernel refusal reason is in `kernel::reasons::ALL` with words.
- Tick: `host.tick()` then `ear_for_tick().wait_for_news(..)`.

Not wired into the window yet: `src/app/window_controller.rs` still owns an `EditorController`.
