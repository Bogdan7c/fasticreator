# S13 — Physical capacity и latest target retry

> **Исторический документ.** Описывает этап до перехода на FFmpeg (декабрь 2026). Сейчас: [media-engine.md](../media-engine.md), [editing.md](../editing.md).

Единица лимита — **source-work slot**: одна подготовка, её worker с bounded
внутренним decode и связанные ресурсы. Composition root передаёт
`NonZeroUsize` в `PlaybackAdapter::new`. Runtime `PlaybackLifecycle::new`
возвращает `Result`: staged replacement требует минимум два слота одновременно
для старой и новой сессии. Нулевой лимит нельзя представить типом; единичный
лимит разрешён низкоуровневому adapter, но отвергается runtime lifecycle.

## Владельцы и переходы

`PhysicalCapacity` атомарно резервирует слот перед factory admission.
`PhysicalWorkPermit` имеет shared linear reservation: его клоны занимают один
слот, освобождение последнего клона уменьшает счётчик и вызывает `WakeHook`.
Резервирование доступно только adapter owner. Наблюдатель получает limit/occupied,
но не может освободить слот или подделать завершение.

Host удерживает permit в Candidate, переносит в InstalledSource и сохраняет
в retiring owner до release/join/empty drain/возврата leases. Таким образом
active + cancelling + retiring не превышают budget. `snapshot.active` включает
installed и non-cancelling candidates; physical_occupied может быть больше суммы
host counters, если внешние resource owners ещё живы.

`SourceFactory::prepare(request, work, wake)` обязана передать clone work каждому
физическому owner, который переживает transaction. Он удерживается до actual
preparation completion, worker join и resource cleanup. Ошибка admission,
Failed/Cancelled receipt, Drop handle или superseded logical request не дают
права снять резерв живого внешнего owner. Factory не запускает несколько workers
в одном слоте. Async cleanup обязано сохранить owner + permit и обслуживаться
своим неблокирующим drain. Это обязательная граница будущих real factories,
а не автоматическая остановка worker при Drop permit.

Decoder packet accounting остаётся в copied engine: pipeline admission и
completed-packet drain не дублируются host-ом. Слоты ограничивают суммарное число
этих bounded worker pipelines, а не число кадров или байтов GPU memory.

## Latest desired и backpressure

Lifecycle хранит отдельно один latest source intent, один transport и один seek.
Новый valid source отменяет прежних candidates даже при полном budget; физические
permits при этом остаются. Invalid plan/clip не отменяет текущую работу.
Physical QueueFull ждёт уменьшения occupied; снимок до admission исключает потерю
release между отказом и регистрацией retry. Factory QueueFull ждёт её capacity
notification и не создаёт poll loop от освобождения собственного admission slot.

`WorkerEventBody::CapacityAvailable` через `try_next_source_event` либо явный
`notify_capacity_available` разрешает bounded command retry в `poll`.
SourceRetry и CommandRetry возвращают caller точный результат новой попытки.
После повторного QueueFull нужна новая notification. Accepted/NoOp не повторяются,
Disconnected/Fatal прекращают retry; matching fatal stream также снимает ожидание.
Foreign commands/events не меняют latest target выбранного source.

Seek stream epoch меняется только при Accepted, включая успешный retry. QueueFull
сохраняет старую эпоху. Новые кадры достигают recording presentation consumer;
old seek metadata остаётся stale. Retry не изменяет clock, документ, history,
SeekAcceptance или frame-release ownership.

Shutdown/release используют смысловые lifecycle boundaries (`shutdown`,
`release_installed`), не ordinary transport queue. CoreWorkerLifecycle вызывает
существующий donor shutdown с отдельным terminal каналом и nonblocking join poll,
даже когда ordinary release возвращает Full. Подмена этого маршрута обычным
`PlaybackCommand::Shutdown` не гарантирует срочность и не является runtime route.
Project replacement/shutdown удаляют прежние retry intents. Final terminal требует
также physical_occupied == 0, включая внешних owners.

## Доказательства и пределы

12 deterministic tests: `src/playback/adapter/tests/capacity_tests.rs`.
Seek flood200, source flood100 с задержанной cancellation/physical cleanup,
peak budget, latest admission→Installed→frame consumer, independent transport/seek,
retiring leases, foreign seek, repeated full/fatal/absent/no-op/config и urgent
shutdown проверяются без sleeps. Реальный empty-demux worker test в tests/core.rs
удерживает внешний permit после host Drop и освобождает его только после actual join.

[Evidence](evidence/S13/validation.json), [handoff](../../user/prep/sessions/S13.md).
GPU rendering, настоящие opener/decode/audio factories и UI wake loop не подключены.
Recording consumer не доказывает GPU pixels. Unified producer-to-shell wake/idle —
S27; реальный factory обязан соблюдать permit lifetime, эта обязанность не заменяется
receipt или Drop. Следующий этап S14 автоматически не начинается.
