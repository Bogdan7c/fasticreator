# S07 — общие часы без аудио

> **Исторический документ.** Описывает этап до перехода на FFmpeg (декабрь 2026). Сейчас: [media-engine.md](../media-engine.md), [editing.md](../editing.md).

`playback::clock::ProjectClock<T: MonotonicTime>` владеет project position,
transport state и монотонным anchor. Диапазон проекта задаётся неотрицательной
`Time`-длительностью при создании. Источник времени инъецируется; системный
`SystemMonotonicTime` использует `Instant::checked_duration_since`.

## Контракт

- `snapshot()` выдаёт `ClockSnapshot { position: ProjectTime, state }`.
  Это текущие часы, не requested seek и не actual frame PTS из S06.
- `play`, `pause`, `seek`, `begin_buffering`, `end_buffering` возвращают
  актуальный snapshot. Продвижение вычисляется от фиксированного anchor,
  не от числа/частоты UI или worker ticks. Повторный Play не теряет дробные тики.
- Seek принимает `[0, duration]`; неверную цель отвергает без изменения состояния.
  Seek сохраняет Playing/Buffering/Paused; достижение EOF устанавливает Ended,
  уход с EOF устанавливает Paused независимо от предшествующего polling.
- Нулевая длительность сразу Ended. На EOF позиция точно duration; Play не
  перематывает автоматически. Чтобы повторить playback: Seek, затем Play.
- Buffering замораживает позицию и сохраняет намерение Play. EndBuffering
  ставит новый anchor: простой не прибавляется. Pause отменяет это намерение;
  запоздалый/повторный EndBuffering не запускает paused/ended transport.
- Недоступное время и обратный ход имеют typed errors и не меняют transport,
  позицию или anchor. Следующий успешный отсчёт идёт от прежнего anchor.
- Duration переводится в тики через u128 без float. Продвижение округляется вниз
  относительно anchor; предел duration проверяется до преобразования в i64.
  Pause/Seek/buffering закрепляют текущую целую позицию с точностью одного тика.
- `presentation_deadline(ProjectTime)` возвращает Due / After / Frozen /
  OutsideProject. Цель presentation в `[0, duration)`; EOF не кадр.
  After рассчитан от anchor и округлён вверх до ns. Due не означает разрешение
  показать любой поздний кадр: skip/release принадлежат scheduler/presentation.

Source mappings берут один snapshot.position и используют существующий
`ClipTimeMapping`; часы не читают source PTS, worker state, документ или план.
Смена плана/длительности и audio sample accounting здесь не реализованы.

## Временное сосуществование

Legacy `state::player::PlayerState` продолжает обслуживать существующий UI.
Новый clock в него не встроен и его tick не вызывает. Новый route обязан иметь
только ProjectClock как владельца progression: UI отображает snapshot и передаёт
intents, worker получает source projection. Переключение UI предусмотрено S16;
external engine boundary — S09. S07 не заявляет уже работающий runtime playback.

## Проверки

`src/playback/clock/tests.rs`: управляемый источник, transport/seek/buffering/EOF,
разные cadence и длительный polling gap, повторный Play на sub-tick интервалах,
пустой диапазон, отсутствующий источник/ошибки/регрессия, Duration::MAX/i64::MAX,
deadline semantics, два различающихся trim/speed source consumers,
повторное buffering completion и cadence-independent Seek после EOF.
Consumer проверяет переданное source time; GPU-render не заявлен.
Evidence: [S07](evidence/S07/validation.json).

## Исправления по ревью (2026-10-07)

- `begin_buffering` запоминает причину (`Requested`); хороший audio-отчёт не снимает такой Buffering (потребление за это время становится baseline), его снимает только `end_buffering`/`pause`. Buffering от underrun/ошибки выхода по-прежнему снимается audio-отчётом.
- Чтения не из владельца (worker thread) — чистая проекция `peek_snapshot`/`peek_presentation_deadline`/`peek_position_after_wall_delay`: не двигают `last_observed`, не фиксируют Ended. Переходы остаются за владельцем (`snapshot()`).
- `SystemMonotonicTime` доступен только тестам; production-источник времени даёт host.
