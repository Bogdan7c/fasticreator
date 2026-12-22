# Sound mix (2026-12, stage 1 of 4)

Human-readable: `docs/editing.md` (Громкость и сведение), `docs/media-engine.md` (Сведение звука).

## Owner decisions
- Depths: one "Balance sound" button -> clip -> track -> mixer. The mixer is hidden by default.
- Next stages: 2) LUFS, track types Voice/Music/Effects (guessed, changed by one click), levelling, live ducking (never baked into keyframes), button with -14 LUFS / 1 dB peak margin; 3) voice recording; 4) neural voice cleanup.
- Neural code lives in ONE module shared by sound and video, GPU only, preferably Vulkan, no CPU fallback. Ways of running models are to be discussed with the owner first.
- Old projects must sound the same, except that overload no longer crackles.

## Engine (`crates/media-engine/src`)
- `timeline/sound.rs`: `AudioTrack{id,height,gain,balance}`, `MasterOutput{gain,ceiling}`. Solo/mute are resolved by the document and reach the engine as gain 0; the clips STAY in the timeline so the strip can fade without a click, and a resting silent track reads no files.
- Order: clip -> `audio/strip.rs` (track gain, balance, peaks) -> audio effect layers -> `audio/master.rs` (gain, `limiter.rs`, peaks). Nested montages apply their strips, never the master.
- The limiter reads 5 ms ahead and is bit-exact below the ceiling. `ramp.rs` smooths live gain changes.
- `src/engine/timeline.rs::TimelineBuilder` keeps the `Arc` of an unchanged compound between builds: a new `Arc` restarts its readers and effects.
- `playback/soundtrack.rs`: shuttle sound up to 4x both ways; backward chunks are mixed after a 0.25 s warm-up, so limiter and effects do not step at the joints. `playback/meter_tape.rs`: peaks are recorded with their time and shown when they are HEARD. UI gets `PlayerStatus.levels`.

## Document
- `model/sound_mix.rs`: `Volume` (hundredths of dB, SILENT -60, LOUDEST +12), `Balance`, `TrackMix`. Changed by `TrackState::{Volume,Balance,Solo}` and `ProjectSettings::with_audio`.
- Clip volume is still stored in percent; UI edits dB. `model/project/volume_line.rs` (`VolumeLine::{Level,Keys}`) and `EditorCommand::SetClipVolumeLine` are the way to edit it as a line; math in `editor/volume_edit.rs`.
- `model/volume_scale.rs` is the ONE scale for faders, meters and the clip line.

- Unfolding a compound multiplies channel gains (`TrackMix::through`); volume beyond +12 dB is reported as `LostOnUnfold::Loudness`.
- Only audio tracks take a mix from a file.

## UI
- Clip contents are painted in `visible::full_range` (whole length), the chip itself in the clamped `visual_range`.
- Order on a clip: line sections, fade handles, volume points on top.
- `ui/timeline/volume_line/`: vertical drag of a section = volume, sideways = the clip moves (drag handed over before the clip's `interact`), so the first movement decides. Tests that drag sound clips must grab the title row.
- `widgets/fader.rs` is relative, a click changes nothing. `state/sound_drag.rs::SoundHand` holds the current sound drag.
- `ui/timeline/{track_sound,mixer,track_header}.rs`, `widgets/level_meter.rs`.

## Tests
`audio/mixing_tests.rs`, `src/engine/mix_tests.rs`, `src/project_file/tests/mix.rs`, `src/editor/volume_edit_tests.rs`, `src/app/sound_tests.rs`, `random_edits_tests.rs::sound_step`, pictures `mixer`, `light-mixer`.
