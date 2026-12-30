# Black box: recorder, captures, reports, page (CORE-07)

Owner: `crates/engine/src/black_box` (`BlackBox`). The recorder itself is `crates/recorder`, the journal is `crates/trace`. The table of labels `docs/core/events.md` is checked against the code (`crates/trace/tests/events_table.rs`).

- Labels of the engine outside frames and sound: `crates/engine/src/journal.rs` (timeline.rebuilt, physics.*, tools.*), `crates/neural/src/journal.rs`, `src/state/journal.rs` (interface.*), `media-engine/src/journal/color.rs`. One record per deed, never inside a loop over bodies, particles or pixels.
- `Story::explain` puts instants AND counters among `points`: a cache miss is written as the counter `cache.looked`.
- `Story::chain` (recorder) = links with times, clock error, arrivals. `ARRIVALS` live in `black_box/journey.rs`; `Journey` is the same for the page (30 links at most, the whole chain is the read `diagnostics.chain`).
- Papers of a trouble (`papers.rs`): the project of that very moment comes from `kernel` (`Host::whole_ago`, 10 s of documents per branch, `session/past.rs`). Those documents must leave through `spent`, never be freed under the lock. `whole_ago` goes through `Session::glance`: it is called under the lock of the recorder, so it frees nothing and calls nobody.
- Report (`report.rs`, `evidence.rs`, `inputs.rs`): by default the outline of the project without words (`document::project_file::blank`), facts, seeds, links to inputs, and apart from them fingerprints of three 256 KB pieces (`Sensitivity::Fingerprints`: ticked for the person with a warning, never for programs). Personal pieces are off until the person ticks them; `leave_out_the_personal` for programs. `fasticreator --check-report <folder>`: exit codes 0 whole, 1 damaged, 2 not a report.
- Capture (`captures/`): `Snapper` in media-engine draws copies only when a `SnapOrder` exists; read-out goes through `render::Handout` after the frame is shown. Without an order: no passes, no bytes (test `without_an_order_nothing_is_taken_and_nothing_is_added`).
  - Whose frames: `Whose::OnScreen` (window) or `Whose::Client`. `Captures::attach_window` marks a program with a window; `order()` is for the window, `order_for(FrameClient)` for `project.frame`. A client frame carries `CaptureNote::drawn_for`.
  - `window_shows(Shows, Screen)` is called on every window frame. `Screen::Stands` = pause: one still frame is enough; `SnapOrder::turn` grows to ask for a redraw of a still frame that has no snaps.
  - `PictureSources::change_to(next, Motion)` decides whether frames are redrawn: during playback a change of `snaps` alone keeps the ready frames.
  - Memory: `snaps::SnapRoom` is one room for all unread snaps and the sound tape; a place lives as long as its `TakenRoom`. `CaptureLayout::bytes` and `CapturePixel` (recorder) are the only table of pixel names and sizes.
  - `SoundTape` is a ring of sheets with a lock each; the reader never blocks the sound thread; `HeardSound::stretches` are split at pauses. It is read only on the capturing thread.
- Tests on the process journal: `heard::while_doing` (engine) and `shared_journal` (window) make them take turns, because the level and the thread roles are common.
- Real faults for tests: `media_engine::faults` (feature `test-support`): forgotten pictures, idle opener; `crates/media-engine/tests/engine_faults.rs`.
- Page `src/ui/settings/diagnostics`: `mod.rs` first look and the list, `recording.rs` and `problems.rs` everything behind "Recording settings", `journey.rs` an opened problem, `report.rs` contents of a report. Limits of the knobs are `recorder::bounds`, no second copy. Pictures: test `diagnostics_gallery` with FASTICREATOR_GALLERY.
- `BlackBox::is_recording_deeply` -> `UiState::is_recording_deeply` -> sign "Deep recording" in the status bar.
- On lavapipe video files are not decoded (`ERROR_INVALID_EXTERNAL_HANDLE`): use stills, shapes or raw video.
