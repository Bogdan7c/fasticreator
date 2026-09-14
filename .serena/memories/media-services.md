# Медиасервисы (шаг 05; правки шага 12)

План/статус: `docs/ui-readiness.md` (разделы 2, 3, 5.9, 5.16, 6, 8, 13, 13.1, 21). Код: `src/media/`, адаптер представления `src/app/presentation.rs`, первый настоящий потребитель — `src/app/import_flow.rs` и `src/library/` (`mem:library-media`).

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
- `MediaIntent::replaces` вытесняет только прежний кадр превью. `begin_session` растёт на замене проекта и отменяет прежние запросы с `SessionReplaced`.
- Отмена только просит: подтверждение приходит событием `Cancelled`.
- **Шаг 12: разбор идёт по пути файла, а не по `MediaId`** — `MediaIntent::AnalyzeSource { path: MediaPath }`, ответ `MediaEvent::SourceAnalyzed { request, path, report }`. Причина: до подтверждённого разбора источника в документе ещё нет, поэтому идентификатора у него тоже нет; расширение файла не выдаётся за подтверждённый кодек, имя — за длительность.
- Правило синтетики мока описано в шапке `src/media/mock.rs`: расширение из `MOCK_AUDIO_EXTENSIONS` даёт звук, остальные имена — видео; длительность считается из имени файла детерминированно (`MOCK_MIN_SECONDS` плюс сумма байтов модуло `MOCK_MAX_SPREAD_SECS`). Одинаковые имена дают одинаковый ответ, разные — разный. Отказ разбора объявляется сценарием, а не именем файла.

## Приложение и библиотека

- `EditorApp` владеет `media: MediaService`, `frames: FramePresentation`, буферами `media_events` и `probe_batch`, очередью `imports: ImportQueue`.
- `pump_media` каждый кадр: `start_queued_probes` (порция разбора), `set_document`, `pump_into`, `follow_import_event` и `follow_media_event`; пока `imports.has_work()`, просит следующий кадр.
- Успешный разбор становится источником документа командой `AddMediaSource`. Отказ команды возвращает строку в очередь (`ImportQueue::requeue_after_probe`); отказ разбора оставляет строку с причиной и повтором (`mark_failed` / `retry`).
- `replace_document` сбрасывает очередь импорта и выделение библиотеки вместе с началом новой сессии.
- `analysis_availability(&MediaService)` — доступность кнопки ввоза файлов по разделу `SourceAnalysis`, причина уходит в подсказку и доступное имя.

## Сборка

- Метка `#[cfg_attr(not(test), allow(dead_code))] mod media;` снята: у контракта появился настоящий потребитель (импорт и библиотека).

## Тесты

- `src/media/tests/service.rs` — очередь, граница, вытеснение, устаревание по документу и сессии, отмена, отказ, прогресс задачи.
- `src/media/tests/mock.rs` — перестановка ответов по задержкам, различимость синтетических кадров, возможности, правило синтетики отчёта от имени файла, форма волны, транспорт.
- `src/app/media_tests.rs` — путь кадра до текстуры, уведомления, смена проекта, живучесть интерфейса при висящих запросах.
- `src/app/library_tests.rs` — путь импорта целиком (шаг 12).
