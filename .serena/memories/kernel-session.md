# Kernel session (`crates/kernel/src/session`)

One montage opened for many clients. `Host` belongs to the program, `Session` (Clone, Send, Sync, one pointer) is what windows and adapters hold.

- **Two doors, one road.** `Session::handle(link, RequestId, Request)` serves every `protocol::Request`; own code uses typed `view / run / run_once / undo / redo / begin_gesture / preview / commit_gesture / cancel_gesture`. Differences are only parsing.
- **Short lock.** Documents are prepared, serialized and dropped outside; under the lock there are only pointers and checks. `kernel::is_under_lock()` guards ports and drops; `tests/lock_memory.rs`, `session/tests/heavy_work*`. Measure: `cargo run --release -p kernel --example lock_cost`.
- **Order:** recall -> cheap checks -> rights -> disk/port/document -> release. The first answer under an operation key is never replaced. Refusals with `may_retry`, `Forbidden` and a closed link are not remembered.
- **One-time consent** of the owner is spent by an operation (`Stage::Spent`), returns if the operation is asked to retry, disappears when it ends (`Hub::remember`).
- **Gesture** belongs to the connection that began it; one consent covers the whole gesture. `GestureLost` tells why it ended. Someone else's edit of the same objects makes the client confirm again (`gesture.recounted`).
- **Answers of services** are merged by question: `View::learned(knowledge)` -> `Host::learn(&Learned)`; answers for a former project are refused. `Host::awaited()` lists what clients wait for.
- **Ports** (`session/ports.rs`): `Clock`, files, identities, `Actions` (list, ready, access, perform), `Resources` (list, ready, right, prepare -> `Prepared{bytes, make}`: the kernel reserves room before `make`; a dropped `Reserved` returns by itself at the next call), `Readings` (list, ready, read by `ReadingAsked`, same `Frozen` as the rights check; confirmed state and root place only). They get a `Frozen` document through `Host::frozen(asked.project, variant)`; the engine side is `mem:engine-ports`. A lease is read in pieces by `Fetch`, right and term are checked on every piece. `JobOrder.errand` carries what the executor needs; `ResultIs` says whether the result belongs to the project. Files are opened only by `Asked::real(sent)`, never by the sent string.
- **A job that ends with an edit**: `Host::finish_job_editing(run, &JobEdit)` (`session/results.rs`). Inputs are compared, the package is prepared and its commands are checked against the rights of the order outside the lock; the edit and the end of the job come out under one lock, `Edited` before `Done`. `Finished::NotNow(run)`: hand of the customer (`WhileInHand::Waits`) or the end of the program; executors are rung when it passes. Only a job with an input and `ResultIs::ForItsProject` may edit. `JobOrder.answer` travels to the customer with `job`. Services on top of it: `mem:works`.
- Opening another project stops jobs that counted for the former one (`outdated`); `ResultIs::OnItsOwn` goes on.
- A crash of a port or of preparing leaves the document intact (`kernel.crashed`); a crash under the lock forbids edits (`session.damaged`), reading and saving still work.
- Protocol description: `docs/core/protocol.json` and `language.json`, checked and written by `cargo xtask language [--write]`. Every kernel refusal reason is in `kernel::reasons::ALL` with words.
- **Rights of one connection** (`rights/personal.rs`): `Effective` = connector rights plus the owner's word on this client; every check goes through it. Caps live in `Account::newcomers` too. A new action or resource declares its rights in `Capability.rights`: the matrix tests (`tests/matrix.rs`, `src/app/door_tests/rights_matrix.rs`) are red until it is listed there.
- **Branches**: every branch has its own document and history; `Where::{Named, Chosen}` is resolved under the lock. Rights, bases, accepting, reverting: `mem:variants`.
- Tick: `host.tick()` then `ear_for_tick().wait_for_news(..)`.

## Window as a client
- `src/session`: builds the `Host` (ports, `[clients]` limits in `settings.rs`), connects the owner window, `Keeper` runs two threads (deadlines, news) and stops with them on drop.
- `src/app/window_controller.rs`: owner `Link` plus the last `View`; every edit goes through `Session`, then `follow()` takes a fresh view. `catch_up()` at the start of a frame shows edits of others. It shows one branch at a time; late answers carry a `Seat` (branch and place): `mem:variants`. A preview without an open gesture is an ordinary command (typed numbers).
- Refusals of the kernel in the window's words: `src/refusal_words/core.rs`.
- Tests: `src/app/neighbour_tests.rs` (a foreign program speaking only the protocol), `src/session/tests.rs`.
- `EditorController` may be named only in `crates/document`, the kernel session and `src/scene` (rule `bypass`).
