# SVG drawings, repaint and drawing by parts (motion stage 2, step 4)

An SVG file is an ordinary compound clip (`Compound.file: Option<DrawingFile>`) whose parts are shapes of `ShapeKind::Drawing` on title tracks. No own renderer, no raster.

- `crates/svg-picture` (usvg): `read(bytes, &SpareFonts) -> Picture{size, parts, skipped, replaced_fonts}`. Outside files and scripts are never opened. `Fonts` = system + user folder + the editor's Inter as a stand-in; missing fonts are reported. Limit 400 parts (safety).
- `crates/figures/outlines.rs`: `Outlines{pieces}`, each `Piece` has its own hole `Rule`.
- `src/drawings`: `convert.rs` (`ReadDrawing::{fitted, instead_of}`), `gradient.rs`, `watch.rs` (`DrawingWatch` thread reads new files and polls followed ones, `DrawingNews`). `src/app/drawing_desk.rs` owns it. Settings `[drawings]` in `src/workspace/drawings.rs`; poll interval in `config.background`.
- Update from file: `crates/document/src/model/project/compound/drawing.rs`. Every part keeps `Shape.origin` (what the file said: values + place). A value still equal to origin follows the file, an edited one stays; parts are matched by name, an edited part that vanished becomes an orphan and is named in the notice. "Home" of a part (reset) is its origin: `Clip::home_place`, `KnobOwner::home`, never the frame centre. The pivot of outer clips follows the middle of the drawing only while it was in the middle.
- Repaint (`crates/document/src/model/repaint.rs`): `Clip.repaint` maps original colour `Shade` (`paint-rrggbb`) to a new one, constant or keyed (`KeyframeParameter::Paint`). It lives on the outer clip, copies stay independent. Palette order: number of parts, then area (`project/paints.rs`).
- Draw on a graphic: `Subject::Graphic`, `TextUnit::Part`, `model/motion/sketch.rs` (`DrawStyle`, `Sketch{line, fill, pen, passed}`). Engine: `timeline/parts.rs` (`PartsLook`, `PartsSource`), `MediaSegment.parts`, `Scene.parts`; repaint and sketch are applied inside the nested montage for shapes and texts.
- An outline with nothing to draw gives `Outline{edges: None}`: an empty list must never reach a GPU pass.
- `serde_json` has `float_roundtrip` on: without it outlines drift by the last digit on every open; out-of-range numbers are refused as `LoadError::Malformed`.

Tests: `svg-picture/src/tests.rs`, `figures/src/outlines_tests.rs`, `drawings/tests.rs`, `compound/drawing_tests.rs`, `project/paints_tests.rs`, `motion/sketch_tests.rs`, `engine/parts_tests.rs`, `app/drawing_tests.rs` (window), `app/random_drawings_tests.rs`, `media-engine/src/render/parts_tests.rs` (pixels).

Live checks with kwin-mcp: one discrete scroll often comes with "finger lifted" in the same frame and egui drops it; use smooth scroll with several `steps`.
