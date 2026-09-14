# Document model (steps 02–03, расширено шагом 11)

Plan/status: `docs/ui-readiness.md`. Model code: `src/model/`; edit commands: `src/model/project/editing.rs`; command layer: `src/editor/`.

## Modules
- `ids.rs` — `ClipId`, `TrackId`, `MediaId`, `MarkerId`, `LinkGroupId` (u64 newtypes, `value()`), `IdAllocator` (single counter, starts at 1, lives inside `Project`, one `*()` method per kind including `group()`), `IdKind{MediaSource,Track,Clip,Marker,LinkGroup}`.
- `time.rs` — `Time` (i64 ticks), `TimeRange` (half-open, private fields), `TICKS_PER_SECOND = 35_280_000`, `Time::rounded_division`.
- `rational.rs` — `Rational` (reduced; `whole/new/reciprocal/as_f64/as_label`).
- `settings.rs` — `FrameSize`, `FrameRate`, `AudioSettings`, `ProjectSettings`.
- `media.rs` — `MediaKind{Video,Audio}`, `MediaSource{id,name,kind,duration,asset_path:Option<String>}`, `MediaLibrary`.
- `marker.rs` — `Marker { id, at, name: Option<String> }` (accessors `id/at/name`, `move_to`, `set_name`), `normalize_marker_name(&str) -> Result<Option<String>, MarkerOpError>` (trim, empty = no name, `MAX_MARKER_NAME_CHARS = 64`), `MarkerOpError { MarkerNotFound, DuplicateInFrame, NegativeTime, NameTooLong }`.
- `clip_style.rs` — `ClipStyle`, `AnimationPreset`; no `speed` field.
- `project/mod.rs` — read side: `TrackKind`, `ClipEdge`, `EditOutcome`, `TrackState`, `Speed`, `ClipContent`, `ClipSpec`, `Clip` (with `link()`), `ClipOpError`, `Track`, `Project`.
- `project/editing.rs` — the only place inside the model that mutates the document (includes `link_clips`, `unlink_clips`, `rename_marker`).
- `project/placement.rs` — placement plans plus the shared plan vocabulary `EditStep::{Move,Trim,Split,Delete}` and `EditPlan::{Steps,Blocked,Refused}`.
- `project/link.rs` — linked-pair plan: `LinkedEdit::{Trim,Split,Delete}`, `Project::linked_partners`, `has_link`, `plan_partner_edits`.
- `project/ripple.rs` — main-track magnet: `RippleEdit::{Move,Trim,Delete}`, `RipplePlan::{NotApplicable,Applied}`, `Project::ripple_plan`.
- `project/restore.rs`, `project/tests.rs`.

## Time invariants
- Document time is `Time` only; `f64` enters via `Time::try_from_secs_f64`; tick base is the LCM of typical frame and audio rates.
- One rounding rule: half a tick away from zero, and a non-zero magnitude never becomes zero.
- `TimeRange::new` rejects `start<0` and `start>=end`; `TimeRange::assume` is `pub(crate)`.

## Clip invariants
- `Clip` stores `id`, `name`, `content`, `timeline`, `source_start`, `speed`, `style`, `link: Option<LinkGroupId>`. Source range is derived.
- Text clips have no media source; clips on a track stay sorted by timeline start.
- `split_clip` builds the right half from a clone of the left one, so the right half inherits the link label automatically.
- Trim semantics: `ClipEdge::Start` moves the source entry by `(at - start) × speed` and keeps the source end; `ClipEdge::End` keeps the source entry and re-checks the source end against the media.

## Link invariants (step 11)
- A link group has at least two members and they always sit on **different** tracks: `link_clips` refuses a single clip (`LinkNeedsTwoClips`) and two clips on one track (`LinkSameTrack`); a locked track refuses the command; the same set linked twice is `Unchanged`.
- Linking clips that already belong to other groups merges them into one fresh group label.
- `unlink_clips` clears only the named clips and returns `Unchanged` when none of them was linked.
- Group labels are allocated from the same counter as every other id, so `Project::restore` claims them too: a label equal to an object id is `DuplicateId { kind: LinkGroup }`, a zero label is `ZeroId { kind: LinkGroup }`, a repeated label inside one group is normal, and two members of one group on one track are `ClipRejected(LinkSameTrack)`.
- A group of one member is allowed (it appears after unlink or after deleting the other half) and behaves like no link at all.

## Magnet invariants (step 11)
- `ripple_plan` answers `NotApplicable` when the edit is not about the main track (or the moving set spans several tracks); otherwise it returns steps or a refusal — never a partial edit.
- The magnet applies to one track: move within that track, trim of the right edge, delete. Left-edge trims are `NotApplicable` (the clip's end does not change).
- The tail is «everything that starts at or after the edit's former end»; it travels by the same delta and is checked against clips that stay put (`EditPlan::Blocked { by }`). The reference point itself comes from the snapshot: trim uses `edge_before`, move uses `entry.start + clip.duration()` (reading the live `clip.end()` lets the point crawl with the preview, so tail clips drop out of the plan and the group hits them as stay-put clips).
- Move, trim and delete all take a **snapshot** (`PlannedClip` list of every clip captured at gesture start; `Project::clip_snapshot()` builds it, `Project::tail_of_snapshot` selects the tail by track and reference point). Nothing in the magnet may read a moving clip's current position: `push_linked_moves` takes the partner's place from the same snapshot, otherwise a live preview would accumulate the shift.
- Trim with the magnet plans the whole edit: the pair of the trimmed clip (`plan_partner_edits`) plus the tail and the tail partners' moves; the edge check for the trimmed clip excludes the tail (`Project::plan_trim(..., also_moving)`), so extending the right edge into the next clip is allowed because that neighbour travels along.

## Owner commands (`project/editing.rs`)
- Construction: `add_media_source`, `add_track`, `add_clip`.
- Edit: `delete_clip`, `split_clip`, `move_clip`, `trim_clip`, `set_clip_speed`, `set_clip_style`, `set_track_state`, `set_settings`.
- Markers: `add_marker`, `move_marker`, `delete_marker`, `rename_marker` (normalises the name, `Unchanged` on repeat).
- Links: `link_clips -> Result<(LinkGroupId, EditOutcome), ClipOpError>`, `unlink_clips -> Result<EditOutcome, ClipOpError>`.
- Value setters return `EditOutcome::{Changed,Unchanged}`; locked tracks reject every edit (`TrackLocked`).
- `ClipOpError` variants: `TrackNotFound`, `ClipNotFound`, `TrackLocked`, `MediaSourceNotFound`, `SourceRangeExceedsMedia`, `NegativeSourceStart`, `SplitPointOutsideClip`, `TrackKindMismatch`, `TrimPointOutsideClip`, `NegativeTimelineStart`, `LinkNeedsTwoClips`, `LinkSameTrack`, `LinkedSplitOutsideClip`, `LinkedTrimUnsupported`, `LinkedTrackLocked`.

## Read API (`project/mod.rs`)
`Project { settings, media, tracks, markers, ids }`, private fields. Accessors: `settings`, `tracks`, `markers`, `clip`, `clip_count`, `content_duration`, `media_source`, `media_sources`, plus placement/link reads (`track`, `track_of_clip`, `main_track`, `is_main_track`, `plan_move`, `plan_trim`, `plan_shift`, `linked_partners`, `has_link`, `plan_partner_edits`, `ripple_plan`). `content_duration()` = max clip end over all tracks.

External assembly: `Project::restore` (step 06; extended in step 11 with link and marker-name validation).

Key tests: `project::tests::{split_halves_source_range, split_at_double_speed_consumes_source_twice, trim_left_edge_at_double_speed_shifts_source_by_two_seconds, move_clip_keeps_duration_and_order, content_duration_counts_every_track}`, `project::link::tests::{linking_is_explicit_and_symmetric, linking_refuses_single_clips_and_same_track_pairs, unlinking_takes_only_the_named_clips, linked_split_cuts_both_clips_at_the_same_time, linked_delete_takes_the_whole_pair}`, `project::ripple::tests::{move_pushes_the_following_clips, move_left_into_the_previous_clip_is_blocked, trim_end_carries_the_tail, delete_closes_the_gap, overlay_tracks_are_not_rippled}`, `marker::tests::{name_is_trimmed_and_empty_means_none, long_name_is_refused}`, `project::restore::tests::{group_on_one_track_is_rejected, group_id_matching_an_object_id_is_rejected, one_group_may_repeat_its_label, single_member_group_is_allowed}`.

See `mem:snapping-links-markers` for how the UI consumes these plans and `mem:editor-history` for the command/gesture layer.
