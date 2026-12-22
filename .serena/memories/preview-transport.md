> HISTORICAL (before the December 2026 FFmpeg engine). The code described here was removed; current state: `mem:media-engine`, `mem:core`.

# Preview и transport (шаг 13)

Исторический legacy contract ниже описывает UI до S16. S15 уже реализовал ProjectClock/StreamingPlayback (`mem:playback-streaming`); S16 в работе переключает active app route. Старые утверждения о PlayerState как единственном clock owner не являются архитектурой нового route.

Статус и приёмка: `docs/ui-readiness.md` §5.17. Реализация: `src/app/preview.rs`, `src/ui/preview.rs`, `src/state/player.rs`, `src/media/request.rs`; UI-сквозные тесты — `src/app/media_tests.rs` и `src/app/preview_transport_tests.rs`.

## Ownership и границы

- `PlayerState` — единственный владелец requested playhead, `is_playing`, scrubbing, audio monitoring, viewport zoom и `PreviewStatus`. Любая кнопка, timecode и ruler возвращают `TransportAction`; `EditorApp::apply_transport_action` применяет его и при нужных командах отправляет `MediaIntent::Transport`.
- `PreviewPipeline` в `EditorApp` владеет pending `(RequestId, DocumentStamp, Time)` и отдельно successful/terminal target `(DocumentStamp, Time)`. Последнее исключает submit кадра в каждом UI frame после `FrameReady`; другая версия документа или requested time создаёт новый request.
- `preview_composition` читает проект снизу вверх (`tracks().iter().rev()`), включает только видимые Video/Text слои с активными полуоткрытыми клипами. Для медиа copy-ит `PreviewSource`, для текста — строку; `Clip::source_time_at` сохраняет speed/source offset. `selection` здесь запрещён.
- `FramePresentation` остаётся владельцем `TextureHandle`; `PreviewSurface` только занимает texture и shown time. Requested playhead и shown time показываются раздельно. `FrameImage::origin` доходит до surface, поэтому mock frame показывает обязательную метку `Simulated preview`. Mock pixels детерминированы immutable composition и `Time`; `RequestId` только коррелирует событие. Приёмка split читает RGBA-пиксель фактической загрузки `textures_delta` текущей preview texture и сравнивает split с несрезанным control на одном `t=2`, поэтому различие доказывает именно второй `ClipId`, а не время. CPU RGBA upload — текущая правда; реального decoder/compositor/zero-copy пока нет.
- При `is_playing` UI timeline вызывает `TimelineState::scroll_time_into_view`: playhead не уезжает за текущий видимый диапазон, не меняя время, zoom или ownership scroll viewport.

## Проект и время

- `ProjectSettings` хранит persisted `PreviewQuality::{Draft,Full}`; `FrameAspectPreset` задаёт размеры проекта. `project_file::{read,write,schema}` round-trip-ит quality.
- `format_timecode`/`parse_timecode` используют exact frame rate и NDF nominal FPS: 30000/1001 показывает 30-frame scale. Timecode input сначала определяет Enter и разбирает неизменённый draft; только затем без submit синхронизирует draft с playhead.
- Transport provider capability не изменяет `PreviewStatus`: submit error даёт transport-specific notice. `TransportReady` не перезаписывает UI playhead.

## Проверка

- `cargo test --all-targets`, `cargo check --all-targets`, `cargo fmt --check` — шаг 13: 482 tests, check/fmt clean. `app::preview_transport_tests` отдельно запускает реальный UI-frame для playback через split, `Loading`/`Seeking`, `Failed`/`Offline` и `NoFrame` с удержанием последней texture в gap.
- Нативный smoke: `cargo run -- --fixture clips-with-gaps` и `cargo run -- --fixture fractional-fps` запущены под X11; mock-only, поэтому это не визуальная проверка настоящего декодера.


## Шаг 21: финальная регрессия

`app::preview::sync_preview` перед submit сверяет каноническую active composition с `SaveFlow::unresolved_sources`. Missing visual source при Open даёт Offline, `PreviewPipeline::clear` снимает право pending response менять поверхность; gap/неактивный source не блокируется. Отсутствующий legacy path не признаётся offline сам по себе. UI transport в `ui/preview.rs` теперь existing `bar_with_pinned_right`: Fit/aspect pinned, остальное horizontal scroll; height ограничена available_height с нижним gap для timeline resize. `src/app/acceptance_tests/failures.rs` проверяет offline→gap→offline, rapid ruler seeks с late responses и wheel→Play→presentation на логических 800×426,67. Доказательства/ограничения и integration contract: `mem:final-ui-acceptance`.


## Ревью качества (2026-10-07)
- `PlayerState`: playhead/is_playing/playback_state/preview_status приватны; чтение через getters, запись только `observe_clock`, `observe_preview_status`, `mark_preview_*`, `reset_preview` (тесты: `place_playhead_for_tests`).
- `PlaybackBridge.deferred` теперь `VecDeque<TransportAction>` (порядок сохраняется, граница `MAX_DEFERRED_TRANSPORT_INTENTS=32`, переполнение — ошибка в notice). `transport` = `apply_view_action` один раз + `route_transport`; replay отложенных идёт через `route_transport` (view не применяется дважды). Тесты: `playback_bridge/deferred_tests.rs`.

## S16 — действующий путь (2026-10-06)
Исторический PreviewPipeline/MediaService transport путь выше больше не используется приложением. src/app/preview.rs forwarding -> app/playback_bridge -> StreamingPlayback/ProjectClock. UI buttons/timecode/ruler/keyboard используют один route. PlayerState не считает время и не применяет transport самостоятельно. Finite late FrameReady/TransportReady не меняют continuous surface. Presentation borrowed от original streaming owner; actual shown PTS отдельно requested position. Native progress требует repaint после панелей, если intent создал work/pending. Подробности mem:playback-ui и docs/engine-preparation/observed-ui.md. S17 done: semantic document-transition invalidation, paused rebuild/new frame, gesture Apply/Cancel/Undo/Redo/relink; no-op/marker/lock/save/selection не прерывают Play. API/tests в `mem:playback-invalidation`, docs/engine-preparation/playback-invalidation.md.
- Полоса плеера — `ui/preview/transport.rs`, что в ней помещается при узкой панели решает `transport_fit.rs`. Crop/Cancel/Apply стоят в шапке плеера (`CanvasPlacement.controls`): поверх кадра они закрывали ручку его угла.
