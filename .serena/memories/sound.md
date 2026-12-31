# Sound mix (2026-12, stages 1-3 of 4)

Human-readable: `docs/editing.md` (Громкость и сведение), `docs/media-engine.md` (Сведение звука).

## Owner decisions
- Depths: one "Balance sound" button -> clip -> track -> mixer. The mixer is hidden by default.
- Done in stage 2: LUFS, track types, levelling, live ducking (never baked into keyframes), balance button (-14 LUFS / 1 dB peak margin by default, applied only by the button). Done in stage 3: voice recording, see `mem:voice-recording`. Next: 4) neural voice cleanup.
- Neural code lives in ONE module shared by sound and video, GPU only, preferably Vulkan, no CPU fallback. Ways of running models are to be discussed with the owner first.
- Old projects must sound the same, except that overload no longer crackles.

## Engine (`crates/media-engine/src`)
- `timeline/sound.rs`: `AudioTrack{id,height,gain,balance}`, `MasterOutput{gain,ceiling}`. Solo/mute are resolved by the document and reach the engine as gain 0; the clips STAY in the timeline so the strip can fade without a click, and a resting silent track reads no files.
- Order: clip -> track effects (`AudioTrack.effects`, `Stack::read_track`, one `EffectRun` per track id, keeps running over gaps) -> `audio/strip.rs` (track gain, balance, peaks) -> audio effect layers -> `audio/master.rs` (gain, `limiter.rs`, peaks). Nested montages apply their strips, never the master.
- The limiter reads 5 ms ahead and is bit-exact below the ceiling. `ramp.rs` smooths live gain changes; `OpenClip::replaced_style` does the same when a clip's `StyleSource` Arc is swapped mid-play.
- `crates/engine/src/timeline.rs::TimelineBuilder` keeps the `Arc` of an unchanged compound between builds: a new `Arc` restarts its readers and effects.
- `playback/soundtrack.rs`: shuttle sound up to 4x both ways; backward chunks are mixed after a 0.25 s warm-up, so limiter and effects do not step at the joints. `playback/meter_tape.rs`: peaks are recorded with their time and shown when they are HEARD. UI gets `PlayerStatus.levels`.

## Automation (stage 2)
- `media-engine/src/analysis/loudness.rs`: `LoudnessProfile` (20 steps/s) -> `loudness`, `sounds_like_speech` (share of quiet places > 8%: speech ~0.23, music 0.03-0.05), `phrases`, `levelling`. Files are heard in STEREO: FFmpeg stereo->mono keeps power and would be 3 dB off.
- Check the guess on real files: `FASTICREATOR_LISTEN=a:b cargo test -p media-engine --lib what_is_heard -- --ignored --nocapture`.
- `crates/engine/src/automation`: `SoundAutomation::of(plan, &Hearing)` -> `role(track)`, `ducking(track)`, `levelling(clip)`. Levelled voice = `VOICE_LUFS` (-18). Player, export helper (`listen_to`) and timeline waveforms use the same curves.
- `src/app/sound_keeper.rs` owns the current automation and names the sounds the window needs (`Attention::seeks_sounds`: waves on screen, files without loudness, a motion being tried); the list is rebuilt only when the screen changes. Files and instruments are heard by the service `sound.hear` (`mem:works`); `Hearing` (loudness and waves) is shared through `tools.heard`.
- `crates/engine/src/sound_balance`: `balance(montage, target LUFS, &mut Hearing, &Watch)`, a blocking calculation without a thread of its own (even voices, place tracks alone, fit master with verification). Idempotent; an empty command list = nothing to change. Root montage only. The draft drops solo; unreadable files are skipped. The service is `sound.balance` (`mem:works`): lands as one edit even while a compound is open, waits only for the hand. `app/balance_actions.rs` orders it, orders again when it is outdated, stops it on undo (redo must survive).

## Document
- `model/project/track_effects.rs`: `Track.effects`, `TrackEffectChange`, `EditorCommand::ChangeTrackEffects`. Audio tracks and sound effects only, no keyframes, allowed on locked tracks (like the volume). Fold moves them inside, unfold puts them back; file format 9.
- Role chosen on the outer track survives unfolding when the inner one is only guessed (`TrackMix::through`).
- `model/sound_care.rs`: `SoundRole`, `RoleChoice`, `Ducking`, `VoiceCare`, `LoudnessTarget`. `AudioSettings.ceiling` (<= 0 dB). Any of them switches the file to format 9; otherwise the older version is written.
- `model/sound_mix.rs`: `Volume` (hundredths of dB, SILENT -60, LOUDEST +12), `Balance`, `TrackMix`. Changed by `TrackState::{Volume,Balance,Solo}` and `ProjectSettings::with_audio`.
- Clip volume is still stored in percent; UI edits dB. `model/project/volume_line.rs` (`VolumeLine::{Level,Keys}`) and `EditorCommand::SetClipVolumeLine` are the way to edit it as a line; math in `editor/volume_edit.rs`.
- `model/volume_scale.rs` is the ONE scale for faders, meters and the clip line.

- Unfolding a compound multiplies channel gains (`TrackMix::through`); volume beyond +12 dB is reported as `LostOnUnfold::Loudness`.
- Only audio tracks take a mix from a file.

## Voice cleanup (stage 4)
Done on clips, see `mem:neural`.

## UI
- Clip contents are painted in `visible::full_range` (whole length), the chip itself in the clamped `visual_range`.
- Order on a clip: line sections, fade handles, volume points on top.
- `ui/timeline/volume_line/`: vertical drag of a section = volume, sideways = the clip moves (drag handed over before the clip's `interact`), so the first movement decides. Tests that drag sound clips must grab the title row.
- `widgets/fader.rs` is relative, a click changes nothing. `state/sound_drag.rs::SoundHand` holds the current sound drag.
- `ui/timeline/track_effects.rs`: "Track effects" part of the role menu. A gesture started inside a popup owns Escape (`EditorApp::follow_gesture_input`).
- `ui/timeline/{track_role,balance_button}.rs`: role menu (header and mixer) and the balance menu.
- `ui/timeline/{track_sound,mixer,track_header}.rs`, `widgets/level_meter.rs`.

## Tests
`audio/mixing_tests.rs`, `crates/engine/src/mix_tests.rs`, `crates/document/src/project_file/tests/mix.rs`, `crates/document/src/editor/volume_edit_tests.rs`, `src/app/sound_tests.rs`, `random_edits_tests.rs::sound_step`, `crates/engine/src/automation/tests.rs`, `src/app/sound_balance/tests.rs`, pictures `mixer`, `light-mixer`, `track-role-menu`. The mock media service treats a file with `voice` in its name as a speaker.

## Joins and gain
- `engine/timeline.rs::Seams`: a 4 ms fade on both sides of a join where material was cut out. A plain split gets none and stays sample-exact (`engine/seam_tests.rs`).
- Clip gain is measured every `GAIN_STEP` = 64 samples and goes in a straight line between the measurements: steps on a short fade were audible as clicks.

## Sound card and edges (27.12.2026)
- `AudioMixer::start_over` = new start or jump: forgets heard/arrived marks, tails, read-ahead, limiter and effect state; files stay open. Without it a deleted clip rings again after a restart.
- `playback/sound/{dial,pulse}.rs`: the card callback takes no locks and does not allocate (test reads the source of the four callback files against an allow-list). ~1 s without callbacks or a cpal error -> device reopened, picture goes on by the system clock. `Player::card_report()`, `Player::set_soft_edge` (limits in `SoftEdge`; not yet a user setting).
- Tests: `restart_tests`, `lock_free`, `restart`, `audio/golden.rs` (bit-exact golden mixes).

## Sound graph (27.12.2026, not yet in the document or window)
- `crates/sound`: node folders (`node.toml` + `node.wgsl`), graph check, time, strikes and curves, shader texts, CPU reference. No GPU, no FFmpeg. `crates/media-engine/src/audio/on_card`: `SoundWorkshop::prepare -> TrackGraph -> AudioEffect::Graph`, runs on `Lane::Sound`, last shader writes `HostOutput`.
- One waiting `Allowance` for the whole mix (waits + reference time), refilled by played sound. `Starting` is decided by the player (`begin_playing`), not by the graph.
- Late block -> CPU reference with a 5 ms seam, else `LatePolicy`. The card "has returned" only when its block was heard (`returning_since` in `card.rs`): resetting earlier loops forever.
- A graph never submits by itself: it loads a `gpu::Draft` into `on_card/convoy.rs` (one `Convoy` per mix), and the mixer sends one departure per piece. One early departure at a time, at most `MOST_UNDERWAY` in flight. The convoy asks `Gpu::has_room(Lane::Sound)`: amdgpu blocks inside vkQueueSubmit once 32 jobs are in flight.
- `audio/gathering.rs` feeds all graphs before the clips are mixed; whoever adds work there must enter the clip in the journal (`CurrentWork::enter_clip`).
- Tests that occupy the card on purpose own it alone (`tests/toil.rs`, `punctual_card()`); lavapipe does not show either bug, so run `audio::on_card` on the Radeon.

## Sound graph: notes, instruments, effects (28.12.2026)
- `crates/sound`: `Note{id: NoteId{note, place}, from, to, pitch, strength, expressions}`, `Score::plus_notes / with_beats / with_strikes`; built-in nodes in `crates/sound/nodes/*` (pad, bass, bell, drum, impact, wind; filter, reverb, echo, chorus, saturate, stereo, duck), each with a processor reference in `reference/kernels`. Node ranges live in `node.toml`; user text in `docs/media-engine.md`.
- Live start with a long warm-up: a walk with a short warm-up (or the reference) sounds at once, the exact walk catches up in slices (`warm_up_slice`) and takes over smoothly; snapshots (`snapshots.rs`) make jumps back exact at once. Events `sound.graph.rough / exact / chase_given_up`.
- Measure: `cargo run --release -p engine --example sound_proof` (`crates/engine/examples/sound_proof`, the only sound measuring tool; `--help`, `--project <file>`, old price tables under `--tables`). It plays a project through the real `Player` on the stand card (a real one only with `--real-card`, never above -40 dB; video beside only by the export helper process, `--with-export`). Every row says measured / derived / unknown, its limit and why. Its own tests: `cargo test -p engine --example sound_proof`. Its scenes hold an mp4: VAAPI opens the real `/dev/dri` even under lavapipe, so hide the node with `bwrap` (`docs/core/checks.md`) when the card must stay untouched.
- Between the mixer and the card sound moves only through `playback/sound/stock.rs` (`Stock`, `MixedBlock`) and `intake.rs` (`Intake`), which count every haul (`CardReport::hauled`, two per sample); `tests/hauling.rs` fails when somebody moves it past the count. `intake.rs` runs inside the card callback: it is in the lists of `lock_free` and `guard`.
- The spectrum and envelope of `sound.measure` stay on the processor on purpose (owner side of rule 5 of GPU-first): the mixer is there. Reason and price in `docs/media-engine.md`.
- Tests that fake a busy card use `on_card/tests/toil.rs`: one submission never exceeds 400 ms, longer ones are split. A single 4 s job made amdgpu reset the compute queue.
- Design of instruments, patterns and notes in the project and the groundwork for a full studio: `docs/core/instruments.md`.

