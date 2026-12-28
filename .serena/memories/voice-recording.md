# Voice recording (2026-12)

Human-readable: `docs/editing.md` (Запись голоса), `docs/media-engine.md` (Запись голоса).

## Flow
`R` / mic button -> `EditorApp::toggle_voice_recording` (`src/app/voice_actions.rs`) -> microphone opens at once -> 3-2-1 by egui time -> `VoiceStep::Go` starts playback at 1x -> any transport action, `R`, Space or Escape finishes -> `EditorCommand::AddVoiceTake` (one undo step). Escape/`R` during the countdown cancels: `Recorder::abandon` returns at once and the recording thread removes the file.

## Owners
- `media-engine/src/recording`: `Recorder` (own thread, WAV f32 mono, never overwrites, header refreshed every second), `RecordingPhase`, `Take`.
- `crates/engine/src/recorder.rs`: `VoiceInput`/`VoiceRun` traits, `SystemMicrophone`, `fake::FakeMicrophone`.
- `src/app/voice_recording`: `VoiceRecording` state machine, `placement.rs` (pure math), `folder.rs` (names, `is_take` = parent folder is "Voice recordings").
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
- Files are never deleted after a take is placed.
- Tests must set `app.data_folder` to a temp folder; `EditorApp::for_tests` has none, so nothing is written to the user's home.

- The start of a take is the EARLIEST estimate over the first second of card callbacks (`Gauge::refine_start`): a callback can only be late.

## Checks
`src/app/voice_recording/tests.rs`, `crates/document/src/model/project/voice_takes_tests.rs`, `media-engine recording`, pictures `voice-countdown`, `voice-recording`. Real sync: `bash docs/voice-loop.sh` (isolated PipeWire, no real microphone; `ATTEMPTS=8` repeats it; measured error < 1 ms).

## Not done
Microphone choice in the UI (the system default is used), prompter, choosing between takes from a list.
