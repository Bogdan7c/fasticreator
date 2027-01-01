# Document model (`crates/document/src/model/`)

## Files
- `ids.rs` — `ClipId`, `TrackId`, `MediaId`, `MarkerId`, `LinkGroupId` (`document_id!` macro), `IdKind`, numbers: `mem:document-places`.
- `time.rs` — `TICKS_PER_SECOND = 35_280_000`, `Time` (`ZERO`, `from_ticks`, `ticks`, `try_from_secs_f64`, `as_secs_f64`, `is_negative`, saturating arithmetic), `TimeRange::new` / `assume` (half-open, `contains`, `intersects`, `duration`), `TimeSpan`.
- `rational.rs` — `Rational` (exact fractions for frame rate and speed).
- `settings.rs` — `FrameSize`, `FrameRate`, `AudioSettings`, `ProjectSettings`.
- `media.rs` — `MediaKind{Video,Audio}`, `MediaStreams{video,audio}` (`only(kind)`, `has(kind)`, `primary()` — video wins), `MediaSource{id,name,streams,duration,asset_path:Option<String>}` (`new(id,name,streams,duration)` rejects a source without any stream with `ModelError::EmptyStreams`, `with_asset_path`, `kind()` = `streams.primary()`, `streams()`, accessors), `MediaSourceSpec{name,streams,duration,asset_path}` (`new`, `with_path`, accessors) — the description a command carries, `MediaLibrary{sources, get, add, remove}`, `MediaOpError{SourceNotFound, SourceInUse}`, `MediaRemovalPolicy::RefuseWhenInUse` (`Default`) and `MediaRemovalPlan::{Free, InUse{clips}}` with `blocking_clips()` / `allows_removal(policy)`.
- `marker.rs` — `Marker { id, at, name: Option<String> }`, `normalize_marker_name`, `MAX_MARKER_NAME_CHARS = 64`, `MarkerOpError`.
- `clip_style.rs` — `ClipStyle`, `CropInsets`, `ObjectAlignment`, `AnimationPreset`; persisted transform/crop invariants and bounds-aware alignment (`mem:canvas-transforms`).
- `project/mod.rs` — read side: `TrackKind` (+ `label()`), `ClipEdge`, `EditOutcome`, `TrackState`, `Speed`, `ClipContent`, `ClipSpec`/`Clip` (each carries `stream: MediaKind` — the chosen source stream, `stream()` accessor; `ClipSpec::media` defaults to Video, `media_stream`/`with_stream` pick another), `ClipOpError` (incl. `StreamNotInSource`), `Track`, `Project`.
- `project/editing.rs` — owner commands for clips, tracks, markers, links plus the shared helpers. `media_kind_of(&Clip)`/`media_kind_for_spec(&ClipSpec)` return the clip's chosen stream (rejecting a stream the source lacks with `StreamNotInSource`); `validate_clip_content` enforces the same.
- `project/sources.rs` — owner commands for media sources.
- `project/placement.rs` — placement plans.
- `project/link.rs` — linked-pair plans.
- `project/ripple.rs` — main-track magnet.
- `project/restore.rs` — `Project::restore`.

## Clip geometry
- A clip stores `timeline: TimeRange`, `source_start: Time`, `speed: Speed`; `source_range()` is derived.
- Clips on a track are kept sorted by start; ends need not be sorted because overlays and restored documents can overlap. `Track::insert_clip`, split insertion and trim preserve start order. `Track::clip_indices_in_window(first, last)` uses a lazy owner-maintained max-end index in `project/clip_intervals.rs`; insert/take/split/trim/speed invalidate it. Index cache is excluded from document equality/persistence; details and tests: `mem:viewport-caches`.

## Owner commands
- Clips/tracks/markers (editing.rs): `add_clip`, `delete_clip`, `split_clip`, `move_clip`, `move_clip_to_new_track`, `trim_clip`, `set_clip_speed`, `set_clip_style`, `set_clip_text`, `set_track_state`, `set_settings`, `add_marker`, `move_marker`, `delete_marker`, `rename_marker`, `link_clips`, `unlink_clips`, `next_track_name`, `track_mut`, `track_index_of_clip`, `media_kind_of`, `validate_clip_content`, plus `trimmed_geometry` / `track_accepts_media_kind` (`pub(super)`). `set_clip_text` accepts only `ClipContent::Text`, observes track lock, returns `EditOutcome`, and rejects media through `ClipOpError::TextContentExpected`.
- New on step 12 (editing.rs): `plan_spec_insert(track, &spec) -> Result<Placement, ClipOpError>`, `insert_clip_checked(track, spec)` (rejects main-track overlap with `ClipOpError::SpotTaken{by}`), `media_kind_for_spec`.
- Sources (sources.rs): `add_source(MediaSourceSpec) -> Result<MediaId, ModelError>` (the single external entry; `add_media_source` delegates to it), `clips_using_media(MediaId) -> Vec<ClipId>`, `plan_media_removal(MediaId) -> Result<MediaRemovalPlan, MediaOpError>`, `remove_media_source(MediaId, MediaRemovalPolicy) -> Result<MediaRemovalOutcome, MediaOpError>`, `insert_clip_on_new_track(spec, below: Option<TrackId>) -> Result<(TrackId, ClipId), ClipOpError>`, `track_kind_for_spec`, `track_kind_for_media`.
- Placement (placement.rs): `plan_move`, `plan_trim`, `plan_insert(track, Option<MediaKind>, at, duration)`, `plan_shift`, `clip_snapshot`, `PlannedClip`, `PlacedClip`, `Placement::{Free, Blocked{by}, Refused}`, `ShiftPlan`, `EditStep`, `EditPlan`. `blocking_neighbour` takes `Option<ClipId>` (None = a new clip is being placed).

## Invariants
- `Project::restore` validates ids, links, markers, content and track kinds — but **not** overlap: main-track overlap is forbidden for user edits (`insert_clip_checked`), not for documents. Overlay tracks allow overlap by design.
- A clip's media kind is its chosen stream and must match the track kind; text clips live only on text tracks (`track_accepts_media_kind`). The chosen stream must exist in the source (`MediaStreams::has`) — `StreamNotInSource` otherwise; a source without any stream is rejected (`ModelError::EmptyStreams`). The project file persists the clip stream for media clips only (text claims none); a legacy file without it derives the stream from the source's primary kind, preserving the old `TrackKindMismatch` reason for wrong-kind tracks.
- `content_duration` is the maximum clip end across **all** tracks; markers do not extend it.
- One number counter per project outside snapshots, stored in the file (`next_number`); a number is never reused: `mem:document-places`.
- Marker names are normalised (trim; empty = no name; too long refused).
- `MediaSourceSpec` is the description a command carries; only the owner (`add_source`) turns it into a `MediaSource` and assigns the id. `MediaSource.frame_size: Option<FrameSize>` owns confirmed intrinsic video geometry; `MediaSourceSpec::with_video_frame_size(FrameSize)` expresses presence, while absence means the method was not called.
- Import transfers `SourceReport::frame_size()` through `MediaSourceSpec` into `MediaSource`; `add_source` and `Project::restore` preserve absence for legacy/audio sources, but reject geometry on a source without video with `ModelError::FrameSizeWithoutVideo`.
- Project files persist it as `SourceFile.frame_size: Option<FrameSizeFile>` with `#[serde(default)]`; `project_file::{read,write}` validate and round-trip it. Tests: `model::media::tests::source_frame_size_requires_a_video_stream`, `project_file::tests::round_trip::source_frame_geometry_survives_round_trip`, and `project_file::tests::validation::degenerate_source_frame_size_is_rejected`.
- `app::library_media::resolved_media_source` turns document-owned `MediaSource` metadata into an owned provider snapshot, so the later media boundary does not read `Project`. A present model path has already passed `MediaSource::with_asset_path` validation and is converted with the explicit invariant check into `MediaPath`; the snapshot stores `Option<MediaPath>`, never a raw string. `app::provider_route_tests::library_thumbnail_request_carries_resolved_source_metadata_to_provider` proves the full UI sync → MediaService → MediaProvider request route.

## Tests
- `project/tests.rs` — clip geometry, ids, speed, markers, duration, placement rules, new-track insertion rollback, plus the stream contract: `clip_stream_must_exist_in_the_source`, `insert_preview_respects_the_chosen_stream`.
- `project/restore.rs` tests — validation of a file description, plus `legacy_file_derives_stream_from_the_source_kind`, `legacy_wrong_track_keeps_the_old_reason`, `written_stream_missing_from_source_is_rejected`.
- `project_file/tests/round_trip.rs` — `chosen_clip_stream_survives_round_trip` (dual-stream source, video and audio clips), `legacy_file_without_clip_streams_reads_the_source_kind` (functional: stream stripped from JSON).
- `project_file/tests/validation.rs` — `text_clip_does_not_claim_a_stream_in_the_file`, `source_without_any_stream_is_rejected`.
- `project/link.rs`, `project/ripple.rs` tests — linked pairs and magnet plans.


## Keyframes (since 2026-12)
- `model::keyframe`: `ParameterTracks<K>` = sorted tracks without duplicate times; no track means a constant knob. Two owners: `Clip::keyframes: ClipKeyframes` (`clip_keys.rs`: number tracks + `MotionPath`, see `mem:motion-path`) and `EffectInstance::keyframes: ParameterTracks<Id, KnobValue>` (knob id, typed value; `KeyframeTrack<V>` is generic). The common address is `KeyframeParameter::{Style, Position, Effect{effect, key}}`; code outside the model goes through `Clip::{keyframe_track, parameter_at, animated_parameters, parameter_label}` (`project/keyframes.rs`), never into one of the owners. `keyframe_track` returns `TrackRef` (keys without a height for colours, choices…).
- Easing belongs to the stretch FROM a key to the NEXT one (`Keyframe::easing`): `Hold`, `Curve{start, finish}` (cubic, handle time 0..1, value may overshoot) or `Spring`. A track may repeat after its last key; clip ends may be protected: `mem:curves`. Presets are only names of curves. Inserting a key or cutting divides the curve and keeps its shape.
- Before the first key its value holds. Crop edges are evaluated together (`CropEdges`), one by one they would clamp against stale neighbours.
- Boundary: finite value, `0 <= at <= duration`, unlocked track. Split/trim/speed/copy go through `Clip::{keep_animation, shift_animation, scale_animation}` for both owners. Deleting the last key leaves its value as the constant; `stop_clip_animation` leaves the given value.
- A new knob is animatable by itself: effect knobs come from the effect description (`mem:effect-catalog`), a style knob needs a `StyleParameter` variant.

## Creative-инварианты (шаг 17)

- `model::creative` содержит ограниченный typed набор: `TextPresentation` (kind/title/manual-or-mock subtitle, style, parts, motion: `mem:titles`), `EffectKind`/`EffectInstance`/`EffectStack` и `Transition` (его вид — тоже `EffectKind`, см. `mem:effect-catalog`). Не вводить универсальную map-параметров: неизвестный provider/kind хранится отдельным `Unknown` и имеет `EffectRenderSupport::Unavailable`.
- `ClipSpec::text`, `ClipSpec::subtitle` и `ClipSpec::auto_caption_mock` создают actual text data. Text style принадлежит text clip; effect stack принадлежит любому visual clip (text/video), но не audio. Effect instance сохраняет ID, порядок, enabled и typed parameters.
- Transitions: rules live in `model/project/transitions.rs`. Place = `Joint::{Cut{outgoing,incoming}, Entrance(clip), Exit(clip)}`; one transition per place, a cut takes over the two edges that meet on it; length: cut <= both clips, edge <= half of the clip (`longest_transition`), so two transitions of a clip never overlap. Edges need a clip with a picture (not a layer, not sound). Click = `joint_for_selection` (cuts win over free edges), drop = `joint_at` (nearest edge). `hand_over_end` on split/join, `remove_invalid_transitions` after geometry edits, copy/paste carries transitions whose clips are all copied; restore repeats every check. File: an absent `outgoing`/`incoming` = entrance/exit.
- File boundary: `ClipRestore` несёт optional `text_presentation` и `EffectStack`, `ProjectRestore` — transitions. `#[serde(default)]` сохраняет чтение legacy JSON; read/write round-trip IDs/order/parameters. Проверки: `project_file::tests::round_trip::subtitle_and_test_effect_add_edit_save_open_and_undo`, `model::project::creative::tests::deleting_a_boundary_clip_removes_its_transition_and_long_duration_is_refused`.


## Сессионные адреса источников

- `MediaSource::content_key()` возвращает `MediaContentKey(MediaId, MediaRevision)`; общий счётчик `MediaLibrary` разделяется снимками Undo и выдаёт новые номера и для AddMediaSource, и для настоящего relink. Current key снимка возвращается при Undo/Redo, счётчик не откатывается. Сессионные поля не сериализуются и не влияют на PartialEq/Dirty. Реализация в `model/media/content.rs`, сквозная приёмка и инварианты — `mem:viewport-caches`.
- Примета содержимого файла (`file_stamp::ContentMark`, `MediaSource::{content_mark, first_content_mark}`) — факт о мире, как ревизия: в равенство документов не входит, Undo её не возвращает, в файл проекта пишется строкой. Снимает её служба (`Examined::reading`), кладёт `RenewMediaSource` вместе с остальным `FileContent`; старому проекту дописывает `RecognizeMediaSource`, не меняя ревизии. Зачем — `mem:tracking`.

## Effect layers (2026-12)
- `ClipContent::Adjustment` = clip without material; its effects change everything beneath. `Clip::stream` says what: Video layer on a Video track, Audio layer on an Audio track. Owner: `project/adjustment.rs` (`layer_place`, `insert_effect_layer`, `stream_of`, `Track::holds_only_layers`); tests `adjustment_tests.rs`.
- Never on the main video track (`ClipOpError::LayerOnMainTrack`); refused over an empty timeline (`NothingBeneathLayer`); no transitions between layers.
- Automatic placement of ordinary clips skips tracks that hold only layers, otherwise new material would lie above the layer.
- `first_clip` ignores layers.

## Empty tracks (2026-12)
`project/track_cleanup.rs`: a track emptied by an edit goes away and automatic names close the gap (`next_track_name` counts tracks, so gaps would give duplicate names). The main video track always stays. `EditorController` calls it at the end of a command or at gesture commit (never during a drag, rows must not jump), before the history entry is recorded; opening a file removes all empty tracks without marking the project dirty. Low-level `Project` commands do not clean up themselves.

## Masks and blend (2026-12)
- `ClipStyle` blend is `model/blend.rs`; masks are `model/mask/*`: `MaskStack` on a clip or on an effect, `MaskSettings` (shape, operation, anchor, invert, contour) + animated parameters; the contour path is one track of its own.
- `MaskShape::Color` ("Color range") fits only effect owners (`MaskShape::fits`; the project and the file reader both refuse it on a clip). Its numbers are those of the scopes. `MaskTemplate::joining` makes the first meeting of a colour with shapes an `Intersect`.
- Mask coordinates are project pixels in the plane of its anchor (`mask/plane.rs::MaskPlane`): `Clip` follows position/scale/rotation of the picture, `Frame` stands still. `mask/anchor.rs::AnchorChange` keeps the place on screen when the anchor changes, keys included.
- All edits go through `EditorCommand::EditClipMask`; mask ids come from the project counter and are confirmed only when the document changed. `outcome.rs`: `MaskAdded{clip, mask}`, `ClipMasksChanged`.
- `editor/mask_edit.rs::commands_for_mask` is the single auto-key rule for knobs and for handles in the player.
