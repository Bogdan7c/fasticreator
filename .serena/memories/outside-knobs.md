# Knobs shown outside: each copy of a graphic has its own values (2026-12-25)

One inner montage (`mem:compound-clips`), many clips that show it. The list of knobs belongs to the compound, the values to the clip.

## Model
- `model/outside.rs`: `OutsideWhat{Words,Picture,Knob(KeyframeParameter)}`, `Socket{clip,what}`, `OutsideKnob` (list entry), `OutsideChoices` (values and keys of one copy + the derived `Face`), `KeyframeParameter::Outside(Id)`.
- `model/project/outside.rs`: `tie_outside` (called by `tie_together`, twice in `ears.rs`) adds new texts, drops vanished sockets, tells copies their face. `OutsideListEdit`, `OutsideEdit`. Automatic names: the label, with the owner in brackets when two are alike or the graphic itself has such a knob.
- Hiding a knob keeps the copies' values.
- `compound/dress.rs`: `Stage::dressed(&changes) -> Project` is the ONE answer to "how does this montage look in this copy". Frames, plates and handles measure the dressed content (`Project::content_of`), so the picture and the frame never disagree. Never patch values only while drawing.
- `compound/swap.rs`: another picture covers the place of the old one; crop, pivot and masks are recalculated; following, steadiness, pins and object masks of the old footage are dropped. `clips_using_media` counts pictures chosen by copies.

## Engine
- `media-engine/timeline/moment.rs`: `Moment{at, drift, above}`; every source takes it, so a part knows the time outside even when its own stands (keys on outside knobs run in the time of the copy).
- `engine/plan/wardrobe.rs`: `worn_at(moment)`; `engine/timeline.rs::DressedMontages` caches by clip id. 100 copies: snapshot 0.5 ms, build 0.2 ms (ignored test `hundred_copies_are_measured`).

## File: `project_file/outside.rs`, version 35.

## UI: `ui/inspector/outside/{mod (Controls), offer (Show outside), list (Shown outside)}`, `KnobOwner::Outside`; filmstrip of a copy with its own picture: `ui/timeline/compound_body.rs`.

## Limits: no keys on texts; several selected copies are not edited at once.

Tests: `model/project/outside_tests.rs`, `engine/plan/wardrobe_tests.rs`, `app/outside_tests.rs`, `app/random_outside_tests.rs`, `project_file/tests/outside.rs`.
