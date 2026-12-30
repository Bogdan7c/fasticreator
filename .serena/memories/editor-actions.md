# Editor actions and input routing (step 19, 2026-09-15)

## Ownership and routes
- `src/app/editor_actions.rs` owns only high-level requests and raw egui shortcut collection. `EditorApp::invoke_editor_action` is the one application route for Save/Open, history, transport, selection clipboard and timeline scale; it checks one `Availability` before calling the existing state, save flow, controller or timeline planner. It must never mutate `Project` directly.
- `EditorController` remains the only ordinary document mutation point. New `EditorCommand::PasteClipFragment` reports `DocumentChange::ClipsPasted`; app updates selection from the returned fresh IDs.
- `ui/timeline/split.rs` owns the shared linked-split planner. Tool-click, Ctrl+B and the context-menu entry resolve their `ClipId` independently but receive the same atomic group or refusal. Delete likewise uses the ripple/link planner; context calls never form a second montage rule. `TimelineAction::Document` is unwrapped only at this UI boundary.
- What Delete, Backspace and Shift+Delete remove has one owner: `UiState::last_choice()` (`src/state/last_choice.rs`, enum `LastChoice`). Every choice of anything goes through a `UiState` method (`select_clip`, `choose_keys`, `choose_pin`, `edit_mask`, `choose_card`, …), which records it as the last one; the choosing methods of the desks are `pub(super)`, so the window cannot call them. A press that chooses nothing (ruler, empty panel, player buttons) does not change the target. A dropped, undone or vanished choice leaves `Nothing`, never the former choice (`settle_choice` in `src/app/choice_trace.rs`, run every frame and around every command; another variant, montage or project forgets it, a range remembered by a montage comes back unchosen). Things without an own number (a path point is an index, a keyframe is a time) are followed by a trace of the clip or path as it was when chosen: `Clip::keeps_key`, `PenPath::keeps_point`; a neighbour in the same place ends the choice. Only the person's own exit from a part (Escape or Done of a mask, pins, a track; closing a table) returns to the clips (`step_out`). What came by itself does not take the target: `card_became` renames only the chosen import row, `offer_card` waits for an empty choice, `show_tracked` records nothing. Undo of a deletion selects the returned clips and puts out what was lit before (`select_returned`). A new kind of choice starts with a `LastChoice` variant: `src/app/delete_desk.rs` (`delete_chosen`, `why_not_cut`, `why_not_copied`) and the table in `src/app/delete_tests.rs` (every pair "chose A, then B, Delete") and `src/app/delete_tests/elsewhere.rs` (chose A, A was removed or shifted by another road, or the place changed, Delete erases nothing) do not compile without it; `no_desk_chooses_behind_the_owner` fails on a public choosing method of a desk. Clicks: `src/app/last_choice_tests.rs`. Cut, Copy and Duplicate take one list, `taken_clips()` (selection plus linked partners when linkage is on), the same list that is deleted. Cut needs `Clips` last; Copy and Duplicate also accept a part inside the selected clip.
- `KeyboardOwner` (Editor / TextField / Table / Dialog) decides which table entries still work: typing leaves only file commands and Quit, a dialog leaves only Quit. While a table covers the timeline (`Table`) montage edits are off, and playback, undo, Settings, file commands and Delete work: Delete removes what is chosen in the library or on the picture and says why it cannot touch the covered tracks. Notes take the edit keys only while they are the last choice and their grid is on the screen (`edit_selected_notes`; `NoteDesk::is_drawn` is set by the code that paints it). A file command pressed while typing first takes focus from the field and runs one frame later (`actions_after_typing`), so the typed value is in the saved file. Escape first closes an egui popup, then modal code closes its own top modal/cancels, before gesture cancellation can run.

## Clipboard model
- `Project::copy_clip_fragment` / `paste_clip_fragment` in `model/project/clipboard.rs` own Copy/Paste semantics; the UI gets an opaque `ClipClipboard`, not mutable model clips.
- Paste stages a cloned project and commits it only after all placement/lock checks pass. New clip IDs and effect IDs are allocated. A copied link group gets a fresh group only when at least two of its members were copied; an orphaned copied member becomes unlinked. No OS clipboard or media-payload copying is involved.
- `ClipOpError::{ClipboardEmpty, TimelineOutOfRange}` preserve unavailable-paste and exact-time overflow errors rather than misreporting them as another condition.

## UI and validation
- `ui/shortcuts.rs` is a keyboard-reference modal; top-bar action opens it. Context/menu controls retain their accessibility labels through the existing control layer.
- App acceptance tests cover a Delete action vs keyboard equivalence, paste after its source deletion, text/modal shortcut isolation, and right-click selection of an unselected clip. Model tests cover fresh IDs/link remap and atomic paste on a locked destination.
- Current verification: `cargo test --all-targets -q` = 552 passed; `cargo check --all-targets`, `cargo fmt --check`, and `git diff --check` clean.

## Paste and duplicate (2026-12)

- `Project::paste_clip_fragment` takes `LinkPolicy`: an occupied spot on the main track is opened with `open_space` (same as Insert), clips of other tracks go to `Project::free_place` when their track is gone or busy. Only a locked home track refuses.
- `EditorApp::paste_fragment` is the single entry for Paste and Duplicate; Paste moves the playhead to the end, Duplicate leaves the clipboard untouched.
- `ui::preview::transport_fit` decides which transport buttons stay in a narrow player.

## Autosave (2026-12)

- The choice lives in `WorkspaceSettings::autosave` (on by default, every 30 s, limits 5–600 s). The period is counted by `session::project::Scribe` in its own thread, so a window that gets no frames saves too.
- Menu switches are painted with `chrome::paint_switch`; the row owns the click.

## Transition selection (2026-12)

- `ClipSelection` holds either clips or one transition, never both. Delete, the inspector and library tiles act on the selected transition.
- `editor::transition_edit` builds remove/resize commands for a transition together with the one on the linked sound cut (`Project::transition_with_partner`). Do not send `RemoveTransition`/`SetTransitionDuration` directly from UI.
- egui built-ins are switched off in `EditorApp::ensure_theme`: `zoom_with_keyboard` (scaled the whole UI) and `quit_shortcuts` (sent `ViewportCommand::Close` past the save question). The shell exits only when `EditorApp::close_is_confirmed()`.
- `NumberField` keeps a draft per field; when focus was taken before the field is drawn, `finish_abandoned_draft` accepts the draft, and drops it after Escape or if it is old.
