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
- App: `crates/engine/src/speech/` (trait `SpeechListening`; models on disk: `crates/engine/src/models.rs::ModelLibrary`, shared with tracking; `SpokenMontage::{needs,text}`; fakes = `app.fake_speech`, `app.fake_models`), `src/app/transcript.rs` (`TranscriptDesk`: nothing is heard or downloaded before the user asks; after a failure no new orders until asked again), `state/transcript.rs`, UI `ui/left_library/captions.rs`, texts `ui/notices/speech.rs`. Chosen model: `WorkspaceSettings::speech_model`.
- Muted and Music-role tracks are skipped, solo is ignored.
- One `Neural` queue for all networks, created in `app/services.rs`.
- Parakeet was considered and dropped by the owner (23.12.2026): speech is finished with Whisper only.
- Tests: `transcript::`, `engine::speech::`, `app::transcript_tests`, pictures `transcript*`, `speech-model-menu`. `media_engine::test_support::tiny_speech_model` puts a tiny model on disk.

## Captions from speech (stage 2)
- `src/captions/` is pure calculation: `cut` (where a caption ends), `timing`, `srt`. `CaptionLength::{Phrases,FewWords}`; no document, no screen.
- Document: `model/project/captions.rs`. A caption = text clip of kind `Subtitle{Automatic}` (`Clip::is_caption`). `PlaceCaptions` replaces all automatic captions as one undo and keeps their look; manual subtitles are never touched. `EditCaptions` spreads a look; `CaptionEdit::Place{sample, style}` spreads only the values that change on `sample`, resolved against the document being edited (a preview starts from the base document).
- One look for all: `app/caption_actions.rs::shared_by_captions` rewrites `EditClipText` (unless `is_about_letters`) and `SetClipStyle` aimed at a caption, unless `CaptionScope::This`. Keyframe commands stay per clip.
- Word times: `model/text/speech.rs::WordTimes`, local to the clip, follow text edits, trims and splits. Engine: `TextContent.word_starts` + `TextLook.spoken`; the picture key includes the spoken word.
- Tests: `captions::`, `model::project::captions`, `app::caption_actions::tests` (to the rendered frame and the SRT file), pictures `captions-menu`, `captions-made`.

## Clean voice on a clip
- Model: `VoiceCare{evenness, cleaning}` (`model/sound_care.rs`), file format 10 field `voice_cleaning`; older version is written when unused.
- Engine: `AudioClip.cleaning: Option<VoiceCleaning{voice, strength}>`, `Timeline::voices_to_clean(near)` -> `VoiceNeed`s (compounds included). `media-engine/src/cleaning/`: `shelf.rs` (minute pieces on disk, key = path+size+mtime+channels+`voice::VERSION`; bump VERSION when the network output changes), `sound.rs` (`OpenVoice` = original + clean mixed by strength, original until a piece is ready), `worker.rs` (`VoiceCleaner` background; `clean_now` for export, which fails instead of exporting noise).
- App: `crates/engine/src/voice_cleaning.rs` (trait `VoiceCleaning`, real `GpuVoiceCleaning`, `fake::FakeVoiceCleaning` = `app.fake_voices` in tests), owned by `playback_bridge.rs`: `want()` after every timeline build. `src/app/voice_cleaning.rs` copies progress to `state.voice_cleaning`; UI in `ui/inspector/voice.rs`.
- Loudness analysis and "Balance sound" listen to levelling curves computed from the ORIGINAL file; the balance mixes with the clean pieces that are already on disk.
- Tests: `media-engine cleaning::`, `src/app/clean_voice_tests.rs`, `sound_balance::tests::cleaned_voice_is_evened_and_stays_cleaned`, picture `clean-voice`.
- Mixing by strength needs the original to land on the SAME samples after any seek: `decode/audio_entry.rs` (enter where both sample rates meet, cut the lead) and `decode/frame_grid.rs` (exact frame place in ms containers: MKV/WebM, not Vorbis). Guard test: `decode::audio::tests::a_jump_lands_on_the_same_sound_*`.

## Editing by text (stage 3)
- Cut words are NOT stored: `Clip::cut_before(next)` derives what is missing between two adjacent pieces of one material (0 = plain split, `None` = different clips, reverse, changing speed). So blade cuts are crossed out and restorable too.
- `SpokenMontage::lines` works on runs of such pieces: one phrase = one line; a word belongs to the piece holding its middle, a cut word stands on the seam with `CutPlace{before, from, to}`. `TranscriptLine::heard()` drops cut words; captions use only it. Cut words inside a compound are visible only inside it.
- Document: `model/project/speech_edit.rs` (`restore_cuts`, rejoin without a seam; a linked pair returns only whole), `remove_range(range, gap, spared)` leaves `spared` tracks alone unless they are linked outside, automatic captions lose only the cut words. `speech_fix.rs` + `model/speech_fixes.rs`: corrections belong to a time range of the FILE (survive another model and editing), stored in the project (format 12) and applied in `corrected()`; captions follow in the same undo.
- Selection: `state/speech_selection.rs` (pure: `cut_range` keeps the longer pause, silence over 1 s is a scene and stays; `cut_places`; `correctable`). A word is known by file place + montage place. App: `app/speech_actions.rs`. Delete belongs to words when they were chosen last and the Captions tab is open (`LastChoice::Words`). `WorkspaceSettings::keep_music`.
- UI: `ui/left_library/captions/{lines,correcting,selected}.rs`. While searching, a selection never leaves its phrase (neighbours are hidden).
- Tests: `app::speech_edit_tests` (mouse and keys), `state::speech_selection`, `model::project::speech_*`, random montages `random_speech_tests.rs`, pictures `speech-cut`, `speech-correction`.

## Pauses and hesitations (stage 4)
- Neither network writes "uh": a hesitation = voiced sound between words without letters. `neural::timing::hum` (tuned on AMI + Russian samples; held-out AMI 21 of 25, 6 false) -> `Found{phrases, hums}` -> `Spoken::hums: Option` (`None` = heard by an older version; `is_studied` makes the worker rerun only the word network, `VERSION` unchanged).
- `SpokenMontage::text` -> `SpokenText{lines, seams}`. `TranscriptLine::run: RunId` = one continuous run of the material; a pause exists only between words of one run. `seams` = every place with missing material.
- Pure: `state/speech_gaps.rs` (`FoundGaps::find`: open gaps + silent cuts; `GapKey` = file place of the word before + number, survives edits). Offered only when the stage is `Done`. A shortened pause must never be offered again (test).
- Document: `EditorCommand::RemoveRanges` / `Project::remove_ranges` (ordered, disjoint, given in places before the edit, applied from the end) = one undo.
- Listening: `app/shortened.rs::ShortenedMontage` (document copy + place mapping), held by `PlaybackBridge::trial`. A trial always plays; stopping it, any transport command, the end, or a new document revision returns the document at the heard place. Everything outside the bridge sees DOCUMENT places; `montage()` is `None` during a trial, so the transcript does not move.
- App: `app/speech_gaps.rs` (`GapDesk`), rules in `WorkspaceSettings::gaps` (ms). UI: `captions/{gaps,dressing,music}.rs`; `Dressed` maps drawn letters to phrase bytes, because marks are drawn inside the text.
- Tests: `app::speech_gaps`, `state::speech_gaps`, `app::shortened`, `timing::hum`, pictures `speech-pauses`, `light-speech-pauses`.

## Following an object (EdgeTAM, `neural::follow`)
- Picture layers: `picture.rs` (`picture_conv`, `double` = x2 upscale + add, `weigh_channels` = squeeze-excite, `add_table`, `take`), `attention.rs` (`attend` any head width / open keys rule, `attend_near`, `turn` = rotary), `kernel.rs` (weights as f32: fold batch norm, join parallel branches, compose 1x1 layers). A picture = one step, places are pixels; pictures need steps == 1.
- `Follower::watch(computation, portion, picture, prompt)`; networks image -> recall (skipped on `Prompt::Box`) -> decide -> remember; memory bank lives in `Follower` buffers. Outputs: `shape()` 256x256 logits, `verdict()`, `silhouette()` (bits; a 17th bit marks non-numbers). Outside code uses `Lookout` (texture in, `Look` out, one job per frame).
- Weights: HF `yonigozlan/EdgeTAM-hf` @ c266ce53b3fc00f0f495b583f6a116c4e57f53bb, model.safetensors, sha256 8858f8e4757b0b96dab8763f296ecffd845efbbbf698f64163cfa20a63d5fff4, equal to Meta's edgetam.pt.
- Accuracy limit is f16 weights (Meta's own program with f16 weights deviates more). 140 ms per frame on the 780M; attention groups of 8 queries are fastest (16 and 32 are slower).
- Tests: `follow::tests` (tiny random model in `models/follow/reference.safetensors`), ignored real-model test via env vars.
- `follow/pick.rs::StudiedPicture`: one frame studied once, then `ask(hint)` runs only the last network: three readings of a lone point, one answer to a box or several clues; `question.rs` holds the prompts and plays the clues round by round, feeding the previous mask back (`prompt_encoder.mask_embed`, checked against the original program).

## Relief of a frame (`neural::relief`, two networks with one answer)
- `model.rs::Design::{Depth, Relief}` is recognised by the weights file in the folder (`model.safetensors` / `model.pt`). Default: Depth Anything 3 Base (Apache-2.0, catalogue `da3-base`), opt-in: MoGe-2 (`moge-2-vits-normal`, non-commercial). Owner's rule: never remove or block a non-commercial choice, warn next to it; catalogue field `terms` (`any-use` / `non-commercial`), text `notices::model_terms`, setting `[tracking].surfaces`, UI `ui/settings/models.rs`.
- `relief/eye.rs` = DINOv2 layers shared by both; the class/camera mark stands LAST. DA3 (`relief/depth/`): from layer 4 q/k are normed per head and turned (`attention::Turning`, slowest 100); rows of q/k weights are reordered so that turned pairs stand together, no shader change. Odd layers see all pictures = same place for every tile. Tilt comes from depth: 1/z is linear over a plane (`shaders/depth_answer.wgsl`). Reference `models/depth/reference.py`, real run: env `FASTICREATOR_DEPTH`, `FASTICREATOR_DEPTH_ANSWER`. 0.25 s per frame, 62/83 dB. More than about 1300 tiles exceed the group limit of one dispatch.
- `layout.rs`: `enlarge` (align_corners), `add_axes` (separable place table), `beside` (channel concat). `Lens::packed` = side of the square packed into one input point (1, 2, 4); `Kernel::spread` = transposed convolution without overlap.
- Comparison numbers on laser planes: `docs/tracking.md`.

### MoGe-2 ViT-S
- `Surveyor::survey(texture)` -> `Relief` (normal, place up to a depth shift, solid or not) on an 8x-tokens grid. Network is built per frame shape (`Tiles`); the last levels are folded into one convolution (`Kernel::after_doubling`). 65 portions, about 2 s on the 780M, 67+ dB from the original.
- Weights are a PyTorch `.pt`: `checkpoint.rs` parses it without executing anything. Licence CC BY-NC-SA 4.0. Catalogue section `[[surfaces]]`; `app/tracking_network.rs` downloads both models as one.

## Soft edge (ViTMatte-S, `neural::matte`)
- `MatteModel`: 512x512 piece + hint (0 / 0.5 / 1) -> share of the object, first of four numbers per point. Sizes come from the weights (`rel_pos` lengths). HF file is used as is: `hustvl/vitmatte-small-composition-1k` @ 6a58ad7646403c1df626fbd746900aec7361ea1d, model.safetensors, sha256 bda9289db1bb6762d978b42d1c62ae3f34daf7497171a347a1d09657efd788cb. Catalogue section `[[matting]]`; used by `mem:object-masks` through `Retoucher`.
- New layers: `area.rs::attend_area` (windowed attention with relative positions, padding keys = bias), `rise.rs::rise` (bilinear x2 + concat + 3x3 conv without the big picture). `stretch.rs` = position table resize, shared with `relief`.
- `rise` walks place-first per output (weights bigger than the cache); the same order in `picture_conv` is 4x SLOWER for MoGe-2. Measure before reordering loops.
- 112 ms per piece on the 780M. Plan and trial numbers: `docs/masks.md`.
