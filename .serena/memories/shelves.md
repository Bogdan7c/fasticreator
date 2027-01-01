# Personal shelves: one owner, one way (2026-12-29)

Presets, curves, title styles, own effects, LUTs, templates, fonts. Binding contract: `docs/core/contracts.md` §8 "Личные полки". For outside programs: `docs/core/clients.md`, "Полки человека". Same pattern as `mem:settings`.

## Where things live
- `src/shelves/home.rs` `ShelvesHome`: the only one that opens files and folders of the shelves. `home/carrying.rs` who carries out an order, `lists.rs` JSON lists, `folders.rs` folders, `hands.rs` threads (`ShelfHands`), `last_orders.rs` the end. `order.rs` what is asked (`Deed`, `NotDone`), `records.rs` one record inside a list file, `from_document.rs` what is taken from the montage (`Source`), `places.rs` where shelves lie, `words.rs` failures for people, `port.rs` + `port/{input,told}.rs` `shelf.{list,get,put,rename,remove,import,export}`.
- File formats and snapshots stay with their modules: `curve_shelf.rs`, `effect_presets.rs`, `title_styles.rs`, `font_shelf.rs`, `effect_library/`, `template_shelf/` (`mem:templates`, `mem:titles`, `mem:curves`, `mem:effect-catalog`).
- `src/personal_file.rs`: the only way to write a personal file: `rewrite` (lock, reread, check right before the replacement; settings use it too; `Rewritten.stamp` is the stamp of exactly our contents or `None`), `read_text` (regular file, 64 MB at most), `keep_file` (a file into a folder, never over another one).
- `crates/free-place` (`atomic_file::settle`, `put_new`): a finished file or folder takes its place only if it is free at that very moment (`renameat2 NOREPLACE`, hard link where there is none). Export and a project written to a free place (`Over::Nothing`) use the same. Never check a place first and rename after. The project falls back to check-then-rename only where the folder can do neither.
- `src/shelves/strict_json.rs`: JSON that refuses a key written twice. `Layout::check_shape` runs before any edit: never index a `Value` that was not checked.
- Window: `src/app/shelf_desk.rs` shows the snapshot (`follow_shelves` each frame) and is the only place that calls `ask_as_owner` (signed with `WindowController::sign`, so `shelf_changed` names the window like any client); `Awaited` = what to do when the answer comes. `tests/architecture/bypass.rs` guards both.
- A request is signed only for its own file (`home::Credit::Only`): whatever the reread notices along the way is published first, as its own version signed by the kernel.

## Invariants
- Disk first, then memory; an answer means "it is on the disk". One record changes, neighbours, order and unknown fields survive. A file that cannot be parsed is never written; the shelf keeps showing the last good contents, the person is told once.
- A taken name: `IfTaken::{Refuse, Replace, AddNumber}`; the same contents are not a dispute (`is_changed: false`). Only lists and templates replace; effects, LUTs and fonts never. The window replaces only what it shows and sends `expected`.
- Removing a preset, curve or style is final, a template goes to `Removed/`, effects, LUTs and fonts are removed only by hand. `abilities()` in `port.rs` must say exactly what `carry_out` does (tested).
- Two records with one name: the first is shown, replaced and removed; the second waits in the file. `template_shelf::place_of` never gives one name to two files.
- A template is replaced, renamed or removed only if the file is what was read (`TemplateFolder::hurry` rereads it now, `check` right before the move), else `NotDone::MovedOn`.
- Only the exactly named template is replaced (`change_templates`: first name = asked for, last = where a new one lands). Drafts come from `atomic_file::new_draft`: never write into a file that is already there, it may be a second name of a finished one.
- A sent template is read once into `store::Draft` next to the shelf, checked there and settled from there. `replace` on import takes only `landing_name(stem)`, never a look-alike; a former-extension neighbour is named in `Taken`.
- `personal_file::rewrite` never writes more than `LARGEST_FILE`: what it could not read back is refused.
- A test that needs the gap between "the place was chosen" and "the place is taken" uses `document::atomic_file::test_support::just_before_settling(place, deed)` (feature `test-support`), never a race of threads.
- `free_place::settle` returns `Settled { draft_stays }`: the thing is in place, only the old name could not be removed. A template move undoes itself then.
- No personal folder = `NotDone::Nowhere` for everyone. A font whose copy was not kept is `NotWritten` for a client; the window keeps it until it closes and says so.
- A panic in one order gives `NotDone::Broken` to the asker, the thread lives on (`survived`). A look that panics is repeated ever more rarely.
- One version for all shelves, counted from the start of the program. Own writes are recognised by contents. First look at a shelf is not a change.
- From the montage only confirmed work is taken: window `controller.confirmed_as_seen()`, clients `host.frozen`.
- Rights: see = `read_content`; change = `change_shelves` (in no level: `Access.shelves`, switch or `--change-shelves`); code brought from outside (effect in `content`, effect or template file) = `compile_shaders` (`Access.own_effects`, `--own-effects`). Refusals never name personal folders. "Show folder" is window-only.
- The end: refuse -> project -> settings -> `ShelvesHome::finish` (3 s, window gone); it also tells refusals the window had no time to show and fonts without a copy (`unkept`).
- `is_about_project` is true only with `from`.

## Tests
`src/shelves/home/tests.rs` + `tests/{damaged,foreign_hands,nobody_waits}.rs`, `src/app/door_tests/shelves.rs` (socket + live window), `tests/serve_shelves.rs` (real processes, a preset reaches the picture), `tests/guide.rs` (dialog `with the shelves`). A window under test has no hands: its own frame carries orders out and looks at the disk; `Window::with_shelves(ShelvesHome::in_folder(..))`, `app.keep_shelves()` for the threads.

## Rest
`hands.rs::keep_looking(pace, Watch { errand, places, look })`: every shelf thread sleeps until news of its own places (`places_of_lists`, `places_of_effects`, `places_of_templates`) or `Pace.quiet`. `effect-folder` walks for LUTs only while a walk is due (`next_walk_for_luts`). A look returns `Glimpse { found, again }`: `found` comes from `is_restless()` of the folder (effects, fonts, templates) or from `look_at_list`. Folders found by a look are subscribed right after it. Tests give `quiet: 3600 s`, so a missed news is a failed test, not a slow one.
