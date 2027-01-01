# Voice recording (2026-12)

Human-readable: `docs/editing.md` (Запись голоса), `docs/media-engine.md` (Запись голоса).

## Flow
`R` / mic button -> `EditorApp::toggle_voice_recording` (`src/app/voice_actions.rs`) -> microphone opens at once -> 3-2-1 by egui time -> `VoiceStep::Go` starts playback at 1x -> any transport action, `R`, Space or Escape finishes -> `EditorCommand::AddVoiceTake` (one undo step). Escape/`R` during the countdown cancels: `Recorder::abandon(&self)` returns at once and the recording thread removes the file, a finished one too. A cancelled voice leaves by the same road as a stopped one (`EditorApp::let_voice_go` -> `leaving_voices`) until the device lets go.

## For programs (2026-12-31)
`voice.record`, `voice.stop`, reading `voice.recording`: wishes about the window (`mem:window-door`), not a kernel job: the microphone belongs to an open window with a countdown and a line saying who turned it on. `StartedBy::{Person, Program { connector, allowed: Warrant }}` is kept in `VoiceRecording`; a program ends only its own. The warrant comes from the accepted action (`kernel::Asked::permit` -> window `Asker::permit` -> `Host::warrant_on`); `Host::lapse_of` is asked by the microphone thread itself every few milliseconds (`media_engine::recording::Cutoff`, built by `StartedBy::cutoff`), so a lost or expired right closes the microphone even when a minimised window gets no frames; the window only shows it (every frame) and checks again before placing the take. The words stay in the recordings folder and are not placed. `voice.record` needs `Right::Microphone` and `EditDirectly`, `voice.stop` nothing, `voice.recording` `ReadProject`. `EditorApp::voice_end` = how the last one ended (`VoiceRecordingEnd`), forgotten with the project; `tell_voice` puts the state on the desk every frame, it is never news.

The microphone of a program opens only after a frame PROVED that the person could see who asks (2027-01-01). `voice.record` -> `EditorApp::announce_recording` (checks, sign, `AskedVoice`, microphone still off) -> the shell follows the first accepted frame with that sign (`app::seen_sign::SightWatch`) -> the system gives the window its next frame and the present queue no longer holds that one -> `sign_is_seen` -> `follow_asked_voice` checks everything again and opens the microphone. Wayland answers a frame (`wl_surface.frame`) only for a shown window; nothing is guessed from focus or state. The deadline is `voice.seen_within_seconds` (2 s), kept by the asking thread (`Errands::ask_window_in_sight`), so `window.hidden` comes even from a window without frames; `Reply::begin` decides once who was first. The person's own recording waits for nothing. Tests have no screen: `window_desk::StandScreen` answers for it with the same `SightWatch`, `is_dark` = drawn but never shown.

## Owners
- `media-engine/src/recording` (one rule: what was said is never lost, or it is known how much): `feed.rs` (card callback, gaps with exact place) -> `intake.rs` (microphone thread, light, wave) -> `stock.rs` (what waits for the disk; silence for what did not fit) -> `writer.rs` (disk thread) -> `draft.rs` (append only; header promises only what the drive confirmed) -> `shelf.rs` (names, final place, rescue from the open handle). `unfinished.rs`: find and restore what a dead program left. `Take { parts, lost, interrupted }`; several parts only after a disk refusal, neighbours overlap by up to 1 s. Limits come from the caller: `RecordingRules { stock, confirm_every }`.
- `crates/free-place`: `FileIdentity` (which file is this, whatever its name); `document::file_identity` re-exports it.
- `crates/engine/src/recorder.rs`: `VoiceInput`/`VoiceRun`/`VoiceOrder`, `SystemMicrophone`, `fake::FakeMicrophone` (`holds_on`, `lost`). `recorder/folder.rs`: `folders_for` (usual beside the project, rescued in program data), `is_take`.
- `src/app/voice_recording`: `VoiceRecording` state machine, `placement.rs` (pure math, `places` for all parts). `src/app/voice_takes.rs` places what is ready at the seat recorded at the START (`VoiceStart`), or keeps it aside; `EditorApp::leaving_voices` = finished ones whose file the disk still holds, placed later.
- `src/preferences/voice.rs::VoiceSettings` (`voice.countdown_seconds` owner only, `stock_seconds`, `confirm_seconds`, `seen_within_seconds`).
- `src/session/services/media/unfinished.rs`: `voice.find_unfinished`, `voice.restore`, `voice.discard` (system trash through `Media::bin`, `src/desktop.rs::move_to_trash`); they see the open project (`About::BesideOpen`) and never offer, rename or remove a file it holds. The window asks with `src/app/unfinished_voices.rs`: at start, for a project in another folder, and right after a take failed with `VoiceRun::left()`.
- `UiState.voice` (`VoiceView`) and `UiState.microphone_is_open` are all the panels see. The light has one source: `VoiceRun::is_microphone_open`.
- `crates/document/src/model/project/voice_takes.rs`: `place_for_voice` (track holding ONLY takes -> empty track -> new; never locked, muted or holding other sound), `insert_voice_take` (older takes are split and disabled under the new one, never deleted). The new clip is `done.change().placed_clips()`, never `created()`: cut pieces of older takes are created too.

## Invariants
- Position of the file on the montage = heard position + (captured_at - measured_at). The anchor is taken only during the first second of playback, then frozen. Before playback is heard it falls back to the end of the countdown.
- A pause means "stop recording" only after the montage has been heard (`has_played`), otherwise the engine is still starting.
- After playback has ended the recording stops depending on it (`outlive_montage`): the engine turns `Ended` into `Paused` on any edit.
- Undo/redo are refused while recording. Close, New/Open, sequence change and export call `keep_voice_take_now` first (waits until `LastWork::voice_is_kept_until`, the common deadline of the goodbye, then lets it go to `leaving_voices`). The system ending the window does not cancel a countdown: `keep_voice_at_the_end`. Any other modal window finishes the recording on the next frame, because it takes the keys and covers the button.
- Dropping a `Recorder` waits for nothing: the microphone closes, the file is written to the end by its thread. If the process dies first, the next start finds the file.
- While somebody speaks, the checked range (`originals.rs`) neither stops nor repeats the playback.
- A take joins solo when something is soloed. Takes on locked tracks and inside compounds are not disabled; `keeps_voice_takes_sounding` makes the notice mention them.
- `has_stuttered`: playback left the frozen anchor by more than 60 ms; the user is told, the take is not split.
- A file with sound is removed only when the person cancelled, and only if the name still leads to that very file. Everything else ends as a clip, a file in the usual or the rescued folder (`notices::voice_kept_aside` says where) or an unfinished file.
- A file under a working name is either being written or has found no place yet. Sound that lies whole in permanent files never stays under it: `Written::settle` removes spare reels, `Shelf::settle` compares the copy and retires the original (empties it when the folder is read-only). `Recorder::left` names what stayed.
- The first 24 bytes (`wav::mark`) are written when the name is taken; an empty file without them is never deleted. A name whose lock somebody else holds is not used.
- A real microphone is never opened by tests or tools (owner's rule): only `FakeMicrophone` or `docs/voice-loop.sh`.
- Tests must set `app.data_folder` to a temp folder; `EditorApp::for_tests` has none, so nothing is written to the user's home.

- The start of a take is the EARLIEST estimate over the first second of card callbacks (`Gauge::refine_start`): a callback can only be late.

## Checks
`src/app/voice_recording/tests.rs`, `crates/document/src/model/project/voice_takes_tests.rs`, `src/app/voice_recording/tests/troubles.rs`, `media-engine recording` (`tests/losses.rs`: random troubles against a simple model, `VOICE_SEED=n` repeats one; `tests/killed.rs`: a real killed process), pictures `voice-countdown`, `voice-recording`. Real sync: `bash docs/voice-loop.sh` (isolated PipeWire, no real microphone; `ATTEMPTS=8` repeats it; measured error < 1 ms).

## Not done
Microphone choice in the UI (the system default is used), prompter, choosing between takes from a list.
