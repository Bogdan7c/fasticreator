# Neural module (`crates/neural`, December 2026)

Human-readable: `docs/neural.md`. Owner decision: own module on own Vulkan, GPU only, no CPU fallback, one module for sound and video.

- `Network` (weights + pipelines, immutable, shared) vs `Session` (all state between pieces). Constant rows per run (`STEPS`) baked into WGSL; layout is rows x places x channels, channels last, so reshapes are views (`reshape`, `flatten`) over one storage.
- `NetworkBuilder` generates buffer declarations and `NAME_start`; layers `linear`, `conv` (causal in time), `gru`, `add`; custom WGSL through `operation`. Weights f16 in safetensors, linear/GRU inputs must be a multiple of 8.
- `remember(tensor, rows)` keeps the tail of the previous run; must be <= steps.
- `Neural` = one worker thread; `Job::step` submits one short piece (tens of ms), two pieces in flight; order by (`Urgency`, arrival) before every piece. Dropping `Ticket` cancels. Panic or shutdown answers `Stopped`.
- `Shelf` = model manager; `Desk::model::<M>()`; idle 60 s or memory pressure -> evicted, a model in use never (`Model::is_held`). Cancelled jobs are dropped outside the queue lock.
- `voice`: DeepFilterNet3 (MIT/Apache), all signal processing on the GPU too, 48 kHz mono, latency 3 rows cut by `CleanVoice`. Streaming semantics: the net also sees the first two rows (like libDF), the reference in `models/voice/convert.py` does the same.
- Measured on the 780M: -54.6 dB from the original (price of f16 weights), 93x realtime, picture latency unchanged under load.
- Tests: `tests/engine.rs` (priority, cancel, eviction, state, buffer exchange), `tests/voice.rs` (reference; ignored speed measures).

## Speech to text (stage 1 of "captions and editing by text")
- `neural::speech`: Whisper large-v3 (default) / turbo; `Transcribe<D: Dictation>` job, 4 lanes; `next()` is asked whenever a lane is free. `cut`, `quiet_place` find silent places.
- `crates/model-store`: embedded `catalogue.toml` (first model = default), `Store`, resumable `Download` (drop = cancel, `.part` until sha256 matches), typed `StoreError`.
- `media-engine::transcript`: `Transcriber::want(listener, needs, Reach::{Stored,Everything})`; `Stored` only reads texts from disk and reports `SpeechProgress::Missing`; repeating an order after a failure retries. Sections of 120 s, border moved into a pause; JSON per section, key = file fingerprint + model id + `VERSION` (bump when sections or rules change). Text belongs to the FILE, never to the document (history keeps snapshots).
- App: `src/engine/speech/` (traits `SpeechListening`, `SpeechModels`; `SpokenMontage::{needs,lines}`; fakes = `app.fake_speech`, `app.fake_models`), `src/app/transcript.rs` (`TranscriptDesk`: nothing is heard or downloaded before the user asks; after a failure no new orders until asked again), `state/transcript.rs`, UI `ui/left_library/captions.rs`, texts `ui/notices/speech.rs`. Chosen model: `WorkspaceSettings::speech_model`.
- A phrase belongs to the clip that holds its middle. Muted and Music-role tracks are skipped, solo is ignored.
- One `Neural` queue for all networks, created in `app/services.rs`.
- Next stages agreed with the owner: editing by text (music uncut by default, struck-through words); pauses and fillers; Parakeet.
- Tests: `transcript::`, `engine::speech::`, `app::transcript_tests`, pictures `transcript*`, `speech-model-menu`. `media_engine::test_support::tiny_speech_model` puts a tiny model on disk.

## Captions from speech (stage 2)
- `src/captions/` is pure calculation: `cut` (where a caption ends), `timing`, `srt`. `CaptionLength::{Phrases,FewWords}`; no document, no screen.
- Document: `model/project/captions.rs`. A caption = text clip of kind `Subtitle{Automatic}` (`Clip::is_caption`). `PlaceCaptions` replaces all automatic captions as one undo and keeps their look; manual subtitles are never touched. `EditCaptions` spreads a look; `CaptionEdit::Place{sample, style}` spreads only the values that change on `sample`, resolved against the document being edited (a preview starts from the base document).
- One look for all: `app/caption_actions.rs::shared_by_captions` rewrites `EditClipText` (unless `is_about_letters`) and `SetClipStyle` aimed at a caption, unless `CaptionScope::This`. Keyframe commands stay per clip.
- Word times: `model/text/speech.rs::WordTimes`, local to the clip, follow text edits, trims and splits. Engine: `TextContent.word_starts` + `TextLook.spoken`; the picture key includes the spoken word.
- `SpokenMontage::lines`: with known words a cut phrase keeps only the words whose middle is inside the clip.
- Tests: `captions::`, `model::project::captions`, `app::caption_actions::tests` (to the rendered frame and the SRT file), pictures `captions-menu`, `captions-made`.

## Clean voice on a clip
- Model: `VoiceCare{evenness, cleaning}` (`model/sound_care.rs`), file format 10 field `voice_cleaning`; older version is written when unused.
- Engine: `AudioClip.cleaning: Option<VoiceCleaning{voice, strength}>`, `Timeline::voices_to_clean(near)` -> `VoiceNeed`s (compounds included). `media-engine/src/cleaning/`: `shelf.rs` (minute pieces on disk, key = path+size+mtime+channels+`voice::VERSION`; bump VERSION when the network output changes), `sound.rs` (`OpenVoice` = original + clean mixed by strength, original until a piece is ready), `worker.rs` (`VoiceCleaner` background; `clean_now` for export, which fails instead of exporting noise).
- App: `src/engine/voice_cleaning.rs` (trait `VoiceCleaning`, real `GpuVoiceCleaning`, `fake::FakeVoiceCleaning` = `app.fake_voices` in tests), owned by `playback_bridge.rs`: `want()` after every timeline build. `src/app/voice_cleaning.rs` copies progress to `state.voice_cleaning`; UI in `ui/inspector/voice.rs`.
- Loudness analysis and "Balance sound" listen to levelling curves computed from the ORIGINAL file; the balance mixes with the clean pieces that are already on disk.
- Tests: `media-engine cleaning::`, `src/app/clean_voice_tests.rs`, `sound_balance::tests::cleaned_voice_is_evened_and_stays_cleaned`, picture `clean-voice`.
- Mixing by strength needs the original to land on the SAME samples after any seek: `decode/audio_entry.rs` (enter where both sample rates meet, cut the lead) and `decode/frame_grid.rs` (exact frame place in ms containers: MKV/WebM, not Vorbis). Guard test: `decode::audio::tests::a_jump_lands_on_the_same_sound_*`.
