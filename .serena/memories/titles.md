# Titles (2026-12)

## Owner decisions
Own GPU letter renderer, no `drawtext`. Font files are not stored in the project; an absent font keeps its name and is shown with a substitute plus a warning. 3D text and text on a curve are postponed. Parts with their own look are the base for subtitle word highlighting.

## crates/lettering (no GPU, no document types)
- `Fonts` (`shared()`, `import`, `has_family`, `generation`), `Typeset` from `TextBlock` (parley), `Outlines` (skrifa contours, i_overlay union), `Face::picture` (bitmap emoji), `LetterSelection` (caret and selection for typing).
- Everything in project units: line breaks must not depend on the output size.
- `letter` numbers count what is SEEN (`count_visible`): emoji sequences, combining marks and ligatures are one letter. A ligature glyph owns the place of all its letters (`Ligature`, also right to left).
- `set_alignment` must be called before `break_all_lines`.

## Engine `render/letters/`
- `sheet.rs`: distance sheet. `Needs::of` takes the LARGEST reach per (face, glyph, ppem): small sizes are clamped to one ppem and share a cell. A sheet is reused while `covers()` is true, so growing text does not redraw it.
- `mod.rs::TextCache`: same life cycle as `MaskCache` (`begin_frame`/`finish_frame`, `unfinished` drops everything after a failed frame, unused in a frame = freed). A picture is kept from the 6th identical frame.
- `shapes.rs` layers: plate, shadow, glow, outline, fill. The outline carries the fill's alpha and gradient, so it is hollow exactly where the fill is transparent.
- `motion.rs`: `UnitPoses` per letter/word/line; the engine only gets poses through the `TextMotion` trait; whole-title motion leans on the clip pivot (`engine/titles.rs::lean_on_pivot`).
- Limitation: COLRv1-only emoji fonts draw nothing.

## Document
- Room, shrinking and the held point: `mem:layout`.
- `model/text/`: `TextPresentation` (style, parts, animation; motions live on the clip, `mem:motions`), `TextEdit` (the only way to change it), `TextParts` ranges in bytes. Commands: `EditClipText`, groups for several clips.
- File version 7, `project_file/text.rs`; simple titles are still written as version 1. Every float goes through `finite()`.
- `font_shelf.rs`: copies of added fonts in `$XDG_DATA_HOME/fasticreator/fonts`, connected at start by the editor AND the export helper. `title_styles.rs`: own styles in `title-styles.json` next to the layout file; an unreadable file is never overwritten (rule lives in `personal_file.rs`, shared with effect presets).

## Typing on the frame
- `state/title_tool.rs` owns the selection shared by the inspector and the canvas. `selected_elsewhere()` brings the inspector's selection into the running session.
- `ui/preview/title_canvas.rs` + `title_keys.rs`. Keys are read only if the title also had focus in the PREVIOUS frame: Enter that closed another field must not replace the text. Opening a mask, playback, a click outside end the session.
- `app/title_actions.rs::with_still_title`: a title is shown without motion while typed.

## Tests
`src/app/title_tests.rs`, `title_typing_tests.rs`, `random_titles_tests.rs`; `render/letters/{tests,cache_tests}.rs` (run on software Vulkan too); `title_gallery` (ignored) writes pictures to `FASTICREATOR_GALLERY`.
