# S16 — UI от наблюдаемого playback

> **Исторический документ.** Описывает этап до перехода на FFmpeg (декабрь 2026). Сейчас: [media-engine.md](../media-engine.md), [editing.md](../editing.md).

`EditorApp` подключает `PlaybackBridge` (`src/app/playback_bridge/`). Это composition
root конкретной simulation, а не второй clock или generic decoder adapter.

## Владельцы и маршрут

- `ProjectClock` владеет позицией и Playing/Paused/Buffering/Ended. Native источник
  времени — `Instant`; headless frame инъецирует абсолютное время до обработки
  клавиш. Частота UI не определяет величину шага проекта.
- `StreamingPlayback`/`ProjectScheduler` сохраняют S15 session/seek/coverage,
  staged install, bounded retries и original-owner return/release/shutdown.
- `PlayerState` хранит наблюдаемую проекцию для существующих панелей, а также
  собственные zoom, monitor и фазу scrubbing. Его `tick`/`toggle_playback`/
  `apply_action` и `UiState::tick_playback` удалены.
- Button, timecode, ruler и keyboard идут через один `apply_transport_action`.
  `observe_clock` не вызывает seek. Viewport-настройки работают и при отказе
  инициализации playback.
- `FramePresentation::present_borrowed` загружает только synthetic RGBA в egui;
  streaming сохраняет payload до возврата оригинальному владельцу. `FrameMetadata`
  отличает identity/actual PTS/shown project time от requested clock position.
  Если показанный момент отличается, поверхность выводит отдельное `Showing …`.
- `MediaService` обслуживает конечные анализ, thumbnail, waveform, export и caption.
  Совместимые finite preview/transport типы сохранены для contract tests, но app
  их не отправляет. Поздний finite `FrameReady` не меняет continuous surface.

## Simulation и ограничения

`src/playback/simulated/` реализует реальные host contracts на управляемом mock:
Ready → authorize → Installed, exact command receipts, seek epoch, CFR coverage,
bounded ack queue/CapacityAvailable и accounting выданных frame payloads.
Параметры работы, polling, очереди, cleanup и repaint принадлежат `AppConfig.playback`.
После панелей отдельно проверяется новая work/pending: transport intent может
появиться после pump, поэтому следующий кадр не зависит от внешнего ввода.
Сценарии Ready/Pending/Offline/Unsupported/Failed управляются отдельно от finite
provider. Missing source учитывается по активным visual instances; gap и EOF
удерживают последний кадр с честным статусом.

Каждый mock payload — заливка полной owned visual composition. UI выбирает payload
верхнего visual instance; готовность подтверждается metadata именно показанного
instance, а не любым нижним retained frame. Это **не многослойный compositor**.
Trim может дать covered PTS перед началом клипа: метаданные сохраняют preroll,
а synthetic composition семплируется не раньше входа клипа.

При наличии audio используется счётчик `FakeAudioOutput`: app driver имитирует
потреблённые sample frames общего выхода (тишину), с сохранением дробного остатка.
Monitor-off не меняет consumption; underrun исключает время простоя. Реального
PCM, mixer и аудиоустройства нет. Layout кроме mono/stereo получает явный отказ.

Revision coherence в S16 консервативная: новая revision заменяет fixed plan на
paused root, сохраняя позицию в границах длительности. Следующий scheduler строится
только после physical drain предыдущего; последний transport intent удерживается
на время cleanup. Это ограничивает фактическую работу и число retiring graphs.
Ошибка сборки кешируется до изменения revision/New/Open. Monitor переносится.
S17 отдельно уточняет, какие изменения являются playback-значимыми; отдельный
semantic invalidation contract здесь не считается завершённым.

Simulation при уничтожении app выполняет bounded original-owner cleanup; ошибка
не скрывается. Это не доказательство shutdown реальных asynchronous factories.
Wake hook mock не является unified shell wake: продвижение пока получает bounded
repaint/polling. Новый shell, реальные factories/GPU leases и unified wake — будущие
этапы. Нет CPU conversion реального YUV, decode или доказательства zero-copy.

## Проверки

`src/app/preview_transport_tests.rs`: реальные Play/keyboard Pause, несколько
texture uploads и egui meshes, отсутствие seek от observation, fractional FPS,
реальный timecode ввод, monitor-off/buffering/reset baseline, offline/unsupported/
failure/loading/seeking, gap/New Empty cleanup, init error cache/viewport,
continuous split/auto-follow, fractional trim pixels и latest seek при QueueFull.

Существующие ruler, split pixel, finite service tasks, file/history/save/close,
canvas, timeline и raster acceptance сохранены и переключены на новые границы.
`PlayerState` отдельно проверяет non-interference проекции с UI intentions.

Synthetic texture/mesh и native screenshots доказывают UI presentation; они не
подменяют engine GPU submit/queue-completion, аппаратный import или real decode.
Evidence: [S16/validation.json](evidence/S16/validation.json).
