# Layout and length of templates (motion stage 3, step 2)

## Room of a title
- `crates/lettering/src/room.rs`: `Room::{Wrap, Shrink{width,least,lines}, Free}`; `Typeset::{column, scale}`. Engine `TextRoom` keeps shares of the frame width, so breaks do not depend on the output size.
- `crates/document/src/model/text/room.rs`: `TextRoom{longest, overflow, smallest, most_lines, hold}`; `hold: Option<PivotSpot>` = which point of the letters stays when the text changes, `None` = from the alignment (`TextStyle::held_spot`). Captions use `TextPlacement::Bottom`.
- A title larger than the frame gets its own larger canvas (`geometry::text_room`). `EditorCommand::HoldClipInPlace` compensates a change of alignment or hold (`engine/titles.rs::letters_shift`).
- UI: section "Text box" (`titles::show_room`), side handles `ui/preview/title_sides.rs`.

## Rows and columns
- There is no container. `Beside{pieces, side, gap}` (`model/beside.rs`) on a clip: it stands at `gap` from a neighbour, a row is a chain. Only what the editor draws has a size (`Clip::has_drawn_size`: titles, shapes).
- The model asks the engine for sizes in ONE place, `model/ruler.rs` (`drawn_area`, `graphic_area`). Placing: `Clip::lined_up` in `project/beside.rs`, called from `show_knobs`, `knobs_for_shown` and `posed_look_at`.
- `set_clip_style` turns a move along the row into a new gap (`gap_after`); typed scale keeps the gap. Keys on Position along the row have no effect (backlog).
- Neighbours that ride differently (one on a plate, the other not) are compared through the inverse of what carries the clip (`area_beneath`). A plate that hugs a title which does not ride with it is never lined up (`hugs_strangers`), otherwise its place would need its own size.
- `project/leaning.rs`: the only judge of circles between rows, parents and plates (`Aspect::{Place, Ride, Size}`, `leans_on`). New relations between clips must be added to `ask_next`. `can_adopt` checks several children at once: a whole column may go to a plate although its parts one by one may not.
- Deleting a member closes the row (`close_lines_without`).

## Middle of a graphic
`Project::keep_centered(before)` (`compound/center.rs`) runs in `EditorController` when an edit goes to history: a pivot that stood in the middle of a graphic, a title or a hugging plate goes to the new middle, the picture does not move. A pivot placed elsewhere by hand is left alone.

## Stretched graphics
- A stretched or shortened copy has its own content length `Clip::content_length()` and gets its own version of the content (`compound/stretch.rs`: `refit`, `Stage::dressed(.., length)`). Used for silent graphics shown whole, forward, with ends not loose. Entrance and exit are found (`graphic_ends`) or set by hand (`Compound.ends`).
- Entering a copy maps the playhead with `shared_moment`. Strip above the ruler inside a graphic: `ui/timeline/{graphic_ends,end_marks}.rs`.
- Known limit: the start of tied sound (`Follow sound`) in the exit part is not moved.

## File: version 36. Clip `beside`, `content_ticks`; compound `ends`; title `overflow`, `hold`.
## Tests: `project/beside_tests.rs`, `compound/{stretch,center}_tests.rs`, `engine/fit_tests.rs`, `app/{beside,title_sides,graphic_ends}_tests.rs`, random edits in `app/random_{groups,titles}_tests.rs`.
