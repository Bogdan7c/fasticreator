# S14 — Scheduler нескольких source instances

> **Исторический документ.** Описывает этап до перехода на FFmpeg (декабрь 2026). Сейчас: [media-engine.md](../media-engine.md), [editing.md](../editing.md).

`src/playback/scheduler` связывает immutable PlaybackPlan, editor-owned ProjectClock
и отдельный PlaybackLifecycle для каждого ClipId. План scheduler фиксирован на его
lifetime. New/Open/rebuild и UI transport остаются последующими этапами.

## Владельцы и границы

- `ProjectScheduler::tick` опрашивает общий audio consumption, если clock работает
  от sample frames, либо monotonic clock; вычисляет active queries с интервалами
  [start, end), retire-ит ушедшие clips, принимает новые и даёт каждому lifecycle
  один bounded poll. Нет seek на UI tick, prefetch или sharing transport по MediaId.
- `InstanceFactories::create` собирает только отдельную фабрику instance. Она получает
  SourceClockBridge с его trim/speed и optional InputPort. Физическая работа начинается
  только в SourceFactory::prepare с PhysicalWorkPermit. Initial target берётся из
  bridge при install. Factory обязана настроить External clock, не local audio master.
- `PlaybackAdapter::with_shared_resources` разделяет PhysicalCapacity и WorkerSessions
  между независимыми adapters. Общий allocator не переиспользует session identities,
  в том числе при уходе и повторной активации одного клипа. Installed media IDs могут
  совпадать у разных workers: полная SourceIdentity остаётся различимой.
- `PlaybackLifecycle::retire_sources` отменяет preparation, отключает current routing
  и удерживает cleanup owners, не меняя общий clock/output. Старые кадры возвращаются
  исходному executor, физические slots остаются заняты до cleanup и последнего permit.
- `ExternalClockObserver::notify_clock_changed` — dedicated wake, не seek. Реальный
  executor использует PlayerCommandSender::notify_presentation_clock_changed. Accepted,
  Absent, Full и Disconnected различаются. Initial install, transport/buffering и audio
  consumption будят workers; обычное monotonic продвижение использует их deadlines.
  Full ждёт capacity notification, Disconnected не повторяется как временный Full.
- `notify_clock_changed` scheduler вызывается владельцем при seek/смене audio epoch,
  включая изменение позиции при прежнем transport state. Это уведомление не заменяет
  exact seek command и не создаёт seek generation; команды/выбор кадров — S15.

## Выход и timeline semantics

`Schedule` передаёт полный план, ClockSnapshot, ordered visual contributions снизу
вверх и audio contributions в порядке документа. Каждый descriptor сохраняет original
clip/track и evaluated style; text, effects, keyframes и transitions доступны без потерь.
Optional source означает отсутствие подтверждённого installed owner; `failure` объясняет
отказ, иначе instance ожидает capacity/installation. Optional audio port отсутствует
для visual либо ещё не принятого audio instance. Factory/installation errors также
выходят отдельными SchedulerEvent. CapabilityReport остаётся контрактом плана:
PreparationCapabilities честно сообщает unavailable runtime/creative execution.
Fake delivery не превращает эффекты/текст/composite/mix в supported execution.

Gap не создаёт worker и не останавливает часы; общий fake audio output может потреблять
тишину. Adjacent split в точной boundary меняет один instance на другой. Overlap
сохраняет оба, в том числе один MediaId с разными trim/speed. Audio-only открывает
только audio inputs. SourceEof отмечает свой instance и не останавливает соседей/clock.
Project EOF определяется общими часами: active set пуст, instances уходят в retirement,
общий output получает Stop. Последний показанный кадр остаётся у presentation owner.

`poll_source` повторно проверяет active set по общим часам, поэтому old clip не выдаёт
кадр между tick и frame drain после boundary. Accepted/rejected stream payloads передаются
caller с сохранением S10 ownership; S15 отвечает за их presentation/discard. Retired frames
drain-ятся только lifecycle и не доходят до новой поверхности.

## Budgets, ошибки и cleanup

Лимит source-work slots передаётся composition root, минимум 2 как в S13. Все
preparation/installed/cancelling/retiring/external owners используют один счётчик.
Смена audio epoch (включая seek с audio clock) retire-ит прежние instances и
открывает новые ports после cleanup: start_epoch уничтожает старые входы,
а безопасный rebind/reuse contract ещё не добавлен. Master position не меняется.

При исчерпании бюджета contributions сохраняются, но factories для ожидающих clips
не создаются. После physical release очередной tick принимает всё ещё активный clip.
Не обещается одновременное исполнение слоёв сверх переданного budget.

Ready может приходить один раз: scheduler хранит exact authorization intent после
QueueFull и повторяет по notify_capacity_available. Source/transport retries остаются
у S13 lifecycle. Постоянный factory отказ виден до ухода clip из active set; factory
QueueFull повторяется после explicit capacity event. Ошибка close_input сохраняет
port cleanup obligation; UnknownPort означает уже закрытый вход. Чужие ports не трогаются.

`poll_cleanup(audio_inputs)` продолжает bounded lifecycle/port cleanup без чтения
clock, даже при clock error. `retire_all_sources` запрещает новые admissions и убирает
contributions; project owner отдельно останавливает clock/output при замене/shutdown.
Он сохраняет scheduler и drain-ит до `is_drained`: нужны пустые instances/ports и
physical occupied == 0. Drop не является physical shutdown proof.

Self-review исправил frame boundary race, потерю one-shot Ready при full authorization,
повторный wake при Full, retry Disconnected, зависимость port cleanup от clock и invalid input ports после audio epoch.

## Проверки и пределы

18 deterministic functional tests в scheduler/tests.rs; управляемые factories/workers
в scheduler/tests/fake.rs. Frames реально проходят continuous protocol до recording
surface consumer; это **не GPU rendering**. Проверены common clock/trim/speed/cadence,
same media twice, distinct media, boundaries/overlap/gap/split/reentry, independent EOF,
audio consumption/underrun/ports, budget/retiring leases, late frame return, errors,
one-shot Ready/retry, notification admission, absent resource и owner non-interference.

Production modules scheduler/mod.rs и orchestration.rs разделяют output/clock boundary
и admission/lifecycle turns. Adapter/lifecycle получили только небольшие owner methods;
copied engine, UI, MediaService, документ, file format и raster goldens не менялись.
Real factories/decode/device/mixer/compositor/GPU submit/zero-copy не заявлены.

## Исправления по ревью (2026-10-07)

- Transport помечается доставленным только при `Accepted`/`QueueFull`; `seek_source` сбрасывает `eof` только при тех же исходах.
- Нарушения инвариантов admission (клип вне плана, capacity) — typed `InstallError::Protocol`, без panic.
