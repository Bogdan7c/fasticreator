# Personal shelves: one owner, one way (2026-12-28)

Presets, curves, title styles, own effects, LUTs, templates, fonts. Binding contract: `docs/core/contracts.md` §8 "Личные полки". For outside programs: `docs/core/clients.md`, "Полки человека". Same pattern as `mem:settings`.

## Where things live
- `src/shelves/home.rs` `ShelvesHome`: the only one that opens files and folders of the shelves. `home/carrying.rs` who carries out an order, `lists.rs` JSON lists, `folders.rs` folders, `hands.rs` threads (`ShelfHands`), `last_orders.rs` the end. `order.rs` what is asked (`Deed`, `NotDone`), `records.rs` one record inside a list file, `from_document.rs` what is taken from the montage (`Source`), `places.rs` where shelves lie, `words.rs` failures for people, `port.rs` + `port/{input,told}.rs` `shelf.{list,get,put,rename,remove,import,export}`.
- File formats and snapshots stay with their modules: `curve_shelf.rs`, `effect_presets.rs`, `title_styles.rs`, `font_shelf.rs`, `effect_library/`, `template_shelf/` (`mem:templates`, `mem:titles`, `mem:curves`, `mem:effect-catalog`).
- `src/personal_file.rs`: the only way to write a personal file: `rewrite` (lock, reread, check right before the replacement; settings use it too), `keep_file` (a file into a folder, never over another one).
- Window: `src/app/shelf_desk.rs` shows the snapshot (`follow_shelves` each frame) and is the only place that calls `ask_as_owner`; `Awaited` = what to do when the answer comes. `tests/architecture/bypass.rs` guards both.

## Invariants
- Disk first, then memory; an answer means "it is on the disk". One record changes, neighbours, order and unknown fields survive. A file that cannot be parsed is never written; the shelf keeps showing the last good contents, the person is told once.
- A taken name: `IfTaken::{Refuse, Replace, AddNumber}`; the same contents are not a dispute (`is_changed: false`). Only lists and templates replace; effects, LUTs and fonts never. The window replaces only what it shows and sends `expected`.
- Removing a preset, curve or style is final, a template goes to `Removed/`, effects, LUTs and fonts are removed only by hand. `abilities()` in `port.rs` must say exactly what `carry_out` does (tested).
- One version for all shelves, counted from the start of the program. Own writes are recognised by contents. First look at a shelf is not a change.
- From the montage only confirmed work is taken: window `controller.confirmed_as_seen()`, clients `host.frozen`.
- Rights: see = `read_content`; change = `change_shelves` (in no level: `Access.shelves`, switch or `--change-shelves`); code brought from outside (effect in `content`, effect or template file) = `compile_shaders` (`Access.own_effects`, `--own-effects`). Refusals never name personal folders. "Show folder" is window-only.
- The end: refuse -> project -> settings -> `ShelvesHome::finish` (3 s, window gone).
- `is_about_project` is true only with `from`.

## Tests
`src/shelves/home/tests.rs`, `src/app/door_tests/shelves.rs` (socket + live window), `tests/serve_shelves.rs` (real processes, a preset reaches the picture), `tests/guide.rs` (dialog `with the shelves`). A window under test has no hands: its own frame carries orders out and looks at the disk; `Window::with_shelves(ShelvesHome::in_folder(..))`, `app.keep_shelves()` for the threads.
