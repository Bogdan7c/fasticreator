# External presentation clock — S09

> **Исторический документ.** Описывает этап до перехода на FFmpeg (декабрь 2026). Сейчас: [media-engine.md](../media-engine.md), [editing.md](../editing.md).

Дата: 2026-10-06. Граница реализована в локальной копии `player-core`.
Донор Fastiplayer и pristine evidence S02 не изменены.

## Владельцы и контракт

`ProjectClock` остаётся единственным владельцем позиции и транспорта проекта.
`SourceClockBridge<T>` хранит `Arc<Mutex<ProjectClock<T>>>` и immutable
`ClipTimeMapping` одного instance. Позиция и deadline используют существующие
`source_at` / `project_at`; новые формулы trim/speed не вводятся.

`player-core::ExternalPresentationClock` не зависит от Project, controller или
egui. Его методы `position_at`, `position_after_wall_delay`, `deadline` передают
absolute nonnegative source-time (`Duration`), Advancing/Frozen и
Due/After/Frozen/OutsideClockRange. `observed_at` — контекст worker-а; редактор
измеряет время своим источником с неизменным origin. Worker cadence не задаёт
позицию. Отрицательный source preroll и переполнение conversion получают
`PresentationClockUnavailable`, без clamp в ноль. Frame PTS остаётся отдельным
значением; signed frame contract S06 не изменён.

`ProjectClock::position_after_wall_delay` считает прогноз от абсолютного anchor,
не накапливает rounding от polling, ограничивает EOF и не переводит транспорт
в Ended из-за будущей цели. Для audio прогноз сохраняет последнюю подтверждённую
позицию: будущие consumed samples неизвестны. Source target округляется вверх
до тика, inverse nearest mapping корректируется, чтобы deadline не был раньше
цели. Точность ограничена одним model tick; actual PTS не переписывается.

## Сборка и runtime

- `PlayerWorkerConfig::presentation_clock` выбирает
  `PresentationClockMode::{InternalStandalone, External, ExternalUnavailable}`.
  Default/from_app_config сохраняют standalone. Режим переживает media replacement.
- `PlayerSession::with_presentation_clock` и
  `with_audio_factories_and_presentation_clock` создают пустую session с выбранным
  master. Setter активного режима отсутствует. `PlaybackPipeline` остаётся private.
- Позиция, прогноз, frame deadline и decode-ahead проходят через selected clock.
  Внешний режим не создаёт внутренний monotonic anchor. Локальный SetPlaybackRate
  с иной скоростью получает `PlaybackRateOwnedByExternalClock`; скорость instance
  принадлежит immutable host mapping.
- Scheduler внешнего режима использует точную цель без standalone early lead/window.
  Будущий frozen frame не показывается; late кадры пропускаются прежним scheduler.
  Standalone audio-stall fallback не действует на внешний clock.
- EOF отдельного source сохраняет absolute позицию внешних часов, вместо подмены
  её относительной duration. Source Ended не означает конец всего проекта.
- Ошибка read-only planner сохраняется в session до tick и публикуется как fatal
  error. Прогноз/показ закрываются, fallback на внутренний clock запрещён.
  После Failed нет периодического повторения ошибки. Seek/decoder/retry/preflight
  работа сохраняет свои lifecycle/deadlines.
- Frozen future deadline отсутствует. После исчерпания готовой работы worker ждёт
  события; frozen EOF не запускает coarse polling только ради будущего PTS.
- Host вызывает `PlayerCommandSender::notify_presentation_clock_changed` после
  изменения transport/buffering/consumption. Это отдельное bounded уведомление:
  никаких seek, generation reset или clock-position payload. `Full` означает,
  что уведомление не принято и его надо повторить; `Disconnected` остаётся
  отдельным исходом. Это не уведомление на каждом UI tick.

## Audio ownership и ограничения

External session не собирает standalone audio decoder/output при media install;
source PCM routing в общие input ports подключит последующий adapter этап.
Lazy output creation явно отклоняется, recreation возвращает Unchanged,
локальный output не запускается и audio master не устанавливается. Media tracks
и полный audio план сохраняются; отсутствие локального audio path не является
заявлением о выполненном воспроизведении звука. Общий fake output S08 уже
проверяется через bridge: consumed samples, underrun freeze/resume без скачка.

Legacy UI остаётся на PlayerState до S16. S09 не включает реальные factories,
PCM routing/mixer/device, UI migration, GPU image/import либо аппаратную
DMA-BUF приёмку. Public `update_current_position` остаётся standalone/lifecycle
совместимостью; bridge и worker clock notification его не вызывают.

## Проверки

- `session/tests/external_clock.rs`: два управляемых worker tick/handoff цикла,
  разные trim/speed/cadence, несколько packet→fake decoder→scheduler→render lease
  observer кадров, frozen/late, отсутствие seek/flush, absent/error/fatal idle,
  отсутствие локального audio master и запрет локальной смены rate.
- `worker/tests/external_clock.rs`: настоящий worker thread просыпается по clock
  notification, публикует позицию, shutdown/disconnect; Full и standalone no-op.
- `src/playback/source_clock/tests.rs`: общий owner и два engine sessions с разными
  clip starts/trim/speed, deadlines/projection, underrun/consumed audio, negative
  source, Duration::MAX, EOF, sub-tick deadline и poisoned lock.
- Существующие standalone clock/rate/seek/audio/worker тесты сохранены.

Observer fixture выдаёт настоящий render lease, но не GPU image. Это доказательство
доставки presentation, не аппаратного rendering. Полные результаты gates:
[evidence](evidence/S09/validation.json). Local divergence:
[adaptation](evidence/S09/adaptation.json).

## Исправления по ревью (2026-10-07)

- `SourceClockBridge` читает через `peek_*` (без записи в `ProjectClock`). `deadline`: цель вне области mapping (overflow обратной проекции) даёт `OutsideClockRange`, а не `PresentationClockUnavailable`; позиция часов до окна клипа (отрицательный source/preroll) не ошибка — цель считается будущей. Слишком большой `Duration` цели по-прежнему ошибка преобразования.
- Decode-ahead admission (`can_send_video_packet_to_decoder`, `pending_video_work_available`) использует момент tick-а, а не новый `Instant::now()`.
- `update_current_position`/`advance_position` возвращают `PlayerCommandOutcome` и при external clock отвергают вызов `PlayerCommandReject::PositionOwnedByExternalClock` (snapshot и anchor не меняются). Расхождение с pristine: `evidence/S09/adaptation.json` (`review_fix`).
