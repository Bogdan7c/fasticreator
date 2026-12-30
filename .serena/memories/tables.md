# Tables, counter, charts, one per row

- `crates/sheets` reads CSV/TSV, no project types. `read_file -> ReadSheet{sheet, oddities}` or `ReadError`; `Oddity` = what looks wrong but was still read. Encoding and delimiter are detected.
- Numbers: `NumberReader` → `Reading::{Nothing, Number, TwoWays}`. Evidence order: the number itself, neighbours in the column, then the person's answer (`Fractions` mark of the table). **`TwoWays` is never guessed** (owner's rule): not used anywhere, listed with two buttons.
- `crates/document/src/model/table.rs` caches readings per change; `crates/document/src/model/project/tables.rs` `edit_table` → any change ends with `refresh_charts()`.
- `src/file_watch.rs`: generic watcher thread, reads a file only when it stopped changing, 64 MB cap. An asked file carries `AskedIn { variant, thing }` (`src/app/file_requests.rs`) through the thread, so it lands in the variant where it was asked for; table numbers are the same in all variants. `src/app/table_desk.rs` applies the news; a broken file keeps the last picture. Workbooks (`xlsx`…) get advice instead of a failed media card.
- Counter: `crates/document/src/model/text/counter.rs`, number style is taken from the typed text; `Counted` is an ordinary knob.
- Charts: `crates/document/src/model/chart/*` is pure (`plan()` → `PlannedPart` by `Slot`); `crates/document/src/model/project/compound/chart.rs` turns the plan into ordinary clips of a graphic. `redraw_chart` compares old plan with new plan and changes only what differs, so hand edits inside survive. Edits run on the base world (`Project::edit_base`), not on a look/format.
- Length of a growth: `graphic_ends(compound)`. `kept_ends(clip)` sees only the clip's own keys.
- One per row: `crates/document/src/model/per_row/*` pure (matching columns, filling, `Trouble`), `crates/document/src/model/project/per_row.rs` places copies (`EditorCommand::PlaceRows`) or gives a project for one row (`with_row`, used by preview and export); `words_beyond_frame` measures titles that would leave the frame. `src/app/row_desk.rs` checks rows a few ms per frame; column choice lives in `state/row_maker.rs`, not in the project.
- Settings: `[tables]`, `[charts]` in `workspace.toml`.
- Tests: `src/app/{table,chart,row,random_charts}_tests.rs`, `crates/sheets/src/read_tests.rs` (spoiled files).
