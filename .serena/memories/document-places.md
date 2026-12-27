# Document, places and answers (crate `document`, since file version 51)

Contract: `docs/core/contracts.md` §2–§5. The document knows nothing about what a window shows or what services counted.

- **Place** `{ sequence, look, format }` (`model/project/place.rs`): every command and read names it; `Place::MAIN`. A gone place = `CommandError::PlaceGone`, the root is never touched instead. A closed compound can be edited without entering it.
- **View** is the client's: `src/state/client_view.rs` `ClientView` (place, trail, preview quality). It changes neither revision, dirtiness nor undo. Quality is stored in the file part `view`, old files are read.
- **Window door**: `src/app/window_controller.rs` `WindowController` owns `EditorController` + view + `Readings`. `document()` = shown, `stored_document()` = stored. Late answers of services carry the full place they were asked from: `apply_at`, `complete`, `apply_beside_gesture(place, ..)`, `read_from(place)`.
- **Readings** (`model/readings.rs`): cached seen document; key = pointers of the snapshot, place, heard sounds, camera paths. Bodies are not in the key: layout is measured without the fall.
- **Knowledge** (`model/knowledge/`): immutable answers of services (bodies per place, camera paths, heard sounds) with own `KnowledgeRevision`; `Told{Exact,Rough,NotReady}`. `Basis::Final` refuses with `NotReady(questions)`, `Basis::AsShown` takes what the window shows. `Knowledge::hear(&stored)` gives the document under sound; the stored one never keeps the heard. `EditorController::learn` is not an edit.
- **Sharing** (`model/shared.rs`): clip, track, source, montage are behind `Shared`; clone is cheap; change through `make_mut`-like access only when something differs. History is bounded by count and by bytes (`[history]` in workspace.toml, `model/weight.rs`; every new model struct needs `weighs!`).
- **Numbers** (`model/ids.rs`, `ids/`): one counter per project, outside snapshots and equality; a number is never given twice, even after undo. An edit takes numbers into a draft, `Prepared::on(snapshot, place, command, basis) -> confirm()` fixes them or returns `NumbersTaken` (prepare again). A gesture keeps the numbers of what it created.
- **Gesture**: preview lies beside the confirmed document; a foreign edit is confirmed under it and the gesture is replayed; a step that no longer fits takes the whole gesture off (`GestureOutcome::Lost(reason)`). Preview from another place is not a commit.
- **Outcome**: `CommandOutcome::{created(), touched()}` compare snapshots (`model/difference*`), `Touched{object, place, change}`; only different pointers are walked.
- **Identity** (`model/identity.rs`, port `IdentitySource`, program: `src/identity.rs`): `ProjectId`, Save As to another file makes a new one with `copied_from`.
- Direct edits of `Project` copies in `src` are impossible (methods are crate-private; tests use `DirectEdits`). Rule: `tests/architecture/bypass.rs`.
- Removed: `BodyBoard`, `IdAllocator`, `SetProjectSettings`, `SetClipVolumeLine`, `EditorAction::Complete`.
- Kept physics files are found by `World::essence()` (Debug text): a change of model structs makes them count once again (`docs/backlog.md`).
