> Partly outdated: real provider is `crates/engine/src/provider.rs`; the mock is test-only. `LongTasks`/`LongTask`/`Progress` are gone (export has its own process). PreviewFrames/Transport no longer go through this boundary (see `mem:media-engine`).

# Медиасервисы (шаг 05; правки шага 12)

План/статус: `docs/ui-readiness.md` (разделы 2, 3, 5.9, 5.16, 6, 8, 13, 13.1, 21). Код: `crates/engine/src/media/`, адаптер представления `src/app/presentation.rs`, первый настоящий потребитель — `src/app/import_flow.rs` и `src/library/` (`mem:library-media`).

## Что это

Граница между интерфейсом и медиаработой. Документ монтажа сюда не входит: запрос несёт только версию документа (`DocumentStamp`) и поколение сессии. Сегодня исполнитель — управляемый мок; настоящего декодирования нет.

## Модули

- `mod.rs` — границы модуля; реэкспорт того, чем пользуются приложение, библиотека и интерфейс. Подмодули `pub(crate)`.
- `capability.rs` — `MediaFeature` (6 разделов: `SourceAnalysis`, `Thumbnails`, `Waveform`, `PreviewFrames`, `Transport`, `LongTasks`; `COUNT`, `index()`), `UnavailableReason::{EngineMissing, NotImplemented}`, `Capability::{Supported, Unsupported}`, `MediaCapabilities` (`all_supported`, `of`, `with`).
- `request.rs` — `RequestId` (плюс `of_test` под `#[cfg(test)]`), `SessionGeneration`, `DocumentStamp`, `Actuality`, `TransportState`, **`MediaPath`** (непустой путь материала: `new`, `as_str`, `file_name`) с `MediaPathError::Empty`, `TaskWork`, `MediaIntent` (6 видов), `MediaRequest` (id + session + document + intent, конструктор `pub(super)`).
- `event.rs` — `MediaEvent::{FrameReady, SourceAnalyzed, WaveformReady, TransportReady, Progress, TaskFinished, Failed, Cancelled}`, `MediaFailure`, `CancelReason`; `request()`, `is_final()`.
- `frame.rs` — `FrameImage` (RGBA8 + размер). Никаких `egui::TextureId`.
- `payload.rs` — `SourceReport` (builder `of(kind, duration)` + `with_video(size)` / `with_audio()`; `streams() -> MediaStreams` — мок у видео объявляет оба потока, у звука только волну), `Waveform`/`WaveformPeak`.
- `provider.rs` — `MediaClock` и трейт `MediaProvider { capabilities, submit, drain, cancel }`; вызовы неблокирующие.
- `service.rs` — `MediaService`: `new`, `capabilities`, `set_document`, `begin_session`, `submit`, `cancel`, `pump_into`, `statistics`. `IN_FLIGHT_CAPACITY = 32`, `SubmitError::{QueueFull{limit}, Unsupported(reason)}`, `CancelError::UnknownRequest`, `MediaStatistics`.
- `mock.rs` — `MockScenario` (`with_outcome`, `with_latency`), `MockOutcome::{Ready, Failed, PendingForever}`, `MockMediaProvider::{new, with_capabilities}`.

## Инварианты

- Служебные поля запроса (id, поколение сессии, версия документа) ставит только `MediaService::submit`.
- Ответ применяется, только если он относится к текущей сессии; для `Actuality::SessionAndDocument` — ещё и к текущей версии документа.
- `MediaIntent::replaces` вытесняет прежний `PreviewFrame` и `Transport` того же вида: быстрый seek держит только последний intent. `begin_session` растёт на замене проекта и отменяет прежние запросы с `SessionReplaced`.
- Отмена только просит: подтверждение приходит событием `Cancelled`.
- **Шаг 12: разбор идёт по пути файла, а не по `MediaId`** — `MediaIntent::AnalyzeSource { path: MediaPath }`, ответ `MediaEvent::SourceAnalyzed { request, path, report }`. Причина: до подтверждённого разбора источника в документе ещё нет, поэтому идентификатора у него тоже нет; расширение файла не выдаётся за подтверждённый кодек, имя — за длительность.
- Правило синтетики мока описано в шапке `crates/engine/src/media/mock.rs`: расширение из `MOCK_AUDIO_EXTENSIONS` даёт звук, остальные имена — видео; длительность считается из имени файла детерминированно (`MOCK_MIN_SECONDS` плюс сумма байтов модуло `MOCK_MAX_SPREAD_SECS`). Одинаковые имена дают одинаковый ответ, разные — разный. Отказ разбора объявляется сценарием, а не именем файла.

## Приложение и библиотека

- `EditorApp` владеет `media: MediaService`, `frames: FramePresentation`, буферами `media_events` и `probe_batch`, очередью `imports: ImportQueue`.
- `pump_media` каждый кадр: `start_queued_probes` (порция разбора), `set_document`, `pump_into`, `follow_import_event` и `follow_media_event`; пока `imports.has_work()`, просит следующий кадр.
- Успешный разбор становится источником документа командой `AddMediaSource`. `SourceReport::frame_size()` переносится через `MediaSourceSpec` в optional `MediaSource::frame_size()` и сериализуется как `SourceFile.frame_size`; отсутствие поля сохраняет совместимость со старыми проектами. Отказ команды возвращает строку в очередь (`ImportQueue::requeue_after_probe`); отказ разбора оставляет строку с причиной и повтором (`mark_failed` / `retry`).
- `replace_document` сбрасывает очередь импорта и выделение библиотеки вместе с началом новой сессии.
- `analysis_availability(&MediaService)` — доступность кнопки ввоза файлов по разделу `SourceAnalysis`, причина уходит в подсказку и доступное имя.

## Сборка

- Метка `#[cfg_attr(not(test), allow(dead_code))] mod media;` снята: у контракта появился настоящий потребитель (импорт и библиотека).

## Тесты

- `crates/engine/src/media/tests/service.rs` — очередь, граница, вытеснение, устаревание по документу и сессии, отмена, отказ, прогресс задачи.
- `crates/engine/src/media/tests/mock.rs` — перестановка ответов по задержкам, различимость синтетических кадров, возможности, правило синтетики отчёта от имени файла, форма волны, транспорт.
- `src/app/media_tests.rs` — путь кадра до текстуры, уведомления, смена проекта, живучесть интерфейса при висящих запросах.
- `src/app/library_tests.rs` — путь импорта целиком (шаг 12).

## Шаг 13: preview и transport

- `MediaIntent::PreviewFrame` теперь несёт immutable `PreviewComposition` из `PreviewLayer { clip, content, source_time, transform }`; `PreviewContent` хранит готовый media source или text, поэтому provider не видит `Project` и `selection`. `quality` и target frame size приходят из `ProjectSettings`.
- `MediaIntent::Transport` несёт requested `at`, `TransportState` и `monitor_audio`. `MediaIntent::replaces` coalesces и PreviewFrame, и Transport: быстрый seek оставляет только последний intent.
- `MediaEvent::TransportReady` возвращает monitor-audio state, но не владеет UI playhead: authoritative requested playhead остаётся у `PlayerState`.
- `src/app/preview.rs` владеет `PreviewPipeline`: latest `RequestId` gate плюс отдельный `(DocumentStamp, Time)` target. После `Ready` такой же target не re-submit; terminal failure снимает pending, сохраняет target и ждёт нового user/document target вместо бесконечного retry.
- `FramePresentation` остаётся единственным владельцем egui texture; путь сейчас CPU RGBA `FrameImage → ColorImage → TextureHandle`, zero-copy и реальный decoder отсутствуют. `mock::simulated_frame` зависит от composition marker и `Time`, но не от `RequestId`; тест `request_identifier_does_not_change_synthetic_preview_pixels` закрепляет это.
- Ключевые приёмочные тесты: `app::media_tests::{ready_preview_target_is_not_requeued, split_second_clip_and_latest_seek_reach_preview_without_selection, unavailable_transport_does_not_mark_ready_preview_offline, project_preview_settings_control_the_rendered_frame}`; `app::preview_transport_tests::{playback_crosses_split_boundary_and_presents_the_second_clip, pending_preview_states_are_drawn_in_the_real_surface, failed_and_offline_preview_states_are_drawn_in_the_real_surface, preview_gap_keeps_the_presented_texture_with_a_no_frame_label}` запускают тот же UI frame для playback и terminal preview states.

## Шаг 13: library media presentation

- `FrameImage` несёт `FrameOrigin::{Decoded, Simulated}`. Preview и library thumbnail показывают `Simulated` явно; UI не гадает по пикселям.
- `src/app/library_media.rs` владеет `LibraryMediaPresentation`: `RequestId → {Thumbnail, Waveform}(MediaId)`, bounded texture cache и waveform payload. `LayoutConfig::library_thumbnail_long_edge` задаёт верхнюю сторону request geometry; aspect source сохраняется.
- `ResolvedMediaSource` — owned provider snapshot: `MediaId`, `Option<MediaPath>` and optional intrinsic video `FrameSize`; `with_asset_path(MediaPath)` makes an empty or whitespace-only path unrepresentable, while `with_video_frame_size(FrameSize)` never takes an untyped `Option`.
- `EditorApp::sync_library_media` подаёт `Thumbnail { source, at: Time::ZERO }` только video source и `Waveform { source, range: 0..duration }` только audio source. `source` снимок строится из `MediaSource`, поэтому настоящий provider получит путь и intrinsic geometry без доступа к `Project`; любой pending library request поддерживает repaint независимо от preview.
- `app::provider_route_tests::library_thumbnail_request_carries_resolved_source_metadata_to_provider` запускает UI `sync_library_media` с recording `MediaProvider`, захватывает переданный `MediaRequest` и проверяет `Thumbnail.source` path/geometry. Он вынесен из большого `media_tests.rs`, потому что provider boundary — самостоятельный invariant. `app::library_media::tests::{resolved_thumbnail_source_keeps_path_and_intrinsic_geometry, legacy_thumbnail_source_keeps_unknown_metadata_absent}` дополнительно закрепляют чистое преобразование для подтверждённой и отсутствующей metadata.
- Terminal mismatch вида/payload, `Failed` и `Cancelled` закрывают request как unavailable; ответ source, удалённого до прихода события, только `discard_request` без unavailable. Поэтому Undo с тем же `MediaId` отправляет свежий request.
- UI потребляет только `ui::left_library::{LibraryVisual, LibraryVisuals}`; cache adapter реализует этот narrow contract, а панель не зависит от `app` типа. Tests cover actual texture mesh, waveform line segments, portrait fitting, malformed terminal events and delete→response absent→Undo retry.


## S16 актуальное дополнение
S16: app больше не отправляет finite PreviewPipeline/transport задачи. Finite MediaService остаётся для library/media tasks; FrameReady может обновлять только library, TransportReady legacy игнорируется. Continuous surface принадлежит app/playback_bridge и borrowed streaming consumer. Late finite preview не может overwrite surface; acceptance ruler regression проверяет это.
