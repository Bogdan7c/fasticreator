# Sound, links and hand recording (motion stage 1, step 5)

## Ears `crates/document/src/model/ear/`
- `Ear` = what a motion or a knob listens to (`EarSource`, frequency range, `Hears::Beats|Loudness`, quiet, fade, delay, spread). Knobs in `model/knobs/ear.toml`.
- Sound of a file: `media-engine/analysis/bands.rs` (`SoundBands`, 24 log bands, 100 steps/s). No disk cache: 10 min take ~0.5 s. Document gets it through trait `SoundSpectrum` (`engine/ears.rs`) from the service `sound.hear`.
- Loudness is judged by the USED parts of a file on the track (`project/ears.rs::weigh`), not by the whole file.
- `Project::tie_together()` = `tie_ears` + `tie_leads`. The controller calls it in `settle()` after EVERY document change; background helpers (export, cache) call `engine::ears::hear_for_motions`. Any new way to replace the document must go through `settle`, otherwise motions hear nothing.

## Leads `crates/document/src/model/lead/`, `project/leads.rs` (UI word: Link)
- `Lead{source: Knob{pieces, delay}|Sound(Ear), way: Instead|OnTop, scale: Numbers|Place|Copy}` lives in `ParameterTracks` next to keys, for Position in `ClipKeyframes::place_lead`. Evaluated in `keyframe::settled`.
- `TiedKnob` holds stripped copies of the source clips (`Clip::only`): equality ignores ties, `leads_like`/`is_led_like` compares them (playback plan equivalence).
- Graph: `property::Links` over (clip, parameter); Position = X + Y nodes. Circles refused by `can_lead`, a circle made by paste is baked.
- Lost leader, folding apart, separating axes -> `bake_lead` turns the movement into keys. Split adds a piece (`share_leading`), copies follow copies (`move_leads`).
- Editing a led knob: shown value -> own value through `Clip::own_for_shown` (`None` = the leader decides). Every new place that writes a knob must use it.
- `Clip::leading_knobs/takes_lead` offer only knobs a person sees on that kind of clip.

## Recording `src/app/record_desk.rs`, `project/recording.rs`
- `RecordingDesk` (state) is armed per clip; `Hand::{Away, Holding(clip before), Leading(Take)}` in the app. The take starts with the first knob change inside a gesture, samples what is SEEN every frame; on release the gesture is cancelled and one `RecordClipKnobs` command is applied.
- `keyframe/recorded.rs`: samples -> few keys (greedy fit). Used by baking (`Rest::Dropped`) and takes (`Rest::Kept`: keys outside the take stay).
- Settings `recording` in `workspace.toml`.

## UI
`inspector/{ear_rows,lead,record}.rs`: chain over the diamond when the leader decides, before the label otherwise. File: `project_file/leads.rs`, format 28.

## Tests
`ear/tests.rs`, `project/{ears,leads,recording}_tests.rs`, `app/{follow_sound,lead,record}_tests.rs`, `project_file/tests/leads.rs`, random edits.
