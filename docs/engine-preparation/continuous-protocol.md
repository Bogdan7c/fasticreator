# S10 — continuous protocol и идентичности

> **Исторический документ.** Описывает этап до перехода на FFmpeg (декабрь 2026). Сейчас: [media-engine.md](../media-engine.md), [editing.md](../editing.md).

Реализовано 2026-10-06 в `src/playback/protocol`. Это контракт adapter/host и
управляемый исполнитель, отдельно от конечных задач `MediaService`.
Staged install/host реализован отдельно в [S11](staged-install.md).
Реальные factories, lifecycle accounting и UI ещё не подключены.

## Владельцы и корреляция

Host выдаёт `DocumentIdentity`, `PlanGeneration`, `WorkerSession`, `CommandId`
через типизированные `IdentitySequence<T>`. Счётчики сохраняются весь срок жизни
host: **не создавать новый allocator на каждом New/Open/rebuild**. Их значения
локальны одному host; разные hosts не должны обмениваться событиями без отдельного
пространства идентичностей. `IdentityExhausted` не оборачивает счётчик.

`PlanIdentity` содержит независимые document identity, существующую
`DocumentRevision` и generation плана. Начальная revision разных документов
может совпадать. `SourceIdentity` добавляет worker session, `ClipId` и донорский
`MediaInstanceId`: два клипа одного файла остаются отдельными instances.
`StreamIdentity` добавляет `SeekEpoch::Initial` либо существующий S06 `SeekKey`.
Seek поколения не выводятся из времени и не сбрасываются на rebuild.

Host связывает источники и выбранные потоки с owned PlaybackPlan. Receiver не
читает документ/worker internals; producer не подменяет identity из latest
snapshot. Для кадра проверяется вся identity до вызова S06 SeekAcceptance.

## Команды и наблюдения

`PlaybackExecutor::try_submit` и `try_next_event` неблокирующие.
`set_wake_hook(WakeHook)` — явный event-driven hook; callback тоже не блокирует.
`PlaybackCommand` различает donor exact Transport, typed SeekTarget,
ReleaseInstalled и Shutdown. Shutdown адресуется plan/session и не требует
установленного media instance или pending transport request.

`SubmitOutcome` различает Accepted, NoOp, Absent, QueueFull, Disconnected и Fatal.
Ошибки capacity/disconnect/fatal сохраняют исходную команду для решения host.
Absent означает отсутствие executor/resource, а stale installed instance
сохраняет отдельный донорский outcome. Enqueue не означает исполнение.

`PollEvent` различает Idle, stream event, worker event, Disconnected и Fatal.
`WorkerEvent` адресуется plan/session без media identity: capacity, ack и terminal
можно наблюдать до install/после release. Host проверяет worker identity перед
применением lifecycle события. CapacityAvailable разрешает retry, но не
гарантирует успешный admission и не сообщает выдуманные retiring counters.

`EventBody` разделяет:

- Ack command — authoritative ответ на команду, без закрытия frame stream;
- Snapshot — state и source position worker, не master position проекта;
- Frame — уникальная sequence, actual signed PTS, optional coverage и owned payload;
- SeekRefused — terminal ответ конкретного seek, не конец всей сессии;
- Terminal — SourceEof, Failed, Released либо Shutdown.

`ProjectEnded` — отдельный host факт; SourceEof одного клипа не завершает проект.
S10 не меняет общий clock, звук или presentation lifetime при EOF.

## Донорские receipts

`OwnerReceipt` прямо использует `ExactMediaTransportReceipt` и
`ExactTimelineSeekReceipt`. `CorrelatedReceipt` проверяет media instance, сохраняет
исходные command/stream identity и вызывает только донорский `try_take_outcome`.
Applied/StaleInstance/Failed/PartiallyApplied и все seek outcomes сохраняются
без сведения к bool. Ошибки receipt также сохраняют исходный тип.

Один outcome/error потребляет wrapper; последующий drain возвращает Consumed,
а не ложный MissingOwnerOutcome от уже закрытого reply channel. Pending не
означает Applied. Seek Applied не заменяет S06 проверку подходящего actual frame.
Host привязывает receipt к исходной команде; проверку target/request mapping
делает adapter при отправке, а не receiver по mutable latest snapshot.

Ack проходит StreamReceiver без изменения presentation state. Consumer применяет
его через request-owned correlation **один раз**; receiver не хранит бесконечное
множество command IDs и не выбрасывает независимые ack по порядку frame sequence.

## Кадры и release

`StreamReceiver` владеет только identity, последними frame/snapshot sequence и
признаком закрытого потока. Он отвергает wrong identity, duplicate/reordered
frames/snapshots, неизвестный PTS, несовместимые timestamp/coverage и события
закрытого потока. Поздние Ack/SeekRefused сохраняются после EOF: lifecycle
запроса независим от frame stream. Frame и snapshot sequences независимы; счётчики не wrap.
`replace_stream` — явное host действие при смене экземпляра/seek эпохи.

Accepted и Rejected возвращают **весь исходный event/payload**. Receiver не
освобождает GPU resource, не подтверждает submit, не меняет clocks/document/seek.
Unknown PTS не достигает presentation и не подтверждает seek; matching отказ
передаётся owner-у SeekAcceptance. Optional coverage допустим для continuous
кадра; S06 отдельно требует coverage для приёмки paused seek.

Поздний frame после source EOF отвергается, а уже показанный payload остаётся у
presentation owner. Это не GPU lifetime реализация S22–S26.

## Управляемый исполнитель и проверки

`ControllableExecutor<Frame>` получает NonZero capacity и wake hook извне.
Command queue ограничена отдельно; delayed и ready stream/worker events делят
один общий event budget. Отвергнутая публикация возвращает event с payload.
Это бюджет fake queues, **не** обещание ограничения реальных decoder/retiring
ресурсов будущего S13.

Admission не исполняет команду: тест вызывает take_command, schedule и
publish_scheduled(index), выбирая задержку и перестановку без sleep. Последний
повтор того же queued envelope даёт NoOp. Освобождение capacity, публикация,
смена availability и подключение hook при готовой работе будят host.

15 tests в `protocol/tests.rs` и `protocol/identity.rs`: Play ack → три разных
кадра одной session у recording presentation; wrong identities/seek generations;
reorder/duplicates; unknown PTS; refusal vs terminal; EOF ownership;
absent/no-op/full/disconnect/fatal; queue accounting/non-interference;
shutdown/capacity без installed media; wake; counter exhaustion; настоящие
донорские transport/seek receipts на worker без установленного источника.

[Evidence](evidence/S10/validation.json): playback60 pass, editor native677 pass /
2 ignored; workspace check, package build, fmt и diff checks. Эталоны не менялись.
Recording presentation — доказательство доставки, **не GPU rendering**.

S11 использует эти identities, executor и receipts для [staged install/assembly](staged-install.md).
InstalledSource проверяет scope worker событий; lifecycle и request deduplication
будущих этапов не объявляются выполненными S10/S11.
