# Black box: recorder, captures, reports, page (CORE-07)

Owner: `crates/engine/src/black_box` (`BlackBox`). The recorder itself is `crates/recorder`, the journal is `crates/trace`. The table of labels `docs/core/events.md` is checked against the code (`crates/trace/tests/events_table.rs`).

- Labels of the engine outside frames and sound: `crates/engine/src/journal.rs` (timeline.rebuilt, physics.*, tools.*), `crates/neural/src/journal.rs`, `src/state/journal.rs` (interface.*), `media-engine/src/journal/color.rs`. One record per deed, never inside a loop over bodies, particles or pixels.
- `Story::explain` puts instants AND counters among `points`: a cache miss is written as the counter `cache.looked`.
- `Story::chain` (recorder) = links with times, clock error, arrivals. `ARRIVALS` live in `black_box/journey.rs`; `Journey` is the same for the page (30 links at most, the whole chain is the read `diagnostics.chain`).
- Papers of a trouble (`papers.rs`): the project of that very moment comes from `kernel` (`Host::whole_ago`, 10 s of documents per branch, `session/past.rs`). Those documents must leave through `spent`, never be freed under the lock.
- Report (`report.rs`, `evidence.rs`, `inputs.rs`): by default the outline of the project without words (`document::project_file::blank`), facts, seeds, links to inputs with fingerprints of three 256 KB pieces. Personal pieces are off until the person ticks them; `leave_out_the_personal` for programs. `fasticreator --check-report <folder>`: exit codes 0 whole, 1 damaged, 2 not a report.
- Capture (`captures/`): `Snapper` in media-engine draws copies only when a `SnapOrder` exists; read-out goes through `render::Handout` after the frame is shown. Without an order: no passes, no bytes (test `without_an_order_nothing_is_taken_and_nothing_is_added`).
- Real faults for tests: `media_engine::faults` (feature `test-support`): forgotten pictures, idle opener; `crates/media-engine/tests/engine_faults.rs`.
- Page `src/ui/settings/diagnostics`: `mod.rs` first look and the list, `recording.rs` and `problems.rs` everything behind "Recording settings", `journey.rs` an opened problem, `report.rs` contents of a report. Limits of the knobs are `recorder::bounds`, no second copy. Pictures: test `diagnostics_gallery` with FASTICREATOR_GALLERY.
- `BlackBox::is_recording_deeply` -> `UiState::is_recording_deeply` -> sign "Deep recording" in the status bar.
- On lavapipe video files are not decoded (`ERROR_INVALID_EXTERNAL_HANDLE`): use stills, shapes or raw video.
