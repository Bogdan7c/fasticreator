# Working branches (variants) of a project (file version 53, 2026-12-28)

Human-readable: `docs/core/variants.md` (places, rights, cases, costs). Contracts §6.

## Ownership
- `crates/kernel/src/session/branches.rs` `Branches`: main branch apart (always there), others in a map; every branch has its own `EditorController`. Shared by all: object numbers, revisions, `Knowledge`, unchanged parts of the document.
- `bases.rs` `Base`: what the work of a branch is counted from. Accepting moves it, undo / redo / revert of the acceptance move it back through `Passage` (found by variant and revision). `Shift::count` walks the document: outside the lock, checked by `base.number` on release. Lose this and accepted work looks deleted.
- `variants/{making,comparing,accepting,past}.rs`: own actions `variant.{make,rename,remove,choose,accept}`, `history.revert`; own reads `variant.{list,compare}`, `history.list`. Typed twins on `Session` for the window.
- `saving.rs`: one `Whole` of all branches per save; a branch's save begins and ends with the main one.
- Document side: `project/comparison.rs` (`Sides::differences`), `project/choice/` (a part and what it needs), `editor/reverting.rs` (an edit out of the middle of history), `project_file/variants.rs` (diffs: base from main, branch from its base).

## Invariants
- One merge for everything (`mem:document-places`). Never write a second one.
- Rights: own branch `edit_own_variant`, main and foreign `edit_directly`, accept `merge` in the receiving one; removing a foreign branch and reverting foreign work: owner only. `Inside::site` decides.
- A branch closed to a client must not show up anywhere: list, events (`events/sight.rs` strips `from_variant`), history, refusals.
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
- `src/app/window_variants.rs`: methods of `WindowController`, no drawing. `state::client_view::Seat {variant, place}` travels with every late request (tracking, imports, relink, aim): the answer lands in the branch it was asked from. `known_version()` = latest over all branches.
- `crates/client/src/variants.rs`; conversation in `docs/core/clients.md` §8 is replayed by `tests/guide.rs`.

Tests: `crates/kernel/tests/{variants,accepting,reverting,branch_rights,branch_files,crossings,workshop}.rs`, `lock_memory.rs`, `src/app/window_variants_tests.rs`, `crates/client/tests/branches.rs`. Costs: `cargo run --release -p kernel --example variant_cost`.
