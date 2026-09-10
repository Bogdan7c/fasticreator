# Document model (steps 02–03)

Plan/status: `docs/ui-readiness.md`. Model code: `src/model/`; edit commands: `src/model/project/editing.rs`; command layer: `src/editor/`.

## Modules
- `ids.rs` — `ClipId`, `TrackId`, `MediaId`, `MarkerId` (u64 newtypes, `value()`), `IdAllocator` (single counter, starts at 1, lives inside `Project`, one `*()` method per kind).
- `time.rs` — `Time` (i64 ticks), `TimeRange` (half-open, private fields), `TICKS_PER_SECOND = 35_280_000`, `Time::rounded_division`.
- `rational.rs` — `Rational` (reduced; `whole/new/reciprocal/as_f64/as_label`).
- `settings.rs` — `FrameSize`, `FrameRate`, `AudioSettings`, `ProjectSettings` (all `Copy + PartialEq`; invalid values are rejected at construction).
- `media.rs` — `MediaKind{Video,Audio}`, `MediaSource{id,name,kind,duration,asset_path:Option<String>}` (accessors `id/name/kind/duration/asset_path`, builder `with_asset_path` rejecting empty paths), `MediaLibrary` (unique ids, `sources()`). The asset path is document content; file availability is an environment fact and is never stored (`mem:project-file`).
- `marker.rs` — `Marker { id, at }` (markers are project content; ordering by time is the owner's job) + `MarkerOpError { MarkerNotFound, DuplicateInFrame, NegativeTime }`.
- `clip_style.rs` — `ClipStyle`, `AnimationPreset`; **no `speed` field**.
- `project/mod.rs` — read side: `TrackKind`, `ClipEdge{Start,End}`, `EditOutcome{Changed,Unchanged}`, `TrackState{Visibility(bool),Lock(bool),Muted(bool)}`, `Speed`, `ClipContent{Media|Text}`, `ClipSpec`, `Clip`, `ClipOpError`, `Track`, `Project` (read API only).
- `project/editing.rs` — the only place inside the model that mutates the document.
- `project/tests.rs` — model tests (`use super::*`).

## Module split (step 03)
`src/model/project.rs` became a directory: `mod.rs` (types + read API), `editing.rs` (owner commands), `tests.rs`. Child modules may touch private fields of the parent, so `editing.rs` mutates `Clip.timeline`/`source_start`/`style` directly and `mod.rs` calls `Clip::source_end` (`pub(super)`).

## Time invariants
- Document time is `Time` only; seconds (`as_secs_f64`) are for screen geometry/labels; `f64` enters via `Time::try_from_secs_f64` (non-finite rejected).
- Tick base 35 280 000 = LCM of 24/25/30/48/50/60, 24000/1001, 30000/1001, 44100, 48000, so frame and audio-sample boundaries are exact integers.
- One rounding rule: half a tick away from zero, and a non-zero magnitude never becomes zero; `multiplied_saturating`/`divided_saturating` are the non-panicking derivatives.
- `TimeRange::new` rejects `start<0` and `start>=end`; `TimeRange::assume` is `pub(crate)`.

## Clip invariants
- `Clip` stores `id`, `name`, `content`, `timeline: TimeRange`, `source_start: Time`, `speed: Speed`, `style: ClipStyle`. Source range is **derived** (`Clip::source_range`), never stored.
- `Project::set_clip_speed` keeps the source range and recomputes the timeline duration; `Clip::set_speed` is private now (the owner calls it).
- `Clip::set_geometry(timeline, source_start)` is the single writer for trim/move results.
- Text clips have no media source (`ClipContent::Text`).
- `Project::add_clip` validates: media link exists, source range fits inside `MediaSource::duration`, non-negative source start and timeline start, and the clip's media kind matches the track kind (`TrackKindMismatch`).
- Clips on a track stay sorted by timeline start (`Track::insert_clip`); overlaps are currently allowed (overwrite/ripple policy is step 10/11).

## Owner commands (`project/editing.rs`)
- Construction: `add_media_source`, `add_track`, `add_clip`.
- Edit: `delete_clip`, `split_clip`, `move_clip`, `trim_clip`, `set_clip_speed`, `set_clip_style`, `set_track_state`, `set_settings`.
- Markers: `add_marker`, `move_marker`, `delete_marker`; markers stay sorted by time, two markers inside one project frame are rejected (`DuplicateInFrame`).
- Value setters return `EditOutcome::{Changed,Unchanged}` so a repeated value never creates a change/revision entry; `set_settings` takes `ProjectSettings` (already validated) and returns `EditOutcome`.
- Locked tracks reject every edit with `TrackLocked` — including style/speed edits from the inspector. Stale ids give `ClipNotFound`/`TrackNotFound`/`MarkerNotFound`.
- `ClipOpError` variants: `TrackNotFound`, `ClipNotFound`, `TrackLocked`, `MediaSourceNotFound`, `SourceRangeExceedsMedia`, `NegativeSourceStart`, `SplitPointOutsideClip`, `TrackKindMismatch`, `TrimPointOutsideClip`, `NegativeTimelineStart`.
- `clip_mut` and `Clip::style_mut` were deleted: there is no mutable access to a clip from outside the model.
- Trim semantics: `ClipEdge::Start` moves the source entry by `(at - start) × speed` and keeps the source end; `ClipEdge::End` keeps the source entry and re-checks the source end against the media.
- Markers do not extend `content_duration()`: a marker is a note, not content.

## Read API (`project/mod.rs`)
`Project { settings, media, tracks, markers, ids }`, private fields. Accessors: `settings`, `tracks`, `markers`, `clip(ClipId)`, `clip_count`, `content_duration`, `media_source(MediaId)`. `content_duration()` = max clip end over **all** tracks (empty = `Time::ZERO`).

External assembly (step 06): `project/restore.rs` — `ProjectRestore{settings, sources, tracks, markers}` with `SourceRestore`/`TrackRestore`/`ClipRestore`/`MarkerRestore` and `RestoreError{ZeroId, DuplicateId, SourceRejected(ModelError), ClipRejected(ClipOpError), MarkerRejected(MarkerOpError), IdSpaceExhausted}`. `Project::restore` is the only way a document enters the model from outside: it reuses the editing validators (`validate_clip_content`, `media_kind_of`, `track_accepts_media_kind`, `marker_frame_taken`), sorts clips/markers by time, rejects duplicate ids across all kinds (one allocator namespace) and seeds `IdAllocator::after(max_used)`. `Speed::from_ratio(Rational)` is the exact constructor used by the file reader.

Key tests: `project::tests::{split_halves_source_range, split_at_double_speed_consumes_source_twice, changing_speed_keeps_source_range, inserting_a_clip_keeps_neighbour_identifiers, content_duration_counts_every_track, trim_left_edge_at_double_speed_shifts_source_by_two_seconds, trim_past_source_end_is_rejected, trim_outside_clip_is_rejected, move_clip_keeps_duration_and_order, clip_kind_must_match_track_kind, markers_keep_order_and_reject_same_frame}`.

## Consumers
- `state/mod.rs`: `format_timecode(Time, FrameRate)`, `format_timecode_short(Time)`. `state/timeline.rs` keeps tool/zoom/snap flags only (markers left it).
- `state/player.rs`: `playhead: Time`, `tick`, `set_playhead`, `step_frames` (still `#[allow(dead_code)]` until step 13).
- `ui/timeline.rs`: `show(..., document: &Project, history: HistoryButtons) -> Vec<EditorAction>`; `duration_to_width` is the only place where document time becomes pixels (step 09 replaces it with `TimelineTransform`).
- `ui/inspector.rs`: `show(..., clip: Option<&Clip>, frame) -> Vec<EditorAction>`; edits a local `ClipStyle` clone, emits `SetClipStyle`/`SetClipSpeed` and opens/commits a gesture around slider drags (step 04).
- `ui/preview.rs`, `ui/status_bar.rs`: read-only consumers of the document.
