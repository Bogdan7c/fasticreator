# S08 — общий audio output

> **Исторический документ.** Описывает этап до перехода на FFmpeg (декабрь 2026). Сейчас: [media-engine.md](../media-engine.md), [editing.md](../editing.md).

`ProjectClock` остаётся единственным владельцем позиции/transport. Audio mode
отключает monotonic advance; `observe_audio` принимает cumulative consumed
**sample frames** общего выхода (один frame содержит все каналы). Формат:
ненулевая частота, явный Mono/Stereo layout. Входные queued/decoded frames
никогда не являются временем. Арифметика u128, округление от абсолютного
sample anchor, clamp на project EOF до преобразования в i64.

`CommonAudioOutput` владеет активным форматом/эпохой, consumption и состоянием
выхода. `SourceAudioInputs` предоставляет независимые порты, submit/close.
`SourceFrames` описывает количество source frames для подготовки границы;
PCM payload, resampling, mixer и устройство — следующий этап, здесь отсутствуют.
Clock выдаёт новую монотонную эпоху через `use_audio` и после `seek` через
`audio_epoch`. Вызывающий передаёт её `start_epoch`: старые queues очищаются.
Epoch serial не сбрасывается при переключении в monotonic. Stale report/submit,
format mismatch, counter regression/overflow — отдельные ошибки, без движения
позиции. Исчерпание epoch проверяется до изменения seek position.

Рабочий протокол:

1. `use_audio(format)` → `output.start_epoch(epoch, format)`.
2. `play_audio(output)` / `pause_audio(output)` согласуют consumer и clock;
   Pause учитывает финальный consumption после остановки consumer.
3. `poll_audio(output)` доставляет отчёт и отправляет Stop при EOF. Ошибка Stop
   возвращается; следующий poll повторяет Stop. Play EOF не перезапускает.
4. Seek → новая эпоха → start_epoch; выход получает Playing/Paused/Stopped
   согласно snapshot. Перед сменой mode последний poll и остановка output
   обязательны. Эти операции явно выполняет будущий adapter, не UI tick.

Ready с consumed silence означает намеренный gap. Monitor::Off не прекращает
consumption. Underrun фиксирует уже потреблённые frames и Buffering; Ready
возобновляет продвижение без wall-time скачка. Absent/disconnect/device error
замораживает активные часы и возвращает ошибку; скрытого monotonic fallback нет.
В audio mode причиной buffering владеет audio health: общий begin/end_buffering
не следует использовать для независимой готовности video/source. Pause отменяет
resume. Будущий presentation deadline до нового consumption — Frozen; Due и
OutsideProject сохраняют значение. Requested seek/frame PTS не подменяются.

`FakeAudioOutput` управляет consumption/underrun/resume/errors и проверяет
per-port capacity. Consume — явное подтверждение тестового общего consumer,
а не суммирование queued inputs. Queues не drain автоматически: fake не является
работающим mixer. Это позволяет доказать независимость clock от входных counts.
Gap silence имеет отдельный intent. Реальная синхронизация/звук/GPU не заявлены.
Legacy UI остаётся на PlayerState до S16; engine crates не менялись.

Функциональные проверки: `src/playback/clock/audio/tests.rs` — два порта,
queued vs consumed, gap/monitor-off, long underrun, seek epochs, mode switch,
Pause/Play, absent/errors, accounting overflow/epoch exhaustion, Stop на EOF,
fractional polling и сохранение чужих queues. Existing clock tests сохранены.
