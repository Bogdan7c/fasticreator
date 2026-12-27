# Properties (knobs)

Plan and reasons: `docs/motion.md`, `docs/motion-stage-1.md`.

- `crates/property`: `Id`, `Knob`/`KnobKind`, `KnobValue`, shapes (curve, gradient, grid), `description` (TOML → knobs, errors with line). Knows no owner. `effect-catalog` embeds `description::KnobFields` in `effect.toml` and wraps its `Problem`; common effect knobs (`mix`, `pace`) are in `effect-catalog/built_in/common.toml`.
- Numbers of a clip, mask and title are described in `crates/document/src/model/knobs/{clip,mask,title}.toml` (name, about, unit, slider, limits, scope). `StyleParameter`/`MaskParameter`/`TextParameter` are only typed addresses: `parameter.described() -> &'static Number`. The variant is tied to its description by position; `knobs::tests` checks names, order and agreement with default styles. The knob id is the key in project files: never rename.
- Owners keep storage (`ClipStyle`, `MaskValues`, `TextStyle`) and their own rules.
- `model::keyframe::settled(knob, own, keys, at)` is the only place that decides a value: own or keys, then limits. `KeyframeTrack::evaluate` is visible inside `crate::model` only. Motions will be added between keys and limits there.
- "Does it change over time" is asked from the owner: `EffectInstance|MaskStack|TextPresentation::changes_over_time()`; the engine must not look at keyframes itself, or motions without keys would freeze.
- `property::Links<K>` (reader → source, a circle is refused with its whole path) and `Samples` (values by «key, moment», each counted once, no recursion, a circle with a delay also ends). No user yet: first one is Link, step 5.
- Inspector: `NumberRowSpec::of(described, home)`; the tooltip of a described row is drawn by `keyframe_controls`.
