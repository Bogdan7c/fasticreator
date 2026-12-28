# Copies of a clip (stage 4, steps 1-2)

One clip, its finished picture drawn N times. The CPU never touches N.

## Model
- `crates/document/src/model/copies` (`Copies{values, keyframes, guide}`, `CopiesKnob` in the order of `knobs.toml`, `CopiesArrange`), `Clip.copies: Option<Copies>`, `KeyframeParameter::Copies(Id)`. `Copies::fitting(picture, frame)` = the first wall fits the frame (clip scale is in percent!).
- Owner `crates/document/src/model/project/copying.rs`: `set_clip_copies`, `set_copies_values`, `set_copies_guide`, `guides_for`, `copies_guide_at`. The guide is a list of clip pieces kept alive in the same three places as `Shape::wraps` (`belongs.rs`: share, drop lost, move to copies) and taken along by `with_mattes` when folding. `ClipSights.guide` finds it. Copies stand where the guide is seen; the clip's own Transform and Animate move the finished wall on top of that, so `CopiesGuide.ride` holds only the group and the followed object (`Clip::ride_at`). `settle_on_guide` puts the wall exactly on the shape once (Position 0, pivot in its middle, own scale and turn go to Each copy), `leave_guide` keeps the place when the arrangement goes back to a grid.
- Commands `crates/document/src/editor/copies_edit.rs` (`CopiesEdit`), UI `ui/inspector/copies.rs` (`KnobOwner::Copies{part}`; groups start folded: `folds_groups`).

- In the player the selection frame of a clip with copies is the whole wall and scales the clip; handles of one shape or title are hidden (`canvas.rs`, `wall`).

## Engine
- `media-engine/src/timeline/copies.rs`: `CopiesLook`, `Arrangement`, `Guide`, `CopyFormula`; `copy(index)` is the processor's mirror of `render/shaders/copies.wgsl`. Change both together; the test `card_and_processor_place_copies_alike` compares them on the picture. `outposts()` = few copies that show where the wall ends (selection frame, motion blur).
- `render/copies.rs::on_own_canvas`: pins bend one picture, then copies are laid on an empty canvas, then it goes on as an ordinary whole-canvas layer (blend, canvas mask, veil, blur know nothing about copies). The picture is developed at the size of the largest copy (`drawn` style); still titles get a tight canvas (`title_room`).
- `CopyLook` also exists in `media_engine::copies` (file copies for noise): another thing.
- GPU: `Draw.copies/buffers`, `Graph::compute` (skipped if nobody draws from its buffer), `Interface.buffers`. Effects may not declare buffers (refused in `fusion/program.rs`).

## Formulas per copy
- `formula::Repeats::PerCopy` gives `index` (from 0) and `count`; only the knobs `CopiesKnob::EACH` have it (`KeyframeParameter::repeats`). `LeadFormula::standing(repeats)`; saved as `per_copy`. Such a formula cannot be baked into keys.
- Another knob at another moment is read from `TiedKnob::course` (recorded once per document, 1/120 s steps, one clip length before and after).
- Answers are counted once per copy in the compute pass `count_copies` and read by the vertices: measured in `crates/formula/examples/copy_formulas.rs` (100 operations — the same cost as inside vertices, 1000 — 4 to 17 times cheaper).

- Shader arithmetic is not exact on the Radeon (3.0/3.0 < 1), lavapipe is: divide in whole numbers, and always run `media-engine copies::` on the real card too.

## Queue: Animate motions by copies
- `TextUnit::Copy` + `Actor.crowd` (`Crowd::{Alone, Copied}`, from `Clip::crowd()`): with copies such motions leave `pose_at`/`poses_at` and are answered by `ClipMotions::turns_at` as tables of 129 poses along the queue; without copies they move the clip as a whole. `MotionKind::go_by_copies` switches. `Cycle` has `order` and `crossing`. Drawing, Travel and Join never go by copies.
- Bridge `crates/engine/src/copy_waves.rs` (screen offsets -> the clip's own points), engine `timeline/copies/queue.rs` (`CopyWave`, `Stand`), shader `moved_by_waves`. The selection frame knows only During motions.
- Loudness for many moments: `Ear::levels_along` -> `SoundMontage.known` (levels on a 1/100 s grid, counted once per second of montage). Never call `level_at` in a loop over poses: that dropped frames.

## Zones
- `crates/document/src/model/copies/zones.rs` (`ZoneNumber`, `ZoneKnob`, ids `zone-N-…`, `zones.toml`), `Copies.zones`, `copies::described(id)` covers both; commands `CopiesEdit::{AddZone, RemoveZone}`. Places are in the clip's points; `move_zones` keeps them on the screen when the wall changes its guide.
- Engine `timeline/copies/zones.rs` (`CopyZone`, `strength`), shader `changed_by_zones` (from the resting place, before waves). Not part of the selection frame.
- UI `ui/inspector/zones.rs` (`KnobOwner::Zone`), `ui/preview/zones_canvas.rs`, `state/zone_desk.rs`. Recording by hand starts from a held zone or pin too (`record_desk.rs`).
- The render-cache fingerprint writes poses, guide segments and course samples as raw bytes (`stacks/print.rs::copies_print`): new long lists in `CopiesLook` must go there, words are too slow.

Tests: `model/project/copying_tests.rs`, `render/copies_tests.rs` (`copies_cost` is an ignored measurement), `app/copies_tests.rs`, `model/copies/tests.rs`, `gpu/tests/copies.rs`, file round trip in `project_file/tests/compounds.rs`.
