# Working branches (variants) of a project (file version 53, 2026-12-28)

Human-readable: `docs/core/variants.md` (places, rights, cases, costs). Contracts §6.

## Ownership
- `crates/kernel/src/session/branches.rs` `Branches`: main branch apart (always there), others in a map; every branch has its own `EditorController`. Shared by all: object numbers, revisions, `Knowledge`, unchanged parts of the document.
- `bases.rs` `Base`: what the work of a branch is counted from. Accepting moves it, undo / redo / revert of the acceptance move it back through `Passage` (found by variant and revision). `Shift::count` walks the document: outside the lock, checked by `base.number` on release. Lose this and accepted work looks deleted.
- `variants/{making,comparing,accepting,past}.rs`: own actions `variant.{make,rename,remove,choose,accept}`, `history.revert`; own reads `variant.{list,compare}`, `history.list`. Typed twins on `Session` for the window.
- `saving.rs`: one `Whole` of all branches per save; a branch's save begins and ends with the main one. `Host::work()` gives the same for a copy aside. `WorkVersion` = latest revision of any branch, closed ones included, plus the count of changes of the branches themselves: it never goes back. It decides what is newer (`KeptCopy::is_not_needed`), and what the person agreed to lose (`MayLose::Version`). Never compare with `Host::revision()` for that: it drops when the freshest branch is closed.
- Document side: `project/comparison.rs` (`Sides::differences`), `project/choice/` (a part and what it needs), `editor/reverting.rs` (an edit out of the middle of history), `project_file/variants.rs` (diffs: base from main, branch from its base).

## Invariants
- One merge for everything (`mem:document-places`). Never write a second one.
- Rights: own branch `edit_own_variant`, main and foreign `edit_directly`, accept `merge` in the receiving one; removing a foreign branch and reverting foreign work: owner only. `Inside::site` decides.
- A branch closed to a client must not show up anywhere: list, events (`events/sight.rs` strips `from_variant`), history, refusals.
- `Capability.acts_on` (`ActsOn::{OneVariant, Whole}`, no default) decides the ground of rights: `Ground::Whole` asks for rights without a variant, so an own branch or a grant limited to one branch never opens `project.*`, `job.cancel` or diagnostics. The complete list of whole ones is in `src/session/reach_tests.rs`: a new capability fails there until placed.
- A stored refusal keeps the detail of every branch it was built from (`detail.rs` `Shown.sources`); it is checked again on repeat, in events and in lists.
- One rule for spare tracks: `Track::is_spare` (`track_cleanup.rs`) in editing, merging and opening. A tuned empty track (hidden, locked, muted, volume, effects) stays; solo, role and name do not count. `needs_track` also keeps the main one. Solo silences others only while its track has an enabled clip that is not a layer (`Track::is_silenced_among`): the single rule for preview, export and `track.list` `is_silenced`.
- The base of a branch remembers an emptied track while both sides still have it (`merge/start.rs` `even_base`, `recall_tracks`); `Sprout::tidied_base` keeps it when a file opens. `agreed_base` agrees on an object the base does not know only if nothing inside differs. `Acceptance.base` never holds unconfirmed numbers (`leave_numbers`), or the next acceptance is `Outdated` forever.
- A one-time consent (`Answer::Once`) is spent by `authorize_all`, so a needed right is always put into `needs`, even when `explain` already says Allow. What to show without asking is `Hub::is_open`: it ignores one-time consents.
- Paging: a cursor carries what the list was about (`session/paging.rs`): versions and `base.number`, or the number of the last row. Moved list = `page.moved`, never a shifted offset. Clients send only `next` back.
- Passages of a base are a chain of snapshots, each weighed once: `weight` for `back`, `gap` only where the neighbour left.
- Circles of leads and a lost leader found after a merge are disputes (`rules/ties.rs` `check_leads`), never silently dropped. An own edit still turns a lost lead into keys.
- `choice/lacks.rs`: a part pulls in the fewest changes that cure the document, found by probing.
- Snapshots kept by bases are weighed with the history entry (`editor/beside.rs`) and leave with it.
- Branches of a rescued copy (`DocumentOrigin::Rescued`) are not in any file: each is unsaved until the first save. `file_trouble` belongs to all branches: heard by whoever sees at least one.
- The shown branch is part of the look (`session::project::Look`, `ProjectHome::look_as`): not an edit, but autosave writes it.
- `raise_counter` compares the whole print of the file, not only the main document: a foreign change of one branch must not become ours.
- A project file is checked whole before any document is read (`VariantsFile::check`): order is free, circles, foreign parents, counters at the edge and more than `MOST_VARIANTS` are refusals. The same constant limits `variant.make` and the writer.
- Content is not moved from a branch where the client cannot read content into one where he can.
- Accept only between a branch and its parent. A parent of another branch cannot be removed.
- `Edit`/reads name their branch in `Place.variant`; `Situation` tells about the chosen one.
- `Where::Chosen` = the branch the client looked at last (`view` sets it). If it was removed, own edits, undo and gestures are refused until the next `view`; a branch under an own hand is not removed (`variant.in_hand`).
- `AcceptWork.prevails` settles a dispute for the branch (`choice/yielding.rs`): only what is named yields, `overruled` tells it; owner, or the maker of the receiving branch.
- A step of undo merged with foreign edits may create objects: `release_step` confirms their numbers, otherwise every later edit is `Outdated`.
- Rare failures of the random checks are pinned as `rare_*` tests; look for new ones with `FASTICREATOR_RANDOM_EDITS=from..to` in release.
- `Inside::frozen(variant)` is the only source for frames, sound, export and program readings. An action names its variant through `Actions::variant_of`; the kernel checks the rights there and hands it over as `Asked::variant`. Never read the variant from the input again.
- Half of the undo memory stays with the main branch however many branches there are.

## Window and SDK
- `src/app/window_variants.rs`: methods of `WindowController`, no drawing. `state::client_view::Seat {variant, place}` travels with every late request (tracking, imports, relink, aim): the answer lands in the branch it was asked from. `known_version()` = `WorkVersion` the person has seen.
- Drawing never talks to the kernel: `src/ui/variants/{menu,panel,dispute,naming}.rs` return `VariantWish`; `src/app/variant_desk.rs` carries it out. The panel replaces the inspector (`inspector_panel::show`), choice lives in `state/variants.rs` `Taking` (ticks and verdicts are kept by `Unit`, so they survive a new comparison). `state/variants/plan.rs` `Plan`: the last touched tick wins; an unticked row takes dependants with it (kernel `Choice::Except`), a row ticked by hand drags what it needs (`Choice::Only` first). The rehearsed `AcceptWork` itself is what gets applied.
- `src/app/variant_comparer.rs`: one worker thread, one task at a time (compare a pair, rehearse an acceptance with `DryRun`), started with the second branch, answers carry `world` (project counter). `next_task` picks the open panel first. A dead thread is told once.
- `src/app/variant_reading/`: kernel `Difference`s to rows. Every unit must stand in exactly one row or dispute (tests check it). `ChangeRow::brings` = new track / file / insides of a new graphic that came with a clip: taken along, never decides the tick.
- `src/ui/variants/words.rs` + `words/{nouns,values}.rs`: words from knob descriptions; a new named part of the document needs a noun (test `every_named_part_of_the_document_has_a_word`).
- `LivePreview::Variant` shows another branch in the player only; `VariantsView::is_peeking` turns the whole preview canvas off meanwhile. `follow_shown()` closes tools when the shown branch changed, also from outside.
- File-only settings `[variants]` (`src/workspace/variants.rs`). Undo of a program's work: `ui/connections/undoing.rs`, `door_desk::revert_connector` (a program may have come under several `ClientId`s: `ConnectorView::people`).
- `crates/client/src/variants.rs`; conversation in `docs/core/clients.md` §8 is replayed by `tests/guide.rs`.

Random checks: seeds from 10_000_000 also tie clips to each other (`editor/tests/dice/tying.rs`); older seeds must keep their sequences, `rare_*` stand on them. Walks over branches with row reverts and undo/redo: `crates/kernel/tests/branch_walks.rs`. A guest with random partial rights: `branch_veils.rs` (secret words per branch, own model of rights).
- `with_even_tracks` (`merge/tracks.rs`) puts tracks that left by themselves back into a side before a merge; the base is evened by `even_base`: object numbers are never reused, so a track both sides have and the base lacks was lost by the base.
- `past_of` tells `made_at` and `touched` (compared outside the lock, only for the shown page); `compare_variants` returns `Comparison` with both versions, a page names the other one in `against`, the next pages are pinned by the cursor.

Tests: `crates/kernel/tests/{variants,accepting,reverting,branch_rights,branch_consent,branch_files,paging,crossings,workshop}.rs`, `crates/document/src/editor/tests/by_parts.rs`, `crates/document/src/model/project/comparison_tests.rs`, `lock_memory.rs`, `crates/kernel/tests/kept_work.rs`, `tests/variant_files.rs` (real processes, signals), `src/app/save_tests/variants.rs`, `src/app/{window_variants,variant_panel}_tests.rs`, `src/app/variant_reading/tests.rs`, `src/app/door_tests/undoing.rs`, `crates/client/tests/branches.rs`. Costs: `cargo run --release -p kernel --example variant_cost`.
