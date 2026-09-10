# Медиасервисы (шаг 05)

План/статус: `docs/ui-readiness.md` (разделы 2, 3, 5.9, 6, 8, 13, 14). Код: `src/media/`, адаптер представления `src/app/presentation.rs`.

## Что это

Граница между интерфейсом и медиаработой. Документ монтажа сюда не входит: запрос несёт только версию документа (`DocumentStamp`) и поколение сессии. Сегодня исполнитель — управляемый мок; настоящего декодирования нет.

## Модули

- `mod.rs` — границы модуля; реэкспорт того, чем пользуются приложение и интерфейс (остальное живёт внутри и станет видимым вместе с потребителем на шагах 12–17). Подмодули объявлены `pub(crate)`, чтобы тесты и будущие потребители могли импортировать точные пути.
- `capability.rs` — `MediaFeature` (6 разделов: `SourceAnalysis`, `Thumbnails`, `Waveform`, `PreviewFrames`, `Transport`, `LongTasks`; `COUNT`, `index()`), `UnavailableReason::{EngineMissing, NotImplemented}`, `Capability::{Supported, Unsupported(reason)}` + `is_supported()`, `MediaCapabilities` (6 полей, `of(feature)`, `with(feature, capability)`).
- `request.rs` — `RequestId`, `SessionGeneration` (`FIRST`, `next()`), `DocumentStamp` (`INITIAL`, `of(u64)`), `Actuality::{SessionOnly, SessionAndDocument}`, `TransportState`, `TaskWork`, `MediaIntent` (6 видов), `MediaRequest` (id + session + document + intent, конструктор `pub(super)` — ставит только служба).
- `event.rs` — `MediaEvent::{FrameReady, SourceAnalyzed, WaveformReady, TransportReady, Progress, TaskFinished, Failed, Cancelled}`, `MediaFailure::{SourceMissing, DecodeFailed, ProviderUnavailable}`, `CancelReason::{RequestedByUser, Superseded, SessionReplaced}`; `MediaEvent::request()`, `is_final()`.
- `frame.rs` — `FrameImage` (RGBA8 + размер, `buffer_bytes`, `new` с проверкой числа пикселей), `FrameImageError::{PixelCount, TooLarge}`. Никаких `egui::TextureId`.
- `payload.rs` — `SourceReport` (builder `of(kind, duration)` + `with_video(size)` / `with_audio()`), `Waveform`/`WaveformPeak`.
- `provider.rs` — `MediaClock` (`ZERO`, `from_secs`, `advanced(Duration)`, `reached(deadline)`) и трейт `MediaProvider { capabilities, submit, drain, cancel }`; все вызовы неблокирующие.
- `service.rs` — `MediaService`: `new(Box<dyn MediaProvider>)`, `capabilities()`, `set_document()`, `begin_session(now)`, `submit(intent, now) -> Result<RequestId, SubmitError>`, `cancel(RequestId, now)`, `pump_into(now, &mut Vec<MediaEvent>)`, `statistics()`. `IN_FLIGHT_CAPACITY = 32`, `SubmitError::{QueueFull{limit}, Unsupported(reason)}`, `CancelError::UnknownRequest`, `MediaStatistics { in_flight, stale_responses, discarded_responses }`.
- `mock.rs` — `MockScenario` (таблицы исходов и задержек по разделам; `with_outcome`, `with_latency`; `Default` = все разделы `Ready` с задержкой 30 мс, подтверждение отмены 10 мс, 4 шага прогресса), `MockOutcome::{Ready, Failed(reason), PendingForever}`, `MockMediaProvider::{new, with_capabilities}`.

## Инварианты

- Служебные поля запроса (id, поколение сессии, версия документа) ставит только `MediaService::submit`; снаружи их принести нельзя.
- Ответ применяется, только если он относится к текущей сессии; для `Actuality::SessionAndDocument` (кадр превью) — ещё и к текущей версии документа. Устаревший ответ отбрасывается и считается в `stale_responses`; ответ на вытесненный/снятый запрос — в `discarded_responses`.
- `MediaIntent::replaces` вытесняет только прежний кадр превью: у него актуален последний запрос. Вытеснение = `provider.cancel(id, Superseded)`, ответ не применяется.
- `begin_session` растёт на замене проекта: запросы прежней сессии отменяются с `SessionReplaced`, их ответы до нового проекта не доходят.
- Отмена только просит: `cancel` возвращает `Ok(())`, а подтверждение приходит событием `Cancelled` от исполнителя. Первый закрывающий ответ закрывает запрос (`Progress` — не закрывает).
- Очередь ограничена `IN_FLIGHT_CAPACITY`; сверх границы — `SubmitError::QueueFull`, недоступный раздел — `SubmitError::Unsupported(reason)`.
- `pump_into` не выделяет память на каждый кадр: буфер дренажа живёт в службе, а буфер событий кадра — в `EditorApp`.
- Кадр — доменные пиксели; `egui::TextureHandle` живёт только в `FramePresentation` (один текущий кадр, прежний освобождается при замене и при `clear()`).
- Мок честно обозначен: `simulated_frame` — заливка (красный канал = номер запроса, зелёный = секунда кадра, синий `0x40`), `simulated_report` выдуман (чётный `MediaId` — видео с 1920×1080, нечётный — звук; длительность 30 с), `simulated_waveform` — 16 точек по синусоиде.

## Приложение

- `EditorApp` владеет `media: MediaService`, `frames: FramePresentation`, буфером `media_events` и последними часами кадра `media_clock`.
- `compose` первым делом зовёт `pump_media`: часы из `ui.input(|i| i.time)`, `set_document(document_stamp())`, `pump_into`, применение событий.
- `follow_media_event`: `FrameReady` → `frames.present(ctx, at, document_stamp(), frame)`; остальное → `notices::media_event_text` (отказ и отмена по просьбе пользователя; вытеснение и смена проекта молчат).
- `replace_document(Project)` (пока `#[allow(dead_code)]`, потребитель — шаг 06): `controller.replace_document` + `media.begin_session(media_clock)` + `frames.clear()`.
- Запросов в живом окне никто не подаёт: потребители — шаги 12 (импорт/анализ) и 13 (превью и транспорт).

## Сборка

- `#[cfg_attr(not(test), allow(dead_code))] mod media;` в `src/main.rs`: контракт подготовлен целиком, а в сборке без тестов часть его ещё не вызывается. Метка снимается, когда шаг 13 подключит превью и транспорт.

## Тесты

- `src/media/tests/service.rs` — очередь, граница, вытеснение, устаревание по документу/сессии, отмена, отказ, прогресс задачи, запрос без ответа.
- `src/media/tests/mock.rs` — перестановка ответов по задержкам, различимость синтетических кадров и их размер, объявленные возможности, отчёт об источнике, форма волны, транспорт.
- `src/app/media_tests.rs` — путь кадра до текстуры (через `textures_delta`), уведомления об отказе и отмене, смена проекта, живучесть интерфейса при висящих запросах, неизменность документа.
