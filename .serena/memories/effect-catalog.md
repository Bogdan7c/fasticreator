# Effect catalogue

Plan, decisions and order of work: `docs/effect-catalog.md`.

- `crates/effect-catalog`: `Effect::from_files(EffectFiles)` (description + shaders, passes, fingerprint), `Knob`/`KnobKind`, `KnobValue`, `Settings` (values of one placed effect), `built_in::{effects, effect, lut}` with `built_in/<id>/` folders; `samples/anamorphic-flare` is the multi-pass sample. Knows nothing about the renderer or egui.
- `Id` is the interned stable name of an effect, knob or choice. Everything (project file, keys, UI) refers to it; names and order may change freely.
- The document: `EffectKind::{Catalog(Settings), Lut(LutSettings), Unknown(UnknownEffect)}`; ask `EffectKind::{settings, knobs, with_value}` and `EffectInstance::{value_at, settings_at, shown_knobs, changes_smoothly}` instead of matching.
- `Knob::accepted` is the only place that limits and rounds a value. Knobs with `Interpolation::Step` always get `Easing::Hold`, so cutting a clip never invents a value.
- Knob `mix` is appended to every picture effect and applied by the renderer; shaders cannot take it.
- Values and keys of a vanished knob or effect are kept in the document and hidden from the UI.
- Inspector rows for every knob kind: `src/ui/inspector/knobs.rs` (single knobs first, then foldable groups); shared colour button `color_button.rs`; `NumberRowSpec::typed` lets a field accept more than the slider. Track effects menu shows numbers only: track effects are sound effects, which have no other kinds yet.
- Project file: `src/project_file/effects.rs` stores one copy (toml + shaders) of every used picture effect in `project.effects`, referenced by fingerprint; the copy always wins over the installed effect. Unreadable copy -> `UnknownEffect::copy`, written back untouched. Sound effects are not copied. Effects other than the current built-ins raise the file version to 15.
- Unfamiliar effects (anything but the current built-ins) are drawn only with a permit: `src/effect_trial` runs `--effect-helper` in a separate process, records live in the cache folder per card+driver, a leftover "started" mark = refused until Check Again. `EffectPermits` (`src/engine/effect_permits.rs`) goes into `build_timeline`; bump `RULES_VERSION` after changing the guard or the trial. Tests: `EditorApp::wait_for_effect_trials`, `effect_trial::fake::FakeJudge`.
- `VideoEffect::Catalog { settings, cost }`: `EffectCost` decides how many bands (separate submissions) a long pass is cut into (`gpu::Draw::bands`).
- `EffectInstance::head_start` is the effect's own clock at the clip start: it follows cuts and trims of the start exactly where keyframes do (`EffectStack::{keep_animation, shift_animation, freeze_at}`). A pass has one clock, so moving effects with different clocks are never fused.
- Library of effects: `src/effect_library` (`EffectLibrary` in `UiState::effects`; `EffectFolder` = polling thread over `<data folder>/effects`). An own effect enters the library only after its trial (`take` -> candidate -> `settle`), so a bad edit keeps the last working version of this session. Wired in `src/app/own_effects.rs`; tiles in `src/ui/left_library/{creative,own_effects}.rs`. A tile is `CreativeEntry::Effect { id, target }`, resolved through `Shelves`.
- Shader mistakes: `gpu::ShaderFault { summary, line, report }`; `fusion::program::check` turns the line into the author's own file. Texts an effect author sees (descriptions, shader contract) are English.
- Test helpers: `test_support::{knob, tuned, sample_effect, sample_files, write_effect}`; the sample has one knob of every kind.
