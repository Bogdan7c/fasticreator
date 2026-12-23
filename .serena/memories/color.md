# Colour (December 2026)

Human-readable: `docs/color.md` (path of colour, reasons, timings).

- `crates/color`: pure f64 maths (primaries, PQ/HLG/2.4 curves, `Tone`, `to_screen`/`from_screen`). No GPU, FFmpeg or UI. It is the only source of shader constants (`render/colour.rs::constants`) and the reference for `render/colour_tests.rs`. Formulas in `common.wgsl` repeat it: change both.
- Inside a clip colour is unbounded light in BT.709 primaries (wide colours = negative channels). `Light` linear, `Grade` = its 2.4 power, `Screen` = display signal 0..1. No effect may clamp `Light`/`Grade`.
- The canvas, titles, nested montages, opacity, dissolves and blend modes stay in `Screen`. Never develop them again: `Picture::on_screen`.
- `Picture` = image + space + tone; images of clips do not travel without it.
- `Tone` = how light is shown: `SCREEN` for ordinary video/canvas (exact inverse of develop, so SDR without edits is unchanged), `HDR` for PQ/HLG. Camera Log: `Tone::camera(clip)`, a film curve per channel in BT.2020 (`FILM_*`, fitted to the grey scale of ARRI/Fuji/DJI LUTs) plus soft saturation fitting; without the latter dark reds sparkle.
- Ordinary video 1:1 takes `develop_plain.wgsl` (already `Screen`); everything else `develop.wgsl` (to `Light`).
- Rejected by trial with real footage: compression only at output, canvas in light, ACEScg for per-channel edits (reds go crimson), one tone for SDR and HDR (sparks go pink or red logos glow).
- Camera profiles: `color::Profile` (23, `key()` goes to the project file, never rename). The document stores `model::SourceColor` per media source, not per clip; path: `EditorCommand::SetSourceColor` -> `ResolvedMediaSource.color` -> `engine/timeline.rs SourceFile` -> `MediaSegment.profile` -> `render/source.rs`. Detection from the file: `analysis/camera.rs` (Sony XML in MP4, ARRI tag), nothing is guessed. D-Log M has no public formula.
- Manufacturers' sample footage and LUTs are for local tests only, never commit them.
- LUT: `color::Lut` (curve and/or cube, parser of .cube, `apply` = tetrahedral reference, equality by fingerprint, `expected_log` from the file name). The document owns the table: `EffectKind::Lut(model::lut::LutSettings {table: Arc, input, strength})`; the path is forgotten after import. `LutInput::Log(profile)` packs clip light back into camera Log (`lut_log.wgsl`, takes `Light`); `Screen` = `lut.wgsl`. Input is the formula value (code/1023 for `Levels::Codes`): checked against manufacturers' LUTs. Double development: `LutSettings::developed_twice`. Tests: `render/lut_tests.rs`, `app/lut_tests.rs`, `project_file/tests/luts.rs`.
- Effect knobs of any kind go through `EffectKind::parameters/with_value`, do not match on `BuiltIn` for them.
- `.cube` files in the effects folder (`effect_library/luts.rs`: nested packs, folders with effect.toml are skipped, walk is throttled by its own cost) are tiles of the Color tab: `CreativeEntry::Lut(LutKey)` (key = path+size+mtime), read in the background by `app/effect_tiles`, hover preview via `app/effect_preview.rs::LutReading`; a bad file = `EffectTile::Refused`. Tests: `app/own_lut_tests.rs`.
- Known gaps: HDR output, LUTs that output PQ/HLG, RAW.
