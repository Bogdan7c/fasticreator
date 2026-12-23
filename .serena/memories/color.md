# Colour (December 2026)

Human-readable: `docs/color.md` (path of colour, reasons, timings).

- `crates/color`: pure f64 maths (primaries, PQ/HLG/2.4 curves, `Tone`, `to_screen`/`from_screen`). No GPU, FFmpeg or UI. It is the only source of shader constants (`render/colour.rs::constants`) and the reference for `render/colour_tests.rs`. Formulas in `common.wgsl` repeat it: change both.
- Inside a clip colour is unbounded light in BT.709 primaries (wide colours = negative channels). `Light` linear, `Grade` = its 2.4 power, `Screen` = display signal 0..1. No effect may clamp `Light`/`Grade`.
- The canvas, titles, nested montages, opacity, dissolves and blend modes stay in `Screen`. Never develop them again: `Picture::on_screen`.
- `Picture` = image + space + tone; images of clips do not travel without it.
- `Tone` = how light is shown: `SCREEN` for ordinary video/canvas (exact inverse of develop, so SDR without edits is unchanged), `HDR` for PQ/HLG. A camera Log profile gets its own `Tone`.
- Ordinary video 1:1 takes `develop_plain.wgsl` (already `Screen`); everything else `develop.wgsl` (to `Light`).
- Rejected by trial with real footage: compression only at output, canvas in light, ACEScg for per-channel edits (reds go crimson), one tone for SDR and HDR (sparks go pink or red logos glow).
- Known gaps: Log, LUT `DOMAIN_*`/1D/log input, >10 bit and 4:2:2 uploads, HDR output.
