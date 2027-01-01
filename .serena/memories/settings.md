# Settings of the program: one owner, one way (2026-12-28)

Binding contract: `docs/core/contracts.md` §8 "Настройки". For outside programs: `docs/core/clients.md`, "Настройки редактора". Window layout itself: `mem:workspace-layout`.

## Where things live
- `src/preferences/described.rs`: macro `described!`; `#[setting(choice()|place(PlaceUse)|owner_only(Why)|window()|section::<T>())]` + `.within/.on/.named/.one_of/.after_restart/.reined_by` on every field. A field without it does not compile. `kind.rs` value kinds and schema, `tree.rs` typed value <-> JSON tree.
- `src/workspace/settings.rs` `WorkspaceSettings` = choices of the person; `memory.rs` `WindowMemory` = how the window was left (panels, scopes, recent projects, note grid), never told outside; `registry.rs` the list built from both; `home.rs` `SettingsHome` the only owner, `home/keeper.rs` the thread that writes, looks at the file and tells clients; `store.rs` + `patch.rs` the file (written through `personal_file::rewrite`, shared with `mem:shelves`); `port.rs` `settings.{list,get,set,reset}`; `window.rs` `Workspace` = memory + the settings the window saw this frame; `words.rs` trouble with the file in words.
- Apply rule: window `src/app/settings_desk.rs::obey_settings` (called by `follow_settings` each frame, whoever made the change), service `src/serve/following.rs`. Engine ports ask `AsAsked` when they build a kit, so they do not wait for a frame.

## New setting
1. Field with a doc comment (these words go to people) and `#[setting(...)]` in its section, usual value in `Default`, limits as an associated const.
2. If something must happen when it changes: `obey_settings` (and `Following` when the service needs it). Nowhere else.
3. Window control calls `change_settings(|own| ...)`; `change_as_owner` elsewhere is caught by `tests/architecture/bypass.rs`. It signs with the window client and one operation per pointer gesture (`settings_signature`; the gesture is the button that started it, `src/app/settings_hand.rs`, so another button does not split it); `settings_changed` gathered from several operations of one client names the client only.
4. A row in `docs/core/coverage/*.jsonl` with its name in `settings` (`tools/coverage_check.py` reads names from the code). A closed one also goes to the list in the test `what_is_closed_is_named_here`.
5. In doubt choose the more closed audience: what opens access, writes or erases by itself, watches the person, or needs a warning is `owner_only`.

## Invariants
- A setting that changes how or how much the program computes (speed, memory, spare), not what comes out, gets `.engineering()` (on the field or the whole section): changing it from outside also needs `Right::Engineering`; test `only_the_course_of_computation_asks_for_the_engineering_right` in `registry.rs`.
- Settings are not the project: no history, no undo, no document revision. Own version, counted from the start of the program, grows only from changes of open settings.
- Nothing speaks about closed settings or about paths the client may not see: answers, events, refusals, journal. Refusals name the setting, never a value.
- Owner's silly number goes to the edge; a client gets `settings.out_of_range`. All or nothing.
- Only changed keys are written over what lies in the file now, under the file lock and with a check right before the replacement: comments, order and unknown keys survive. A damaged or newer file is never written. An unknown or impossible key is skipped and named, the rest works.
- A key that stands in the file changes in place, also back to the usual value; only a reset (`Wanted::Reset`) takes it out, and only the value the resetter saw (`Known::in_file`, `Change::is_about`): a newer choice of another program stays, nothing in the file means nothing to write. A link to a missing file is never replaced.
- The end: order of `mem:door` (refuse -> project -> settings -> shelves). `stop_accepting` (clients get `session.closing`, the last event is published), then `write_last`: one try, 3 s, after the project and when the window is gone; a failure goes to the terminal. Nothing unsaved is kept aside or brought back: it could undo a newer choice (decided 2026-12-28). `SettingsKeeper` writes nothing when dropped.
- `settings.*` actions belong to the program, not to the project: `Actions::is_about_project` is false, `seen` is ignored.
- A panel that edits a whole section hands over `Touched {shown, wanted}`, applied by `change_section`: only what the person touched changes.
- Clients of the engine ask how to compute at the moment of the request: `workspace::as_asked`, the same for the window and the service.
- One write per rest of the hand (`settings_write_delay`), never later than `settings_write_deadline`. Look and write never overlap (`turn_at_the_file`).
- Work already started keeps its settings (export snapshots).
- Outside names differ from the file for the flat old keys (`scale` -> `interface.scale`, `autosave` -> `project.autosave`...): see `.named(...)`.

## Tests
`src/app/door_tests/settings.rs` and `settings/at_the_window.rs` (real socket + live window), `src/app/ending_tests.rs` (window as a process), `tests/serve_settings.rs` (real processes, one file), `src/workspace/{home/tests,file_tests,tests}.rs`, `registry.rs`, `tests/guide.rs` (dialog `with the settings`). A window under test does not start the keeper thread: call `app.keep_settings()` when the test needs the file, the news or another program, and `shut_down()` + `settings_home()` + `write_last` when it needs the end.
- `SettingsKeeper` sleeps until news of the folder (`mem:core`, Rest), a deadline of a write, or `quiet_check_interval` (10 s; on a network disk the settling pace instead). `Known.looks` decides when to look; `DiskNews::keep` is called without any lock that `ring` takes.
