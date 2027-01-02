# Fasticreator

Rust/egui desktop video editor (Linux, Wayland, Radeon). Classic multi-track timeline with professional, Final-Cut-like functions. Real playback on FFmpeg 9.1 since December 2026.

Owner decisions (binding):
- Timeline mechanics stay classic (tracks, main track magnet); functions go towards professional editors.
- **GPU-first, CPU-orchestrated** (26.12.2026, AGENTS.md): mass work runs in the shader that uses its result, results stay in video memory, processor time per frame stays flat as the object count grows.
- Hardware zero-copy everywhere: frames never go to CPU memory, neither playback nor UI (thumbnails included).
- Export runs in a separate helper process (`mem:export-background-tasks`). Tests that encode can hang the GPU video block: never run them without asking the owner.
- `main` is the base branch. Risky or large work goes to its own branch, committed locally. Steps of an approved stage are merged and pushed right after the live check (AGENTS.md, Stage workflow); anything else only on request.
- **The process learns from every finding** (02.01.2027, AGENTS.md): a finding is fixed and teaches a general check; code that cannot be undone (saving, rights, devices) is read by a fresh Opus agent before the merge. Kinds of mistakes, reader's questions, journal: `docs/core/review-loop.md`.
- The whole project draws through raw Vulkan (`ash`, `crates/gpu`), no wgpu: the owner wants full control for future features.

## Map
- `crates/document`: `model` document, `editor` commands/history (single mutation point): `mem:document-model`, `mem:editor-history`.
- Montage functions, their owners and keys: `mem:editing-operations`.
- `crates/media-engine` decode/render/audio/playback; `crates/engine` bridge from document (plan, physics, export, cache, trials, black box owner; no window, no settings files): `mem:media-engine`. The program root re-exports it: `crate::engine::…`, `crate::export::…`, `crate::media::…`.
- `crates/engine/src/media` background file work boundary (analysis, thumbnails, waveform): `mem:media-services`; library and import: `mem:library-media`.
- `src/app` composes everything: `services.rs` builds the engine, `playback_bridge.rs` playback, `presentation.rs`/`filmstrip.rs` textures, `edit_operations.rs`/`creative_actions.rs` execute requests, `save_flow.rs` files (`mem:project-file`), `ending.rs` the end asked for by the system (`src/ending`, `mem:door`).
- `src/ui` panels return typed actions, never mutate the document. Control rules: `mem:conventions`. Inspector `mem:contextual-inspector`, canvas `mem:canvas-transforms`, layout `mem:workspace-layout`, timeline `mem:timeline-geometry`, `mem:timeline-interaction`, `mem:snapping-links-markers`, viewport caches `mem:viewport-caches`.
- `crates/gpu` Vulkan device, frame graph, canvas pool, window output; `src/painter` draws egui with it: `mem:gpu`. Picture effects and pass fusion: `mem:effects-fusion`. Knobs of any owner (description, value, limits, links), `crates/property`: `mem:properties`. Position as one knob, path in the frame, pivot: `mem:motion-path`. Entrances, exits and motions without keys (section Animate): `mem:motions`. Key panel, graph, springs, repeats, protected clip ends: `mem:curves`. Follow sound, links between knobs, recording by hand: `mem:ears-leads-recording`, motion blur: `mem:motion-blur`. Effect descriptions, `crates/effect-catalog`: `mem:effect-catalog`. Colour spaces, `crates/color`, highlights: `mem:color`. Scopes: `mem:scopes`.
- `crates/neural` neural networks on `crates/gpu` (voice cleanup first): `mem:neural`.
- Object tracking and things that follow objects: `mem:tracking`.
- Object masks (people and things cut out by networks): `mem:object-masks`.
- Stabilization of filmed clips: `mem:stabilization`.
- Noise removal, per-frame file copies (`CopyShelf`): `mem:noise`.
- Restore detail / upscale by networks, retouch order, waiting time: `mem:detail`.
- Smooth motion (frames drawn between real ones, motion blur): `mem:smooth-motion`.
- Settings of the program (registry, owner, file, rights, how to add one): `mem:settings`. Settings window, disk cache care, planned render cache: `mem:settings-cache`.
- Personal shelves (presets, curves, title styles, own effects, LUTs, templates, fonts), for the window, the service and other programs: `mem:shelves`.
- Compound clips (nested montages, `SequenceId`, `Material`): `mem:compound-clips`.
- Titles (letters, fonts, styles, typing on the frame): `mem:titles`.
- Shapes, drawing in the player, guides on the picture: `mem:shapes`.
- SVG drawings as graphics, repaint of a graphic, drawing by parts: `mem:svg-drawings`.
- Knobs shown outside, own values of every copy of a graphic: `mem:outside-knobs`.
- Parents, groups, plates that fit text, graphics: `mem:families`.
- Several looks (variants) of one graphic, seen vs stored document: `mem:looks`.
- Places, client view, answers of services, numbers, gesture and outcome of the document, several authors, disputes, merge, rules: `mem:document-places`.
- Names, schemas, refusals and readings for every client (`crates/operations`, `docs/core/language.json`): `mem:operations-language`.
- Frame formats (16:9, 9:16… of one montage), safe zones, shape of the exported file: `mem:formats`.
- Tables from files, ambiguous numbers, counter, charts, one clip or video per row (`crates/sheets`): `mem:tables`.
- User templates, moving a graphic between projects, own frame of a graphic, shifting ids: `mem:templates`.
- Formulas on knobs: language, bytecode, WGSL (`crates/formula`): `mem:formulas`.
- Text room, rows and columns, middle and length of a graphic: `mem:layout`.
- A clip as a mask for another one, puppet pins: `mem:mattes-pins`.
- A clip repeated many times (grid, circle, along or inside a shape), formulas per copy: `mem:copies`.
- Rigid bodies: falling letters, obstacles, forces, hits (`crates/physics`, `crates/engine/src/solids`): `mem:physics`.
- Particles, forces, the fixed-step clock and snapshots: `mem:simulations`.
- Building a project by a JavaScript scene script: `mem:scene-scripts`.
- Sound mix (volume line, tracks, mixer, limiter, meters) and the sound plan: `mem:sound`.
- Instruments, patterns, notes, tempo and key, sound nodes as clip effects, the note grid: `mem:instruments`.
- What clients of the kernel get from the engine (frame, sound, export job, black box): `mem:engine-ports`.
- Background services as kernel jobs, who may use the card now, how to add a service: `mem:works`.
- Working branches of a project, comparing, taking work, undoing the work of others: `mem:variants`.
- Other programs in the open project: SDK, channels, connectors, `--serve`, the Connections page: `mem:door`. What they see and ask of the window (place, playback, pointing at things; the selection is the person's own): `mem:window-door`.
- Voice recording (microphone, countdown, takes, sync): `mem:voice-recording`.
- Speed ramping (`SpeedCurve`, speed line on clips): `mem:speed-curves`.
- `src/shell` native window and shared GPU device: `mem:native-shell`, `mem:egui-boundary`.
- `crates/fasticreator-ui` painter primitives and icons: `mem:icon-glyphs`.
- 4.Core block (one core, many clients): plan and journal `docs/core/plan.md`, binding contracts `docs/core/contracts.md`, capability inventory `docs/core/coverage*` (checked by `tools/coverage_check.py`). Ready crates: `crates/trace` (event record, no std beyond threads), `crates/protocol` (messages), `crates/measure` (where letters and copies stand, shared by document and engine), `crates/document` (model, editor, project_file, atomic_file; `src/main.rs` re-exports them so `crate::model::…` still works; tests reach hidden mutators through `document::test_support::DirectEdits`, feature `test-support`), `crates/kernel` (`Hub`: clients, rights per connector, events with gaps, jobs, leases, receipts; the hub has no document, threads, clocks or locks inside; edit order recall → authorize → prepare → recall → confirm → publish → remember), `crates/recorder` (`FlightRecorder`: memory and disk sinks, triggers, incident package, `Story::explain`). `crates/sound` (sound graph, see `mem:sound`), `crates/engine` (module order `ENGINE_ORDER` in `tests/architecture/layers.rs`; fakes for other crates behind the feature `test-support`; the program tells it where the cache is: `cache_folder::choose_cache_home`, helpers `inherit_cache_home`). The session over the document: `mem:kernel-session`. recorder is wired (`crates/engine/src/black_box`), the window is a client of the session; the sound graph is not wired yet.
- Speed budgets: `tools/budgets` (Python, stdlib only) is the one tool that compares two release builds (A B B A blocks, Wilcoxon interval, verdict fine / exceeded / not proven), judges `journal_cost --json`, the idle service and several clients. Builds are made by `tools/budgets/build.sh before|after <folder>`; "before" is `dc0ddbf4` plus the test-only `before.patch`. `cost_tests/clock.rs` and `cost_tests/pictures.rs` of `engine` are compiled into the old tree as they are: call there only what the old engine had. Limits with reasons: `tools/budgets/limits.py`. How to read: `docs/core/budgets.md`.
- Rest: a program with nothing to do wakes at most once a second (all threads together), window and service. `src/disk_news` (`DiskNews` on `notify`, `Places`, `Looks`) is the only way to follow files and folders: news is a reason to look, `keep` before the look, never under a lock that `ring` takes. `keep` answers `Kept { heard, is_renewed }`: `heard` is `NotAll` on network, FUSE and unknown disks (`volume.rs`, list of magics), then `Looks` keeps the settling pace; `is_renewed` = look once more after it. A look says `Found::Change` when it met something unfinished, and the next look is soon. Tests pretend with `disk_news::deaf::Deaf::{remote,lost}`. No polling by a timer in new code. Checks: `tests/serve_quiet.rs`, `src/app/rest_tests.rs` (names the guilty thread), `docs/core/contracts.md` "Покой".
- A still frame must not walk the montage for every visible clip (`src/app/still_frame_tests.rs` counts `Track::clip` searches); menus build their rows only while open.
- One intent by hand, program, headless service and kernel gives the same result: `mem:equivalence`. A new command or action needs an intent there or a line in its `uncovered.txt`.
- Module directions inside `src` are enforced: `tests/architecture/{layers,crates,bypass}.rs`, exceptions only shrink. New module -> put it into `ORDER`; new crate -> `RULES`; new `#[ignore]` -> `tests/ignored.txt`.
- Refusal texts live in `src/refusal_words` (window and headless share them), user tool settings in `src/preferences`, speech of a montage in `crates/engine/src/spoken`, personal folders in `src/personal_home.rs`.
- Former names: OpenCut, Fasticut. Signatures `fasticut-project`/`opencut-project`, `.fcut`/`.ocut`, `.fcuttemplate` are read, never written; former personal folders are renamed at start and a symlink stays (`personal_home::adopt_former_folders`).
- Commands `mem:suggested_commands`, done criteria `mem:task_completion`, versions `mem:tech_stack`.

## Invariants
- Tracks go top to bottom; main track = last Video track; only it forbids overlaps. Titles are always created above video.
- A clip's stream must exist in its source and match the track kind. Sources without sound, without picture and still images are normal.
- Document change that does not affect output (markers, selection, names) must not touch playback.
- One gesture or command = one history entry; no-op creates none.
- File `.fcreator` (current version: `FORMAT_VERSION` in `crates/document/src/project_file`; the lowest that fits the content is written); new optional fields are written only when non-default, old `.fcut` and `.ocut` files stay readable.
- UI strings English, no third-party trademarks (test in `config`); code comments Russian for non-obvious logic.
- No buttons without an action.

Older step-by-step history: `mem:history/core-until-2026-10`. All `playback-*`, `engine-preparation`, `preview-transport`, `final-ui-acceptance` memories are historical.
- Black box in the program: `crates/engine/src/black_box/` (`BlackBox`, the only owner of the recorder), signals of trouble, `src/workspace/black_box*.rs` (`[black_box]`, only the owner may see it), page `src/ui/settings/diagnostics`, desk `src/app/black_box_desk.rs`. Stumbles of playback: `media-engine/src/playback/stumble.rs`. Events: `docs/core/events.md`, a new label needs its row there. Details: `mem:black-box`.
