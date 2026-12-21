> HISTORICAL: notes up to October 2026, before the FFmpeg engine. Current state: `mem:core`.

# Fasticut

Rust/egui desktop editor whose UI is a static visual copy of CapCut desktop (not a brand clone: app name stays Fasticut).

Plan and current status live in `docs/ui-readiness.md` (21-step plan, boundaries, baseline commands/warnings, known limitations, open decisions). Update it after each step. Steps 01–19 are done. Step 21 synthetic UI acceptance is recorded in `mem:final-ui-acceptance`, `docs/ui-final-acceptance.md` and `docs/fastiplayer-ui-integration.md` (587 tests, native size/UI-zoom snapshots, fixed missing-source preview and narrow transport overflow). Full step-20 performance acceptance remains separate; real GPU/zero-copy/decode/compositing/encoding and full CapCut parity are not claimed. Step 18 export/background-task and relink boundaries live in `mem:export-background-tasks`. Step 14 adds editor canvas transforms/crop as an egui-only preview overlay; step 15 replaces the tab/primary-clip inspector with a fresh read-only contextual selection view, capability intersection, atomic mixed edits, section-local reset and a typed text-content command. Inspector ownership and limitations are in `mem:contextual-inspector`; preview/transport boundaries and verification are in `mem:preview-transport`; canvas ownership, mapping and gesture semantics are in `mem:canvas-transforms`.

Document model details (types, invariants, per-module API): `mem:document-model`. History, gestures, savepoint and the UI action route: `mem:editor-history`. Control-layer contract and the numeric field: `mem:conventions` (section "Input control rules"). Workspace layout ownership: `mem:workspace-layout`. Timeline input, snapping, magnet, links and markers: `mem:timeline-interaction`, `mem:snapping-links-markers`. Library cards, import queue and the media drop receiver: `mem:library-media`. Media contract and mock: `mem:media-services`.

Source map:
- `src/main.rs` — native window (decorations off, custom title bar), `--fixture`/`--window WxH`/`--workspace <file>`/`--list-fixtures` parsed into `model::fixtures::RunRequest`/`CliRequest`, `EditorApp::start(config, run)`, declares modules (`mod library;` present, `mod backend;` gone).
- `src/app/` — `mod.rs` holds `EditorApp` (config, `UiState`, `EditorController`, `ImportQueue`, `MediaService`, `FramePresentation`, `LibraryMediaPresentation`, `SaveFlow`, `Workspace`; `compose(&mut Ui)` draws the whole frame for both the window and headless tests; action methods execute typed intents). `preview.rs` owns selection-independent preview/transport gating; `library_media.rs` owns bounded thumbnail/waveform cache, request routing and retry semantics for an Undo-restored `MediaId`; `media_tests.rs` covers media routes, while `preview_transport_tests.rs` covers real UI-frame playback/status acceptance.
- `src/library/` — media library: `tab.rs` (tabs/sections), `card.rs` (`CardKey`/`CardState`/`CardEntry`, `collect_cards`, `resolve_card`), `import.rs` (`ImportQueue`), `query.rs` (`LibraryQuery`, filter/sort/view), `drag.rs` (`DraggedMedia`).
- `src/ui/left_library/` — panel: `mod.rs`, `actions.rs` (`LibraryAction`), `cards.rs`.
- `src/ui/timeline/drop_media.rs` — media drop receiver with preview and insert command.
- `src/workspace/` — layout settings owner (TOML fields, `UiScale`, `PanelId`, `PanelPlan`, `WorkspaceStore`).
- `src/atomic_file.rs` — one atomic byte-level file replace shared by project and workspace files.
- `src/editor/` — the single mutation point: `command.rs`, `controller.rs`, `outcome.rs`, `error.rs`, `history.rs`, `savepoint.rs`, `gesture.rs`, `action.rs`.
- `src/project_file/` — versioned project file + `src/app/save_flow.rs`, `save_worker.rs`, `picker.rs`, `src/ui/file_menu.rs`, `src/ui/confirm.rs`.
- `src/media/` — media service boundary (egui-free) + mock; `src/app/import_flow.rs` — import flow; `src/app/presentation.rs` owns egui textures.
- `src/model/` — `project/` (`mod.rs` read API, `editing.rs` owner commands, `sources.rs` media sources, `placement.rs` placement plans, `link.rs`, `ripple.rs`, `restore.rs`, `tests.rs`), `ids`, `marker`, `time`, `rational`, `settings`, `media`, `clip_style`, `error`, `fixtures/`.
- `src/config.rs` — theme colors, `LayoutConfig`, `TIMELINE_SNAP_THRESHOLD_PX`. Frame size and fps belong to `ProjectSettings`.
- `src/ui/` — `top_bar`, `preview` (including `preview/canvas.rs` for project↔viewport mapping, hit testing and painter-only overlays), `inspector.rs` (thin entry) plus `inspector/{selection_view,sections}.rs` (fresh contextual property view and UI actions), `timeline/`, `status_bar`, `layout_menu`, `window_frame`, `notices`.
- `src/timeline/` — window-free timeline geometry: `view.rs`, `ruler.rs`, `layout.rs`, `scrollbar.rs`, `snap.rs`.
- `src/widgets/` — `control`, `number_field`, `chrome`, `menu`, `overflow`, `clip`, `icons`, `timeline_icons`; obsolete selected-clip `scene` preview was removed in step 13.
- `src/state/` — `UiState` sub-states per zone + `selection`, `drag`, `marker`, `library`, `canvas` (temporary transform/crop gesture state).

Boundaries:
- Demo data is created only in `src/model/fixtures/`; panels receive data as parameters and never build demo content while drawing.
- The document is owned by `EditorController`; `document()` is read-only and there is no `&mut Project` escape hatch. Panels return typed actions; only `EditorApp::apply_actions`/`apply_timeline_actions`/`apply_library_actions` call the controller. A second entry point exists only for whole documents from outside: `Project::restore` (project file).
- Library cards are a **view** on material: a card key is `CardKey::Source(MediaId)` or `CardKey::Import(ImportId)`. `AssetCard`/`LibraryCatalog`/`model/fixtures/catalogs.rs`/`EditorBackend` were deleted in step 12.
- Unfinished imports live in `ImportQueue` inside `EditorApp`, never in the document or the project file. Only a confirmed `SourceReport` becomes a `MediaSource` (command `AddMediaSource`).
- `SourceReport::frame_size()` becomes optional `MediaSource::frame_size()` through `MediaSourceSpec::with_video_frame_size`; it is persisted as optional `SourceFile.frame_size` and restored with `FrameSize` validation. A source without video rejects a present geometry (`ModelError::FrameSizeWithoutVideo`); absent geometry is the legacy/manual-source state. Library thumbnail requests use this source geometry and fall back to project `frame_size` only when it is absent.
- `MediaIntent::{Thumbnail, Waveform}` receive `ResolvedMediaSource` — an owned `MediaId`/`Option<MediaPath>`/intrinsic video geometry snapshot — so a real provider has opening metadata but never reads `Project`; a present path is type-checked before entering the request, while `library_media` preserves absent legacy metadata without inventing a path or geometry. `app::provider_route_tests::library_thumbnail_request_carries_resolved_source_metadata_to_provider` observes the actual UI sync → service → recording provider `MediaRequest`, preventing a regression to `ResolvedMediaSource::new(media)`.
- Source removal policy is typed (`MediaRemovalPolicy::RefuseWhenInUse`) and checked by `Project::plan_media_removal`; the command carries the policy.
- History, savepoint and the active gesture live inside the controller, never in UI state or in the project file.
- Save status lives in the controller (`SaveState`), the project path in `app::save_flow::SaveFlow`; layout state lives in `workspace::Workspace` and `~/.config/fasticut/workspace.toml`.
- Media services are a contract plus controllable mock. `app::preview::PreviewPipeline` resolves an immutable visual composition from project/time only; `FramePresentation` owns the resulting egui texture. `selection` never determines the preview frame; real decode/composite/zero-copy remain absent.
- Control availability and keyboard focus belong to the control layer: a panel passes `Availability` (with reason) and the control blocks input itself.
- Layout changes go only through `LayoutAction`/`WorkspaceAction`.
- Visible timeline range is presentation: `state::timeline::TimelineState` (+ `frozen_scale` while a gesture is open) and `TimelineView`; all time↔pixel maths lives in `timeline::*`; snapping in `timeline::snap`.
- Linked clips are explicit document data (`Clip::link`); the main-track magnet is a read-only plan (`model::project::ripple`).

Invariants:
- No CapCut trademark in UI strings (test in `config`).
- Identifiers in English; comments in Russian; visible labels English to match CapCut desktop.
- Widgets are painter-drawn; avoid stock egui buttons for chrome (stock `TextEdit` inside a drawn field is allowed).
- Control state is typed and its marks are independent: phase, model mark, availability (with reason), keyboard focus.
- The center zone never gets a zero or negative size; a panel's content must not widen the panel.
- Library: a different tab, a different filter or an empty search must never reassign the selected card (selection is by value, not by list position). A source without a path is **not** offline by itself — unavailability comes from `SaveFlow::unresolved_sources()`.
- Import order: file path → analysis → confirmed report → document source. The file extension is never presented as a confirmed codec, the name never as a duration. The report's streams become `MediaSource.streams`; a clip fixes its chosen stream (`Clip.stream`), which must exist in the source (`StreamNotInSource`) and defines the clip's material kind for track checks. The project file persists the clip stream (media clips only — a text clip claims none); a legacy file without it derives the stream from the source's primary kind (the old format knew one stream per source), so a legacy wrong-kind track keeps the old `TrackKindMismatch` reason. A source without any stream is rejected (`ModelError::EmptyStreams`). The drop takes the source's primary stream (`source.kind()`).
- Inserting a clip from the UI (`EditorCommand::InsertClip` → `Project::insert_clip_checked`) rejects overlap on the main track; `Project::add_clip` (fixtures, project file, rule tests) does not check placement.
- Default dataset `demo` keeps the reference look; all `docs/baseline/*.png` were re-captured in step 12 because the library zone changed by design.
- A clip's media kind must match the track kind; text clips live only on text tracks.
- One gesture = one history entry; `No-op` changes never create an entry; a new change after undo clears redo; history is capped at 64 entries.
- Snapping threshold is measured in screen points and converted through `TimelineView`; the choice among nearby targets is deterministic.
- A linked group always spans different tracks; a malformed file with two members on one track is rejected by `Project::restore`.
- With the magnet on, edits stay on one (main) track: a track change or a multi-track group move is refused, never half-applied.

Tests: `#[cfg(test)] mod tests` at the bottom of each file (or a `tests.rs`/`tests/` submodule). Acceptance lists: step 04 §5.8 through step 15 §5.19. Step 15 has 505 tests after adding contextual inspector acceptance; final `cargo test --all-targets`, `cargo check --all-targets` and `cargo fmt --check` must remain clean. Native X11 smoke ran through step 14 with `--fixture clips-with-gaps` and `--fixture fractional-fps`; the latter is the exact 30000/1001 fixture. Existing clippy baseline was not changed.

Baseline visual references: `docs/baseline/ui-<fixture>-1360x780.png` plus named sizes/scales. Helper `/tmp/shot.sh` parks the cursor via KWin and captures with `spectacle -b -n -a` (its fixture keys are demo, empty, clips-with-gaps, short-clips, mixed-media, vertical). Screenshots are only reproducible with the pointer parked away from the window.

See `mem:document-model`, `mem:editor-history`, `mem:editor-actions`, `mem:media-services`, `mem:library-media`, `mem:workspace-layout`, `mem:timeline-geometry`, `mem:timeline-interaction`, `mem:snapping-links-markers`, `mem:tech_stack`, `mem:conventions`, `mem:suggested_commands`, `mem:task_completion`.


## Шаг 16: keyframes (2026-09-15)

- Анимируемые значения принадлежат конкретному `Clip`: `model::keyframe::{ClipKeyframes, KeyframeTrack<f32>, KeyframeParameter}`. Время всегда clip-local (`0` — начало клипа); UI-состояние выбора/drag ключа остаётся в `state::timeline` и в файл не входит.
- Единственный evaluator — `Clip::evaluated_style_at(absolute_time)`. Его используют inspector, canvas overlay и `app::preview::preview_composition`; новых UI-реализаций hold/linear не создавать.
- Поддержаны только `Hold`/`Linear`; параметры `PositionX`, `PositionY`, `Scale`, `Rotation`, `Opacity`, `Volume`. Кривые и отдельный ScaleY пока вне контракта.


## Шаг 17: creative panels (2026-09-15)

- Творческие данные принадлежат документу: `Clip` содержит optional `TextPresentation` и ordered `EffectStack`; `Project` владеет `Transition` на конкретной clip-boundary. Их IDs (`EffectId`, `TransitionId`) выдаёт `IdAllocator`; UI не имеет mutable-доступа к этим полям.
- Model APIs живут в `src/model/project/creative.rs`: text-style, add/edit/enable/remove/reorder effect и add/edit/remove transition. Transition допускается только между двумя смежными clip одной дорожки, имеет ненулевую длительность не больше обоих клипов; `delete_clip` удаляет затронутые transitions; successful trim/split/move/speed очищают связи, потерявшие boundary.
- `EditorCommand` несёт typed creative intents, controller записывает их в обычную snapshot history. `project_file` сохраняет новые defaulted поля, поэтому legacy files по-прежнему читаются. Save/Open начинает новую history как и раньше; acceptance заменяет document через Open, затем редактирует открытый effect и отменяет именно post-open правку.
- Левые вкладки теперь ровно `Media, Audio, Text, Subtitles, Graphics, Effects, Transitions, Filters`. `library::creative` даёт отдельный typed provider catalog, capabilities и представимые Loading/Empty/Ready/Error/Unavailable; auto captions — лишь явно подписанный `AutoCaptionMock`.
- Test tint/monochrome/vignette/crossfade — сохранённые настройки с synthetic preview, не renderer execution. Unknown kind получает explicit unavailable; UI не утверждает `Applied successfully`.
- Проверки шага: `cargo test --all-targets` — 534 pass, `cargo check --all-targets` и `cargo fmt --check` clean; native `timeout 8s cargo run -- --fixture clips-with-gaps` запустил окно и был остановлен timeout.


## Виртуализация и сессионные ключи (работа шага 20)

Границы viewport, корректность интервалов при перекрытиях, ключи thumbnail/waveform при Undo/ветвлении истории и места регрессионных UI-тестов: `mem:viewport-caches`. Нагрузочная приёмка этапа целиком не считается завершённой только по исправлению этих регрессий.


## Значки (2026-10-01)
Значки с эталоном — таблицы штрихов в `crates/fasticut-ui/src/glyphs/`, рисуются маской покрытия; инструмент подгонки `tools/icon-fit`, статус по каждому значку `docs/icon-parity.md`, детали `mem:icon-glyphs`.

## Паритет CapCut 9.5: этап C (2026-10-01)

## Визуальная итерация после шага 21 (2026-09-30)
Подтверждённая область CapCut Desktop 9.2.0 улучшена, но полный визуальный паритет не подтверждён. Текущая таблица состояний: docs/visual-parity/README.md; discrepancy matrix: discrepancies.md. Shared painter primitives теперь в egui-only workspace crate crates/fasticut-ui. App config owns WidgetLayout/AppTheme; панели возвращают прежние typed actions, EditorController остаётся document/history/savepoint owner. 594 tests passed, 0 failed, 1 ignored (ручной генератор кандидатов), check/fmt/diff/build проходят. Native before/after: empty/demo × 4 размера × 3 UI zoom; системный scale 1. Decode/GPU/zero-copy/encoder отсутствуют.



## Название Fasticut (2026-10-04)
- Проект и GitHub: `Bogdan7c/fasticut`; локальная папка `/home/bogdan/projects/fasticut`. Cargo package/bin `fasticut`; egui-only crate `fasticut-ui` в `crates/fasticut-ui`, Rust imports `fasticut_ui`. Fastiplayer — отдельный будущий медиадвижок, не переименован.
- Новые проекты `.fcut`, header `fasticut-project`, version 1. Reader принимает также `opencut-project`, Open filter показывает `.ocut`; проверки версии/документа прежние. Workspace читает прежний `opencut/workspace.toml` только если нового файла `fasticut/workspace.toml` нет; пишет только новый. Подробнее `mem:project-file`, `mem:workspace-layout`.
- Проверять весь workspace: `cargo test --workspace --all-targets` (638 passed, 2 ignored), `cargo check --workspace --all-targets`, `cargo fmt --all --check`, `cargo build --workspace`. Raster suite проходит в native graphics environment; sandbox дал 1/7 pixel differences, пороги не менялись. UI crate tests теперь тоже компилируются (исправлены два отсутствовавших imports в glyphs tests).
- 34 raster goldens обновлены с новым branding после сравнения с pre-rename HEAD в одинаковом окружении: при 3% pixel tolerance изменения только в status footer. Исторические screenshots сохраняют своё старое содержимое; новые native demo/empty — `docs/branding/`. Правила генерации и запрет UPDATE_SNAPSHOTS прежние.


## Архитектурный чекап PlaybackPipeline (2026-10-04)
Текущая готовность, ограничения времени/PTS, lifecycle, backpressure и GPU, а также тесты приёмки: `mem:playback-pipeline-readiness`, `docs/playback-pipeline-readiness.md`. Замена mock не считается интеграцией полноценного playback. Версии graphics теперь совпадают: egui 0.36.2 / wgpu 30.0.1; исторический версионный блокер снят. Default rustc 1.97.1 ниже engine MSRV 1.99, но toolchain 1.99.0 уже установлен. Только аудит: 629 тестов без raster passed, check/fmt clean; production-код и Fastiplayer не менялись.


## Подготовка движка (2026-10-05)
S01 baseline/карта переноса завершён, production не менялся. Текущий progress: user/prep/STATUS.md; карта docs/engine-preparation/import-manifest.md; workflow/решения/evidence в `mem:engine-preparation`. S02–S03 и S03-fix/S03-fix-backend done; S04 owned PlaybackPlan done; S05 done; S06–S07 done; S09–S10 done; S11 done (см. `mem:playback-install`); S12–S30 pending (см. STATUS и mem:playback-plan). Исторический playback audit не означает реализацию утверждённой подготовки.


## Самостоятельный engine workspace — S03 (2026-10-05)
Root workspace26 members,7 excluded local replacements; Rust1.99.0 pinned toolchain и согласованная graphics matrix0.36.2/30.0.1/0.30.13. Default/all-features check/test/build/fmt pass, tests2696/2727. Independent cold-target offline gate с hidden original/donor pass. Runtime factories/shell/clock/lease интеграция ещё не сделана. S03-fix и отдельно согласованный S03-fix-backend done: standalone cros-codecs default62/backend123/VAAPI126pass(38hardware ignored), root all-features2727pass/26ignored, check/fmt pass. Test harness мигрирован на current frame/allocation/reset; generic backend-only C2 contract исправлен без изменения clock/lease ownership. S04 owned runtime PlaybackPlan выполнен: src/playback/plan, immutable visual/audio branches, existing read controller boundary, все validated montage values до recording consumer. Native editor tests623pass/2ignored, check/fmt pass. API/tests/evidence: mem:playback-plan, user/prep/sessions/S04.md. S05 выполнен: active instances/capabilities, см. обновление ниже; S06 выполнен (см. `mem:playback-time-seek`). Handoffs user/prep/sessions/S03-fix{,-backend}.md; adaptation hashes отдельно от immutable S02 provenance. Текущий статус mem:engine-preparation, user/prep/STATUS.md; handoff user/prep/sessions/S03.md. Исторические counts/двухчленный workspace выше не описывают текущую сборку.


## Подготовка движка S05 (2026-10-05)
S05 done: owned PlaybackPlan active visual/audio instances и typed capability report. Единственный evaluator модели переиспользован; общий PlaybackTrack::contributes_to_output owns eligibility. Владелец подтвердил: для audio только mute выключает звук, visibility не влияет. Visual output bottom-to-top; audio document order; отдельные ClipIds одного MediaId не объединяются. Execution capability и фактический FrameOrigin разделены; preparation runtime unavailable, swatch не означает applied effect. APIs/invariants/tests в mem:playback-plan, user/prep/sessions/S05.md, docs/engine-preparation/capability-matrix.md. Native editor630pass/2ignored, focused13pass, check/fmt/diff pass. S06 выполнен (см. `mem:playback-time-seek`); real decode/mix/composite/GPU acceptance не заявлены.


## S06 — typed time и seek (2026-10-05)
S06 done. Общие ProjectTime/SourceTime/ClipTimeMapping находятся в model::time::mapping; Clip::source_time_at делегирует единственную checked формулу, PlaybackClip::time_mapping отдаёт immutable mapping. FrameTimestamp/FrameCoverage и checked реальный media_core timebase — playback::time. SeekAcceptance — playback::seek; ownership/rounding/coverage/key/refusal/payload contracts см. `mem:playback-time-seek`. Spec docs/engine-preparation/time-and-seek.md, handoff user/prep/sessions/S06.md. Native editor638pass/2ignored, playback21pass; check/build/fmt/diff pass. Recording delivery не GPU proof; runtime/UI route не переключён. S07 выполнен: отдельный ProjectClock с monotonic transport/buffering/deadline, legacy UI пока не переключён. API/tests/evidence в `mem:playback-clock`, user/prep/sessions/S07.md. S08 выполнен (2026-10-06): общий fake audio output/ports/consumed sample clock/buffering. Contract docs/engine-preparation/audio-output.md, handoff user/prep/sessions/S08.md, `mem:playback-audio`. S09 выполнен (2026-10-06); S10 следующий. См. `mem:playback-external-clock`.


## S09 — external clock (2026-10-06)
Done. Neutral ExternalPresentationClock/mode in copied player-core, SourceClockBridge uses shared ProjectClock+canonical ClipTimeMapping. Selected position/projection/deadline/decode-ahead/wake; no competing standalone audio/monotonic master in editor mode. Dedicated bounded clock notification wakes worker without seek; external local rate rejected, EOF keeps source position, frozen/fatal clocks do not spin. API/invariants/tests/limitations in `mem:playback-external-clock`, docs/engine-preparation/external-clock.md, user/prep/sessions/S09.md. Native workspace default2748pass/23ignored and all-features2779pass/26ignored; checks/build/fmt/backend feature gates green. Engine703pass, new focused7+bridge4; unchanged raster goldens. Local divergence evidence S09/adaptation.json separate from immutable S02 provenance. No PCM routing/real factories/GPU render proof/UI migration; S10 not begun.


## S10 — continuous protocol (2026-10-06)
Done. src/playback/protocol owns typed commands/admission/events/snapshots/continuous frame correlation and controllable fake. Document identity/revision, plan generation, worker session, clip/media instance, S06 seek epoch distinct. Donor exact transport/seek receipts reused nonblocking and one-shot. Play ack/request refusal independent from frame EOF; stale/duplicate/unknown PTS rejected with payload returned. Worker lifecycle/capacity/shutdown contracts work without installed media. API/invariants/tests/limits in `mem:playback-protocol`, docs/engine-preparation/continuous-protocol.md, user/prep/sessions/S10.md. Playback60pass (15new); native editor677pass/2ignored; workspace check/package build/fmt/diff green, goldens unchanged. Recording delivery is not GPU rendering. Copied engine/MediaService/UI/clock unchanged; host staged install S11 выполнен отдельно (см. `mem:playback-install`); S12 следующий.


## S11 — staged install (2026-10-06)
Done. PlaybackAdapter in src/playback/adapter owns injected preparation/assembly and current source; explicit authorization plus matching Installed, never submit/Ready as install. CorePreparedSource uses production worker staged API and neutral CandidateResourceOwner; copied engine unchanged. Same-plan/plan supersession and cancellation retain ownership; replaced/retired installed owners handed to caller for S12 release/shutdown. Terminal buffered before control receipt, full failure stage preserved. APIs/invariants/limits in `mem:playback-install`, docs/engine-preparation/staged-install.md, user/prep/sessions/S11.md. 23new tests, playback83pass/native editor700pass/2ignored; workspace check/package build/fmt/diff green, unchanged goldens. Recording delivery, not GPU/real video decode. Real factories/UI/lifecycle/actual-work accounting not connected; S12 next, not begun.


## S12 lifecycle consumer (2026-10-06)
S12 implemented in src/playback/adapter/lifecycle; runtime PlaybackLifecycle retains replaced/retired original owners and drains release/physical shutdown without pending requests. Empty replacement stops shared output/clock; late frames return to original executor; original install request preserved. Intent boundaries replace direct adapter/executor field access. Outstanding leases remain explicit contract until S22, real worker join reused. See `mem:playback-lifecycle`, docs/engine-preparation/lifecycle.md and user/prep/sessions/S12.md. Prior S11 references to S12 as future describe the historical S11 handoff; S13 remains pending.


## S13 physical capacity/retry (2026-10-06)
S13 done; current ownership/API/tests in `mem:playback-capacity`, docs/engine-preparation/physical-capacity.md and user/prep/sessions/S13.md. SourceFactory::prepare now requires PhysicalWorkPermit held by actual owners until cleanup; Candidate/Installed/retiring preserve slot, receipt is not physical termination. Lifecycle::new returns Result and needs>=2 source-work slots. Latest source/transport/seek retry bounded, foreign/fatal handling explicit; Accepted seek changes stream epoch. snapshot.active includes noncancelling candidates; physical counters and terminal require actual permits drained. Playback109/native editor726pass2ignored; check/build/fmt/diff green, unchanged goldens. Real factories/GPU/unified wake not claimed. Earlier S13-pending notes describe historical handoffs; S14 next, not begun.


## S14 multi-source scheduler (2026-10-06)
S14 done. Fixed-plan ProjectScheduler in src/playback/scheduler/{mod,orchestration}.rs owns independent per-ClipId lifecycle, shared PhysicalCapacity/WorkerSessions and factory-provided SourceClockBridge/audio ports. APIs/invariants/limits/tests: `mem:playback-scheduler`, docs/engine-preparation/multi-source-scheduler.md, user/prep/sessions/S14.md. Adapter::with_shared_resources shares session allocator and physical slots; lifecycle::retire_sources retires one instance without stopping shared clock/output. ExternalClockObserver/ClockNotification supplies dedicated wake (Accepted/Absent/Full/Disconnected); monotonic advancement uses worker deadlines, audio consumption/state changes notify; host must notify_clock_changed for seek/epoch and separately issue exact seek. Retire fixed scheduler via retire_all_sources then tick/poll_cleanup(audio inputs) until is_drained; master stop belongs project owner. One-shot Ready authorization Full retains intent until explicit capacity wake. Ordered contributions preserve full creative plan and explicit errors; active rejected payloads keep S10 caller ownership, retired frames go original lifecycle owner. No worker reuse/prefetch/mix/composite/real factories/GPU/UI migration. 18new tests, playback127pass/native editor744pass2ignored; check/build/fmt/diff green, unchanged raster goldens. S15 pending; earlier S14-next notes are historical.


S14 final self-review: audio epoch change (including audio-clock seek) retires prior instances and recreates ports/workers after cleanup, because start_epoch destroys previous ports and no safe rebind contract exists. Master target preserved; shared physical budget includes old retiring owners. Added epoch regression test; final18new tests, playback127/native editor744pass2ignored. Final logs and source hashes in S14/validation.json.


## S15 — continuous streaming/deadlines (2026-10-06)
S15 выполнен. Реализован `StreamingPlayback` в src/playback/streaming и transport/return границы scheduler; документация и актуальные owners/API/invariants/tests — `mem:playback-streaming`, docs/engine-preparation/streaming-deadlines.md, user/prep/sessions/S15.md. Common clock -> continuous stream -> recording consumer: late/future selection, paused fractional seek, Full latest retry, truthful PTS/origin, audio freeze/reset recovery, audio-only control seek и original-owner release/clock-fault cleanup. 24new functional +1 gate; playback152/native editor769pass2ignored, check/build/fmt/diff green, unchanged goldens. UI остаётся legacy до S16, GPU/decode/device/mixer/compositor не заявлены. Следующий этап S16; автоматически не начинался. Исторические S15-pending handoff notes выше описывают состояние до реализации.


## S16 актуальное дополнение
S16 (2026-10-06) завершён: UI получает observed ProjectClock/StreamingPlayback через src/app/playback_bridge; самостоятельный UI tick удалён. Native/headless simulated frames доходят до texture/mesh; не real decoder/compositor. Подробности docs/engine-preparation/observed-ui.md, user/prep/sessions/S16.md, mem:playback-ui. S17 ещё pending.


## Актуальный playback route — S17 (2026-10-07)
S01–S17 engine preparation done; STATUS user/prep/STATUS.md. Historical PreviewPipeline/finite MediaService/PlayerState clocks выше не являются active app route: src/app/playback_bridge -> StreamingPlayback/ProjectClock -> continuous synthetic FramePresentation. Semantic invalidation после montage/Undo/Redo/gesture Apply+Cancel/relink: Pause/output stop, original-owner retire/drain, new generation/paused clock и frame на clamped позиции. Marker/lock/selection/save/no-op/unused library не прерывают Play; snapshots только на document transitions. Public comparison API и hooks — `mem:playback-invalidation`, `mem:playback-ui`, `mem:playback-plan`. One gesture one history entry сохранён. Native workspace2869pass/23ignored/editor783pass2ignored, check/build/fmt/diff pass; unchanged raster goldens pass native. Actual decoder/GPU/PCM/mixer/compositor/zero-copy не заявлены. S18 следующий, автоматически не начат.


## S18 done — egui boundary (2026-10-07)
Direct pinned egui imports replace eframe::egui. EditorApp::compose is pub(crate), shared full viewport root in src/app/root.rs restores legacy bounds over kittest outer margin8; compose_content is private single UI implementation. Eframe implementation isolated src/app/legacy_host.rs and retained for S19–S20; raster harness build_ui_state needs no eframe lifecycle/feature. Full platform/viewport/repaint/texture/shapes output belongs host, close approval stays SaveFlow. Details `mem:egui-boundary`; handoff user/prep/sessions/S18.md, evidence docs/engine-preparation/evidence/S18/validation.json. Native editor785pass0fail2ignored incl unchanged raster; workspace check/package build/fmt/diff/diagnostics pass. S19 pending; earlier S18-next notes historical.


## S19 done — native Linux host (2026-10-07)
Default main uses src/shell; FASTICUT_HOST=legacy temporary until S20/S21. Shared GPU created once; sole compose retained. Renderer::encode_frame / EncodedFrame::submit separates ready commands from actual SubmissionIndex receipt, no lease completion claim. Native resources MUST drop in ApplicationHandler::exiting before run_app destroys Wayland display: fixed confirmed clipboard shutdown SIGSEGV. Default native empty/demo UI + same-process1360x780->1280x720 resize + clean close proved; editor788unit+3process pass/3ignored, explicit native GPU1pass, renderer19pass; check/build/fmt/diff/diagnostics and unchanged raster pass. Current owners/APIs/tests/limitations `mem:native-shell`, docs/engine-preparation/native-shell.md, user/prep/sessions/S19.md, evidence/S19/validation.json. S20 pending, no automatic continuation. Full input/platform/save-close/wake/leases/media decode/PCM/zero-copy not claimed; strict donor NV12 startup requirement retained.


## S20 current update

Current S20 (2026-10-07) is done; S21 remains pending. Native-only host, semantic clipboard and save-close physical retirement implemented. Editor797 unit+4 integration pass; unchanged raster; workspace check/build pass; native clipboard/picker/window/close/zoom smoke pass. Read mem:native-shell, mem:project-file and user/prep/sessions/S20.md. Earlier S20-pending/legacy notes are historical.
