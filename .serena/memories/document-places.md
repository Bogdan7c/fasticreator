# Document, places and answers (crate `document`, since file version 51)

Contract: `docs/core/contracts.md` §2–§5. The document knows nothing about what a window shows or what services counted.

- **Place** `{ sequence, look, format }` (`model/project/place.rs`): every command and read names it; `Place::MAIN`. A gone place = `CommandError::PlaceGone`, the root is never touched instead. A closed compound can be edited without entering it.
- **View** is the client's: `src/state/client_view.rs` `ClientView` (place, trail, preview quality). It changes neither revision, dirtiness nor undo. Quality is stored in the file part `view`, old files are read.
- **Window door**: `src/app/window_controller.rs` `WindowController` is the owner's client of `kernel::Session` (see `mem:kernel-session`): last `View` + place + `Readings`. `document()` = shown, `stored_document()` = stored. Late answers of services carry the full place they were asked from: `apply_at`, `complete`, `apply_beside_gesture(place, ..)`, `read_from(place)`.
- **Readings** (`model/readings.rs`): cached seen document; key = pointers of the snapshot, place, heard sounds, camera paths. Bodies are not in the key: layout is measured without the fall.
- **Knowledge** (`model/knowledge/`): immutable answers of services (bodies per place, camera paths, heard sounds) with own `KnowledgeRevision`; `Told{Exact,Rough,NotReady}`. `Basis::Final` refuses with `NotReady(questions)`, `Basis::AsShown` takes what the window shows. `Knowledge::hear(&stored)` gives the document under sound; the stored one never keeps the heard. `EditorController::learn` is not an edit.
- **Sharing** (`model/shared.rs`): clip, track, source, montage are behind `Shared`; clone is cheap; change through `make_mut`-like access only when something differs. History is bounded by count and by bytes (`[history]` in workspace.toml, `model/weight.rs`; every new model struct needs `weighs!`).
- **Numbers** (`model/ids.rs`, `ids/`): one counter per project, outside snapshots and equality; a number is never given twice, even after undo. An edit takes numbers into a draft, `Prepared::on(snapshot, place, command, basis) -> confirm()` fixes them or returns `NumbersTaken` (prepare again). A gesture keeps the numbers of what it created.
- **Gesture**: preview lies beside the confirmed document; a foreign edit is confirmed under it and the gesture is replayed; a step that no longer fits takes the whole gesture off (`GestureOutcome::Lost(reason)`). Preview from another place is not a commit.
- **Outcome**: `CommandOutcome::{created(), touched()}` compare snapshots (`model/difference*`), `Touched{object, place, change}`; only different pointers are walked.
- **Identity** (`model/identity.rs`, port `IdentitySource`, program: `src/identity.rs`): `ProjectId`, Save As to another file makes a new one with `copied_from`.
- Direct edits of `Project` copies in `src` are impossible (methods are crate-private; tests use `DirectEdits`). Rule: `tests/architecture/bypass.rs`.
- Removed: `BodyBoard`, `IdAllocator`, `SetProjectSettings`, `SetClipVolumeLine`, `EditorAction::Complete`.
- Kept physics files are found by the words of the montage (`crates/essence`, `essence::essence!` next to every model struct): a new field does not compile until it is told or put into `apart` with a reason. `Option`/`Vec` fields are silent when empty. Golden samples: `engine solids/essence_tests.rs`; on purpose only — raise `COMPOSITION` in `solids/shelf.rs`.

## Several authors (since 27.12.2026)

- `Author` (`OWNER` = the window), `Operation`, `Signature`. Methods without an author are the window's; others are `apply_by`, `undo_by`, `redo_by`, `begin_gesture_by`, `preview_by`, `commit_previewed(&signature, stamp)`, `document_for`.
- **One path of an edit**: `editor/batch.rs` `Batch` over a copy. `run` (refusal names the part) or `take` (refusal about the command itself), `document()` settles derived state between commands, `finish` tidies once and checks rules. Entrances: `Prepared::on`, `Standpoint::prepare`, `apply_to` / `apply_batch_to` (trial, never confirmed). `commands` closures return their own account `T` and own refusal `E: From<CommandError>`.
- **Edit from an older version**: `controller.standpoint(author, expected)` (a few pointers, under the lock) -> `prepare(place, reads, commands)` (outside, runs twice) -> `publish(ready, &signature)` (`Outdated` = prepare again). `Unprepared::{Refused(E), Conflict, Overtaken { conflict, refusal }}`. Four conditions: contracts §4.
- **Units of dispute**: `model/dispute.rs` (`Unit`, `Part`, `Claims`, `Hold`). What is not named there is disputed as a whole object. A clip that moved into another montage (Fold) is disputed whole; a key leans on the clip's clock.
- **Merge**: `model/project/merge/`, `Sides { base, ours, theirs }.merge(&knowledge)`; symmetric; used by undo, by reverting someone's work and by branches (`mem:variants`). Every model struct implements `Inherit` (`model/inherit.rs`).
- **Rules of a document**: `model/project/rules.rs`, `breaches_since` after every package, gesture, undo and merge; walks only what changed (`rules/changes.rs`). `Rule::code()` shares the dictionary with `operations::reasons`. A new way to break a document = a new rule + a test in `rules/tests.rs`.
- **Whole values under a hand**: `editor/rebase.rs` turns a command with a whole value into the touched field only. A new command with a whole value must get a branch there, otherwise a gesture overwrites the neighbour's field.
- Older versions are kept only after `share()` (automatically with the first foreign edit); one window alone keeps none. `stop_sharing()` drops them.
- Number counter: `begin_autosave(AutosaveScope::{Everything, Counter})`, `project_file::raise_counter` silently rewrites one number and never touches a file it does not know.
- Random checks: `editor/tests/dice*`, `several_hands/random.rs`; run more rounds in release after changing disputes or merge.
