# Voice recording (2026-12)

Human-readable: `docs/editing.md` (Запись голоса), `docs/media-engine.md` (Запись голоса).

## Flow
`R` / mic button -> `EditorApp::toggle_voice_recording` (`src/app/voice_actions.rs`) -> microphone opens at once -> 3-2-1 by egui time -> `VoiceStep::Go` starts playback at 1x -> any transport action, `R`, Space or Escape finishes -> `EditorCommand::AddVoiceTake` (one undo step). Escape/`R` during the countdown cancels: `Recorder::abandon` returns at once and the recording thread removes the file, a finished one too.

## For programs (2026-12-31)
`voice.record`, `voice.stop`, reading `voice.recording`: wishes about the window (`mem:window-door`), not a kernel job: the microphone belongs to an open window with a countdown and a line saying who turned it on. `StartedBy::{Person, Program { connector, allowed: Warrant }}` is kept in `VoiceRecording`; a program ends only its own. The warrant comes from the accepted action (`kernel::Asked::permit` -> window `Asker::permit` -> `Host::warrant_on`); `Host::lapse_of` is asked every frame and before placing the take: a lost or expired right stops the microphone, the words stay in the recordings folder and are not placed. `voice.record` needs `Right::Microphone` and `EditDirectly`, `voice.stop` nothing, `voice.recording` `ReadProject`. `EditorApp::voice_end` = how the last one ended (`VoiceRecordingEnd`), forgotten with the project; `tell_voice` puts the state on the desk every frame, it is never news.

## Owners
- `media-engine/src/recording`: `Recorder` (own thread, WAV f32 mono, never overwrites, header refreshed every second), `RecordingPhase`, `Take`.
- `crates/engine/src/recorder.rs`: `VoiceInput`/`VoiceRun` traits, `SystemMicrophone`, `fake::FakeMicrophone`. `VoiceInput::start(folder)`: the folder is made and the file named by the recording thread (`recorder/folder.rs`: `folder_for`, `is_take`), never under a frame.
- `src/app/voice_recording`: `VoiceRecording` state machine, `placement.rs` (pure math).
- `src/state/voice.rs::VoiceView` in `UiState.voice` is all the panels see: `ui/preview/voice.rs` (button, countdown, badge), `ui/timeline/voice_take.rs` (live strip).
- `crates/document/src/model/project/voice_takes.rs`: `place_for_voice` (track holding ONLY takes -> empty track -> new; never locked, muted or holding other sound), `insert_voice_take` (older takes are split and disabled under the new one, never deleted).

## Invariants
- Position of the file on the montage = heard position + (captured_at - measured_at). The anchor is taken only during the first second of playback, then frozen. Before playback is heard it falls back to the end of the countdown.
- A pause means "stop recording" only after the montage has been heard (`has_played`), otherwise the engine is still starting.
- After playback has ended the recording stops depending on it (`outlive_montage`): the engine turns `Ended` into `Paused` on any edit.
- Undo/redo are refused while recording. Close, New/Open, sequence change and export call `keep_voice_take_now` first (waits up to 10 s for the file). Any other modal window finishes the recording on the next frame, because it takes the keys and covers the button.
- Dropping a `Recorder` never waits for a microphone that is still opening.
- A take joins solo when something is soloed. Takes on locked tracks and inside compounds are not disabled; `keeps_voice_takes_sounding` makes the notice mention them.
- `has_stuttered`: playback left the frozen anchor by more than 60 ms; the user is told, the take is not split.
- What was said is never lost: a file is removed only when the person cancelled during the countdown or stopped before anything was said. Trouble (disk full, unplugged, refused by the document) leaves the file in the folder and says so (`notices::voice_kept_aside`). A dropped window without `leave`/`finish` lets the thread finish the header by itself.
- A real microphone is never opened by tests or tools (owner's rule): only `FakeMicrophone` or `docs/voice-loop.sh`.
- Tests must set `app.data_folder` to a temp folder; `EditorApp::for_tests` has none, so nothing is written to the user's home.

- The start of a take is the EARLIEST estimate over the first second of card callbacks (`Gauge::refine_start`): a callback can only be late.

## Checks
`src/app/voice_recording/tests.rs`, `crates/document/src/model/project/voice_takes_tests.rs`, `media-engine recording`, pictures `voice-countdown`, `voice-recording`. Real sync: `bash docs/voice-loop.sh` (isolated PipeWire, no real microphone; `ATTEMPTS=8` repeats it; measured error < 1 ms).

## Not done
Microphone choice in the UI (the system default is used), prompter, choosing between takes from a list.
