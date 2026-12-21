# S12 — lifecycle независимо от requests

> **Исторический документ.** Описывает этап до перехода на FFmpeg (декабрь 2026). Сейчас: [media-engine.md](../media-engine.md), [editing.md](../editing.md).

2026-10-06. Runtime boundary подготовлена; UI подключается в S16–S17.

## Владельцы и маршрут

`adapter::lifecycle::PlaybackLifecycle<F>` владеет S11 adapter и retiring
`InstalledSource`. Runtime caller использует этот маршрут вместо самостоятельного
потребления unchecked `HostEvent::Installed.replaced`/`RetiredInstalled`.
Низкоуровневый adapter сохраняет S11 install contract и прежние тесты.

`replace_project(plan, clock, output)` обслуживает New/Open/rebuild, включая
пустой план: Stop общего output, final audio consumption, Pause общих часов,
отключение current source от transport, отмена старых candidates. Identity
должна меняться при New/Open и semantic rebuild. Новый duration/clock snapshot
после остановки создаёт project owner; document/history/file format не меняются.
Повторный вызов не создаёт повторный retirement. Shutdown запрещает новые
prepare/authorize, но продолжает poll ранее admitted candidates.

Adapter предоставляет intent methods `is_selected_plan`, `cancelling_count`,
`detach_current_for_retirement`, `cancel_pending_installs`. Lifecycle не читает
его поля. InstalledSource сохраняет исходный `MediaInstallRequestId` и exact
`SourceIdentity`; он владеет release/shutdown/discard/lease boundary executor.

## Physical cleanup

`RetirementOwner` — extension injected executor, которому принадлежит одна
worker session и её resource/release owner. Все методы неблокирующие.
`poll_release` получает исходные request + media instance и сохраняет receipt;
Applied/Absent/StaleInstance/Failed, Full/Disconnected и missing owner outcome
различаются. Admission/stream Ack/канал/timeout не подтверждают завершение.

`CoreWorkerLifecycle` — production building block для такого executor:
существующий `PlayerWorker::release_installed_media`, одноразовое чтение receipt,
`shutdown_before(Deadline::at(Instant::now()))`. Physical completion подтверждает
join; `ThreadPanicked` публикуется как отдельный joined fault. Повторные вызовы
используют existing donor terminal state, не повторную shutdown отправку.
Чужой release intent отвергается без mutation.

Releasing/ShuttingDown чередуются и при pending receipt/Full. Shutdown не ждёт
потерянный release reply; после join receipt дочитывается. Install и retirement,
event drain и control cleanup имеют отдельные bounded turns: бесконечные старые
frames/повторные Ready/Error не скрывают shutdown. Retiring round-robin не
привязан к pending frame requests.

Late frames никогда не передаются presentation нового проекта. Payload
возвращается через `InstalledSource::discard_frame` исходному executor, в том
числе при rejected identity/PTS. Owner сохраняется до physical join, пустого
event drain и `outstanding_leases() == 0`. Это S12 contract, **не ledger S22**:
executor обязан сохранять original release owner после media reset/join до
возврата выданных ресурсов. Ошибка discard означает принятый payload с retained
cleanup obligation; её нельзя трактовать как автоматическое освобождение.
S22/S25–S26 реализуют реальные GPU obligations; current count не GPU proof.

## Clock/audio и EOF

`StopReport` отдельно сохраняет output Stop, final consumption и clock Pause
результаты. Отказ одной границы не отменяет cleanup других. `retry_stop` нужен
после recovery; `stop_pending` не позволяет объявить successful terminal при
неподтверждённой остановке clock/output. Absent output явный harmless no-resource
результат. Caller обязан обработать все результаты и продолжать drain/retry.

SourceEof закрывает source stream, не общий clock/output и не другие instances.
`project_ended` принимает только selected plan и совпадающие Ended clock/position;
чужой/stale/unconfirmed EOF не останавливает project. Подтверждённый project EOF
останавливает output, отменяет candidates и retire-ит current, сохраняя Ended.
Presentation может удержать последний кадр до законного release.

## Доказательства и ограничения

14 новых S12 tests: Play → matching Applied ack → Empty без frame requests;
before commit/authorization-wins; normal replaced install; repeated/absent;
late frames/leases/timeout/ack; pending release не блокирует shutdown;
backpressure/fatal/disconnect; разные release outcomes; source/project EOF;
ошибка Stop/recovery и final consumed samples без дальнейшего продвижения.
Настоящий worker с controlled empty demux проходит staged install, Play receipt,
exact release; повторный Play подтверждает отсутствие installed media, затем
physical join закрывает sender admission. Это не real decoding/GPU rendering.

UI/New/Open wiring S16–S17, physical capacity S13, multi-source scheduling S14,
реальные factories, PCM/device/mixer, GPU ledger и unified wake S27 не заявлены.
Explicit owner loop обязан poll-ить lifecycle независимо от UI/input. Full
workspace test/build gate остаётся S09/S17; copied engine/graphics не менялись.

Handoff: [S12](../../user/prep/sessions/S12.md),
[evidence](evidence/S12/validation.json).

## S13 physical capacity/retry

Текущий runtime contract дополнен [S13](physical-capacity.md): shared source-work
permit передаётся SourceFactory и сохраняется actual owners до cleanup; lifecycle
constructor fallible (минимум2 слота), physical terminal и latest target retry
независимы от logical receipts. Историческое ограничение S11/S12 закрыто S13.

## Исправления по ревью (2026-10-07)

- Retry команд сохраняет порядок отправки (Seek(QueueFull) затем Play(QueueFull) повторяются как seek -> play).
- `project_ended` сбрасывает отложенную установку (`latest_source`).
- `stop_pending` учитывает ошибку финального consumption (кроме `Absent`).
- Отложенная установка управляется `RetryGate` (`UntilSlotFrees`/`UntilCapacityEvent`/`Open`) вместо магических `limit`/`0`/`usize::MAX`.
