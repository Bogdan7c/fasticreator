# Export, background tasks, relink

Human-readable: `docs/media-engine.md`, section "Экспорт".

## Export
- Encoding runs in a helper process: the same binary with `--export-helper` (`src/main.rs` checks the flag before argument parsing). Never call `media_engine::export::export` inside the editor process, see `mem:media-engine`.
- `crates/engine/src/export/request.rs`: formats, quality -> bit rate, `validate` (document only) and `check_destination` (disk; refuses to replace a project source, also through a symlink).
- `media_engine::export::place`: `Publishing{if_taken, folder}` travels request -> task -> helper; the finished file is published atomically (`renameat2 NOREPLACE`, fallback `linkat`), the folder is held by descriptor and compared with its `FolderMark`. `folder.rs` is Linux, `folder_elsewhere.rs` the weaker std version (compiled in tests too).
- The draft is `.fasticreator-<random>.part`, created with `O_EXCL|O_NOFOLLOW` inside the held folder; FFmpeg writes to `/proc/self/fd/N` (faststart reopens by path, so a custom AVIO would not be enough). It is removed only while its inode is the one under the name. The helper reports it (`HelperMessage::Draft`), the parent keeps `DraftOfAnother` (same folder descriptor) and cleans after a crash.
- A published file is a fact: `Finished` wins over a cancel in the queue, in `Watch::after_a_crash` and in the kernel (`ResultIs::OnItsOwn`). The cancel flag is checked once more right before the rename (`UnfinishedFile::publish_unless`). Trust limit: `docs/core/contracts.md` section 8. Before the word (`carrier.rs::answer_the_helper`) the editor re-reads from disk whether the output became a project source, then checks right/cancel. A cancel that loses that race is told to the person: `ExportNews::Finished.late_cancel` / `ExportJob::late_cancel()` (`LateCancel`). A deleted frame format refuses the window's order with words, never falls back to the main frame.
- The window decides at the press: the file was there and the person agreed -> `Replace`, otherwise `Refuse`.
- The queue is shared by the window and kernel clients: `ExportDesk` (`export/desk.rs`), take `queue()` for one call and drop the guard; action `export.video`: `mem:engine-ports`.
- `crates/engine/src/export/queue.rs`: `ExportQueue`, one active job, each with its own `ExportSnapshot`. Knows only the `ExportRunner`/`ExportRun` traits; tests use `export::fake::FakeRunner` (`app.fake_exports`). Survives opening another project. Keeps `[clients] exports_kept` finished jobs. `Attempt` = one try with its own fate; `heard()` grows with every word of a helper.
- `crates/engine/src/export/process.rs`: parent side. Closing the child's stdin = cancel (pipe and cancel flag share one lock, `Talk`); killed 8 s after an unanswered cancel; `poll()` must go on after a cancel or a hung helper is never killed (the service does it in `wait_for_helper`); a crash becomes `Failed` and the leftover draft is removed.
- `crates/engine/src/export/helper.rs`: child side; same `PlaybackPlan` + `build_timeline` as the preview. `protocol.rs`: JSON lines, the project travels in the project-file format.
- `src/ui/export.rs` modal and task list, `src/ui/export/draft.rs` form text -> request. Replacing an existing file needs a second press unless the system dialog already asked.
- Closing during export: `EditorApp::request_close` (`src/app/close.rs`) is the only entry; it asks about the export first, then `ProjectDesk` asks about unsaved changes. The export is dropped only by the real close. Between the two it waits for what the person ordered and a close would lose whole (`CloseState::FinishesWorks`, `src/app/close/finishing.rs`; the rule is `Works::is_all_or_nothing`: one undo step or a written file) and for shelf answers; longer than `layout.works.appears_after` it names them and asks; a failure calls the closing off so that its words are read.
- Closing needs NO frame (2027-01-01): `shell/native.rs` calls `EditorApp::close_is_asked` on `CloseRequested` and `follow_closing` from `about_to_wait` (`Closing::{NotAsked, Underway, PersonDecides, Done}`, pace `looks_at_closing_in`); `shell/closing.rs` calls the person once per question. Wayland cannot unminimize a window itself: there it only asks for attention (xdg_activation). Tests drive the same two methods without frames: `src/app/close/tests.rs`.
- AV1 is offered in MP4 and MKV only (FFmpeg refuses it in MOV).
- `MediaService` no longer has `LongTask`/`Progress`.

## Other
- Project settings in the modal go through `EditorCommand::SetProjectSettings` (document data, undoable), never into the workspace file.
- Relink: `Project::relink_media_source` changes only the path of the existing `MediaId`; `SaveFlow::is_found(path)` clears the offline mark (`app/save_flow/lost.rs`: lost is the path, so variants and undo differ).

## Tests
- `export::*::tests`, `crates/engine/src/export/process_tests.rs` (shell scripts act as the helper), `app::export_tests`, `tests/export_helper.rs` (whole program; encoder cases are `#[ignore]`, one per process, only with the owner's consent).
- `export/helper.rs::perform`: the place is checked before anything long and before the card (`ExportCoder::check_destination`, the very checks of `UnfinishedFile::on`), then improvements first (other processes), then `ExportCoder::open`, then the montage with physics (`Backstage::trusted`), then `export_for`. The order is in the types: `Backstage::with_falls` asks for an `&ExportCoder`. On a software card the whole helper runs with `ExportCoder::ready_picture()` (`export/order_tests.rs`).
