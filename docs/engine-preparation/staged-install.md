# S11 — staged install и host assembly

> **Исторический документ.** Описывает этап до перехода на FFmpeg (декабрь 2026). Сейчас: [media-engine.md](../media-engine.md), [editing.md](../editing.md).

Реализовано 2026-10-06. `src/playback/adapter` связывает owned монтажный план,
инъецируемую подготовку, neutral resource assembly и production staged API
`player-core`. Реальные opener/decode/audio factories и UI ещё не подключены.

## Владельцы и границы

| Владелец | Что удерживает | Контракт |
| --- | --- | --- |
| PlaybackAdapter | Latest install intent, bounded кандидаты, current session, allocator session identities | replace_plan, prepare_source, authorize_install, cancel_install, try_next_install |
| SourceFactory / SourcePreparation | Owned план и metadata клипа, подготовку и отменяемую внешнюю работу | prepare, try_prepare, cancel |
| PreparedSource | Prepared media и detached halves до admission | assemble |
| CorePreparedSource / CoreStagedInstall | Production sender/receipts и app resource owner | stage_prepared_media_install, exact authorization/cancellation |
| CandidateResourceOwner | Renderer half и проверку request/backend/generation/StreamConfigured | try_prepare_commit, infallible commit |
| InstalledSource | Executor, actual MediaInstanceId и receiver S10 | try_submit, try_next_event |
| Вызывающий lifecycle owner | Replaced/retired installed sessions и их обязательства | Owned handoff из HostEvent, release/shutdown в S12 |

Host представляет **одну current session**. Несколько источников будущего
планировщика могут иметь отдельные session owners; S11 не вводит compositor.
`SourceRequest` передаёт `Arc<PlaybackPlan>`, ClipId, PlanIdentity, WorkerSession
и MediaInstallRequestId. Фабрика видит source metadata, chosen stream, trim,
speed и остальные данные через снимок, без mutable document или UI selection.

## Установка и замена

1. `replace_plan` выбирает plan identity, также для пустого плана.
2. `prepare_source` проверяет наличие клипа и свободный host slot, выдаёт новую
   session identity и принимает preparation handle. Factory failure не меняет
   current или ранее принятый install intent.
3. `try_prepare` возвращает Pending, Prepared, Failed либо точный Cancelled.
   При отмене Pending сохраняет handle и занимает capacity до terminal.
4. `PreparedSource::assemble` передаёт worker half через
   `MediaInstallVideoResourcePort`, оставляя renderer half у resource owner.
   Enqueue success означает AwaitingReady, а не установленный источник.
5. Core ready и resource readiness обеих половин дают `ReadyToCommit`.
   Allocation/startup/configuration обязаны завершиться до этой точки.
6. `authorize_install` явно разрешает exact latest request. Перед enqueue
   resource owner снова проверяет readiness: renderer мог сменить generation.
   QueueFull сохраняет Ready для retry; повторное успешное разрешение не
   отправляет новую команду. После enqueue resource bundle закреплён до terminal.
7. Только matching owner `Installed` устанавливает current и даёт actual media
   instance для S10. Promotion выполняет pointer-move готовых ресурсов без
   fallible allocation/startup/wait. Старый executor возвращается caller-у.

Новое принятое намерение источника supersede-ит предыдущего кандидата даже
внутри того же плана. При смене plan старые кандидаты отменяются. Ready старого
кандидата не разрешает commit. Если authorization уже выиграла отмену, matching
Installed превращается в `RetiredInstalled`: прежний план не становится current,
но exact установленный owner сохраняется для release. Current не заменяется
при prepare/assembly/precommit failure или обычной отмене.

## Receipt, ошибки и ресурсы

Core bridge использует production `stage_prepared_media_install`; test-only
`load_prepared_media`, приватный PlaybackPipeline и donor app-egui не копируются.
`CorePreparedSource` — neutral assembly bundle; конкретное создание paired
backend/materializer/submission resources остаётся у injected composition root.
Для video resource owner обязан проверить request, backend, renderer generation
и StreamConfigured. Для media без video допустим явно готовый пустой resource
owner. WGPU implementation этих контрактов не объявляется подключённой.

Terminal буферизуется **до** control drain. Разрыв control receipt после commit
наблюдается как `HostEvent::Error`, затем уже записанный Installed остаётся
доступен и приводит к usable session. Accepted control проверяет наличие
Installed; terminal перечитывается, если записан между первым poll и ack.
Accepted authorization без Installed — fatal protocol invariant.

`InstallError::MediaInstall` сохраняет полный `MediaInstallFailure`, включая
stage и исходную PlayerError. AbsentResource, QueueFull, Disconnected,
ControlRejected и Protocol не сворачиваются в bool. `HostEvent::Failed` terminal;
`HostEvent::Error` сохраняет outstanding candidate, который может ещё владеть
работающим worker или уже записанным terminal. Resource preflight failure
запрашивает отмену и допускает teardown только после owner terminal.

Prepared/failed/cancelled candidate resources освобождаются ровно один раз.
Replaced/retired **installed** sessions передаются caller-у с обязательствами,
а не изображают завершённый release. В S11 нельзя бросить worker ownership и
считать Drop renderer half подтверждением shutdown. Внешний worker owner
отвечает за teardown; его автоматическое lifecycle draining — задача S12.

Capacity задаёт composition root через NonZeroUsize. Она ограничивает host
preparing/staged/cancelling handles, включая Pending после отмены. Это не
accounting decoder/GPU/retiring работы S13. Каждый poll делает один owner шаг,
round-robin не позволяет delayed preparation блокировать другие ответы.

## Кадры и проверки

InstalledSource применяет S10 receiver к stream events и проверяет worker scope.
Ошибочный command scope возвращает Absent без вызова executor. Accepted и
Rejected frame payload возвращаются consumer-у: host не владеет clock,
SeekAcceptance, GPU submit или release lease. Несколько кадров после установки
доходят до recording consumer; это **доставка, не GPU-render**.

23 новых S11 теста в `src/playback/adapter/tests.rs`, `tests/{fake,core,receipt_race}.rs`:
успешная установка до трёх различимых кадров, prepare/assembly/precommit failure,
cancel во всех состояниях, delayed cancellation и backpressure retry, absent
factory/clip/current, wrong receipt, stale Ready/Installed, plan и same-plan
supersession, repeated authorization, ownership handoff и exactly-once Drop.
Три проверки вызывают настоящего worker со controlled empty demux через
production staged API. Receipt race tests проходят через настоящий resource
bridge и host до frame consumer; resource generation invalidation блокирует
commit. Не используются тестовые constructors донорских receipts.

[Evidence](evidence/S11/validation.json): playback83 pass; native editor700 pass /
2 ignored; workspace check, package build, fmt/diff checks. Raster goldens не
менялись. Copied engine API, clock, MediaService, UI и file format не менялись.
Реальный video pairing, DMA-BUF/GPU, decoder/audio factories, lifecycle S12,
actual-work capacity S13 и wake integration будущих этапов не проверены S11.

## S13 physical capacity/retry

Текущий runtime contract дополнен [S13](physical-capacity.md): shared source-work
permit передаётся SourceFactory и сохраняется actual owners до cleanup; lifecycle
constructor fallible (минимум2 слота), physical terminal и latest target retry
независимы от logical receipts. Историческое ограничение S11/S12 закрыто S13.

## Исправления по ревью (2026-10-07)

- `ControlPoll::Outcome` обрабатывается явно: `AuthorizationRejectedBeforeCommit`/`CancellationAccepted`/`AlreadyTerminal` означают, что donor уже записал terminal, и он забирается в том же poll; отсутствие terminal — видимая `Protocol` ошибка, а не зависание.
- Занятый control (`authorize`/`cancel` до outcome предыдущего) возвращает отдельный `InstallError::ControlPending`, не `QueueFull`: capacity wake здесь не поможет, cancel не порождает Error-события.
- Не изменено (нужно решение владельца): судьба candidate при `InstallPoll::Failed` (не `QueueFull`), cancel-ошибках и неверной identity receipt — контракт S11 сохраняет ownership и повторяет Error (тесты `control_disconnect_cannot_hide_written_installed_or_usable_frame`, `wrong_receipt_and_fatal_error_preserve_outstanding_ownership`).
