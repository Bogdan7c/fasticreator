# Document model (step 02)

Plan/status: `docs/ui-readiness.md`. Model code: `src/model/`.

## Modules
- `ids.rs` — `ClipId`, `TrackId`, `MediaId` (u64 newtypes, `value()`), `IdAllocator` (single counter, starts at 1, lives inside `Project`).
- `time.rs` — `Time` (i64 ticks), `TimeRange` (half-open `[start, end)`, private fields), `TICKS_PER_SECOND = 35_280_000`, `Time::rounded_division`.
- `rational.rs` — `Rational` (reduced; `whole/new/reciprocal/as_f64/as_label`), `greatest_common_divisor`.
- `settings.rs` — `FrameSize`, `FrameRate` (rational fps), `AudioSettings`, `ProjectSettings` (+ `label()`, `aspect_label()`).
- `media.rs` — `MediaKind{Video,Audio}`, `MediaSource{id,name,kind,duration}`, `MediaRegistry` (unique ids).
- `clip_style.rs` — `ClipStyle`, `AnimationPreset` (moved out of `project.rs`; **no `speed` field**).
- `project.rs` — `Speed`, `ClipContent{Media(MediaId)|Text{text}}`, `ClipSpec`, `Clip`, `Track`, `Project`, `ClipOpError`.
- `error.rs` — `ModelError` (constructor/validation causes; no UI text).

## Time invariants
- Document time is `Time` only. Seconds (`as_secs_f64`) are for screen geometry/labels; `f64` enters the model only via `Time::try_from_secs_f64` (non-finite rejected).
- Tick base 35 280 000 = LCM of 24/25/30/48/50/60, 24000/1001, 30000/1001, 44100, 48000, so frame and audio-sample boundaries are exact integers (test `tick_base_is_exact_for_typical_rates`).
- One rounding rule: half a tick away from zero, and a non-zero magnitude never becomes zero; `multiplied_saturating`/`divided_saturating` are the non-panicking derivatives used for derived magnitudes.
- `TimeRange::new` rejects `start<0` and `start>=end`; `TimeRange::assume` is `pub(crate)` for ranges proven valid inside the model.
- `FrameRate::frame_duration()`/`frame_index_at()` do frame math (index = floor(time·fps), computed with i128 against `TICKS_PER_SECOND`).

## Clip invariants
- `Clip` stores: `id`, `name`, `content`, `timeline: TimeRange`, `source_start: Time`, `speed: Speed`, `style`.
- Source range is **derived**, never stored: `source_end = source_start + duration × speed`. `Clip::set_speed` keeps the source range and recomputes the timeline duration — one source of truth for the clip's time mapping.
- `Speed` is a positive exact `Rational` built from a per-mille slider grid (`from_multiplier`, `NORMAL`), so 0.5× = 1/2 and 1.25× = 5/4 display exactly (`label()`).
- Text clips have no media source (`ClipContent::Text`); media clips reference `MediaId`.
- `Project::add_clip` validates: media link exists, source range fits inside `MediaSource::duration`, `source_start >= 0`; failures are distinct `ClipOpError` variants.
- Clips on a track stay sorted by timeline start (`Track::insert_clip`).

## Project invariants
- `Project { settings, media, tracks, ids }`, all fields private; API: `new`, `settings`, `add_media_source`, `add_track`, `tracks`, `add_clip`, `clip`, `clip_mut`, `clip_count`, `content_duration`, `delete_clip(ClipId)`, `split_clip(ClipId, Time) -> ClipId`, `toggle_track_visibility/lock/mute(TrackId)`.
- No stored project duration: `content_duration()` = max clip end over **all** tracks (empty project = `Time::ZERO`). Source duration and the visible timeline range are separate notions; the visible range stays in UI state (step 09).
- `split_clip` rejects cuts on the clip boundary (`SplitPointOutsideClip`), gives the right part a **new** `ClipId`, and continues the right part's source entry via speed.
- Locked tracks reject add/delete/split with `TrackLocked`; stale ids give `ClipNotFound`/`TrackNotFound`.
- Key tests: `model::project::tests::{split_halves_source_range, split_at_double_speed_consumes_source_twice, changing_speed_keeps_source_range, inserting_a_clip_keeps_neighbour_identifiers, content_duration_counts_every_track}`.

## Consumers
- `state/mod.rs`: `format_timecode(Time, FrameRate)`, `format_timecode_short(Time)`.
- `state/player.rs`: `playhead: Time` (default `Time::ZERO`), `tick(f64, Time)`, `set_playhead(Time, Time)`, `step_frames(i32, FrameRate, Time)` (still `#[allow(dead_code)]` until step 13).
- `state/timeline.rs`: `markers: Vec<Time>`, `fit(f32, Time)`; marker dedup uses the project frame duration.
- `state/ui_state.rs`: `selected_clip: Option<ClipId>`.
- `ui/timeline.rs`: commands/selection by ID; `duration_to_width` is the only place where document time becomes pixels (step 09 replaces it with `TimelineTransform`).
- `ui/inspector.rs`: `show(..., clip: Option<&mut Clip>, frame: FrameSize)`; the speed tab writes `clip.set_speed(Speed::from_multiplier(v))` on `Response::changed()`.
- `ui/preview.rs`: `show(..., clip: Option<&Clip>, settings: ProjectSettings, duration: Time)`; aspect from `FrameSize`.
- `ui/status_bar.rs`: `project.settings().label()` + counts from the document.
