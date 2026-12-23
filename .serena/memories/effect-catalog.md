# Effect catalogue

Plan, decisions and order of work: `docs/effect-catalog.md`.

- `crates/effect-catalog`: `Effect::from_files(EffectFiles)` (description + shaders, passes, fingerprint), `Knob`/`KnobKind`, `KnobValue`, `Settings` (values of one placed effect), `built_in::{effects, effect, lut}` with `built_in/<id>/` folders; `samples/anamorphic-flare` is the multi-pass sample. Knows nothing about the renderer or egui.
- `Id` is the interned stable name of an effect, knob or choice. Everything (project file, keys, UI) refers to it; names and order may change freely.
- The document: `EffectKind::{Catalog(Settings), Lut(LutSettings), Unknown(UnknownEffect)}`; ask `EffectKind::{settings, knobs, with_value}` and `EffectInstance::{value_at, settings_at, shown_knobs, changes_smoothly}` instead of matching.
- `Knob::accepted` is the only place that limits and rounds a value. Knobs with `Interpolation::Step` always get `Easing::Hold`, so cutting a clip never invents a value.
- Knob `mix` is appended to every picture effect and applied by the renderer; shaders cannot take it.
- Values and keys of a vanished knob or effect are kept in the document and hidden from the UI.
- Test helpers: `test_support::{knob, tuned, sample_effect}`; the sample has one knob of every kind.
