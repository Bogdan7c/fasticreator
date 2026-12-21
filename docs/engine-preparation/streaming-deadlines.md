# S15 — Continuous streaming, deadlines и позднее видео

> **Исторический документ.** Описывает этап до перехода на FFmpeg (декабрь 2026). Сейчас: [media-engine.md](../media-engine.md), [editing.md](../editing.md).

2026-10-06. Реализовано для fixed owned плана и управляемых executors.
Recording consumer доказывает routing; фактический GPU render здесь не заявлен.

## Владельцы и границы

- `ProjectClock` остаётся единственным master time. `ProjectScheduler` владеет
  независимыми source lifecycle, transport admission и отложенным reset общего
  аудиовыхода. Ни callback presenter, ни worker snapshot не двигают часы.
- `StreamingPlayback` (`src/playback/streaming`) связывает `play`, `pause`, `seek`,
  `turn`, clock deadlines и borrowed `PresentationConsumer`. Он владеет выбором,
  одним future и одним last payload на clip; частота UI не создаёт новые seek.
- `SeekAcceptance` владеет ключами и pending. Video завершается coverage кадра
  по S06, а audio control intent — matching exact `Applied` outcome через
  `acknowledge_audio`. Это не доказательство проигрывания audio samples.
- `scheduler/transport.rs` выводит clip из `target.key.clip()` при exact seek:
  отдельного аргумента, способного направить чужую цель worker-у, нет.
- `return_frame` проходит scheduler → lifecycle → original installed/retiring
  executor по полной `SourceIdentity`. Доступа к чужим очередям/полям нет.
  `Returned(Err)` означает принятую executor-ом cleanup obligation, повторно
  payload не отдают. `UnknownOwner(payload)` сохраняет payload у caller.

## Selection и наблюдаемое состояние

Frame проходит protocol identities/sequence validation, затем проверку желаемой
seek epoch. Даже до successful retry после QueueFull старая admitted epoch не
имеет права обновлять поверхность или завершить новый pending отказом.

Для continuous playback нужны известный PTS и достоверное source coverage,
начинающееся с actual PTS. Проверка идёт в source time через единственную
`ClipTimeMapping`, включая trim/speed и rounding. Истёкшее полуоткрытое coverage
пропускается; FPS не используется для выдумывания длительности VFR-кадра.

Ближайший future удерживается до общей позиции. Более далёкий future его не
вытесняет, иначе быстрый producer мог бы постоянно отодвигать показ. На turn
количество polls каждого source ограничено переданным `NonZeroUsize` budget.
Медленный producer не отменяется на каждом UI tick. Ack Play не закрывает stream,
а successful video seek Ack не снимает ожидание кадра. Failed/refused/terminal
ответы закрывают только соответствующее ожидание; fatal/disconnect видимы.

`PlaybackTurn` содержит общую позицию/state, `SurfaceState` (`NoFrame`,
`PendingSeek`, `Retained`, `Failed`), независимые `retained` metadata, `SeekState`
всех sources, visual `gap`, deadline, исходные scheduler/source events и release
outcomes. Pending/error/gap могут сосуществовать с удержанным предыдущим кадром.
Audio-only source получает exact Seek, но его events/payload не становятся
видеоповерхностью. Последний payload остаётся на gap/project EOF до clear либо
замены поверхности. После нового active кадра неактивные last payloads возвращают,
чтобы пройденные клипы не удерживали весь physical budget.

При reentry того же clip старый last возвращается до нового admission: scheduler
не переиспользует worker, а старый map-slot ждёт retirement/leases. Seek counters
сохраняются при `clear`; старый ответ не получает повторно тот же key в одной
session. В source/plan identities также сохраняются S10–S14 гарантии.

`FrameMetadata` передаёт actual source PTS и его project projection, sequence,
полные identities и origin из `PresentationPayload::origin`. Запрошенный seek,
shown PTS и master position остаются разными величинами. Test payload объявлен
`Simulated`; runtime не выводит origin из имени backend и не конвертирует real
YUV в CPU RGBA. Consumer получает borrow, без ownership transfer/GPU submit.

## Deadlines и audio recovery

Будущий monotonic frame возвращает `After`, paused/buffering/audio-consumption
clock — `Frozen`. Уже наступивший `Due` доминирует над задержкой другого source.
Audio underrun замораживает оба source bridges; после восстановления продвижение
идёт по новым consumed samples, без накопленного wall-time скачка.

Audio seek сразу commits общую цель и новый presentation intent. Scheduler
сохраняет reset эпохи/format/transport и выполняет его перед следующим tick.
Failed `start_epoch` или `set_transport` замораживает clock и сохраняет recovery
intent; после recovery reset повторяется с нулевого consumption. Pause во время
ошибки отменяет auto-resume. Старый отчёт output не опрашивается как новая эпоха.
При новом epoch S14 пересоздаёт ports/workers, сохраняя общий physical budget.

## Cleanup и следующий этап

`clear` возвращает future/last, отменяет pending, сохраняя счётчики ключей.
Project owner останавливает clock/output перед source-only `retire`; этот метод
сохраняет S14 разделение общей остановки и retirement instances. Retired scheduler
не запускает старый pending audio reset. Root удерживают до `is_drained`.
`poll_cleanup(audio_inputs)` доступен независимо от исправности clock/audio
consumption; `Drop` не является доказательством release или physical shutdown.
Caller обязан обработать events, включая cleanup failures и UnknownOwner payloads.

UI migration — S16; plan replacement coordinator — S17; GPU submit/materialization
и leases ledger — S22–S25; wake/shell acceptance — S27–S29. Реальные
opener/decode/device factories, PCM mixer, compositor/creative execution отсутствуют.
Новых визуальных эталонов, UI изменений и изменений скопированного engine нет.

## Evidence

24 новых functional recording-consumer сценария в
`src/playback/scheduler/tests/streaming.rs` и `streaming/faults.rs`, плюс focused
проверка `acknowledge_audio` в `src/playback/seek/tests.rs`.
Итоговые команды/счётчики: [validation](evidence/S15/validation.json).
EOF/clear/reentry проверяют exactly-once возврат к original owner; это не GPU proof.
EOF/UI boundary и полный workspace gate продолжаются по плану в S16/S17.

## Исправления по ревью (2026-10-07)

- Late/future проверяются до приёмки seek: seek завершается только реально показанным кадром; опоздавший кадр не снимает pending, `SurfaceState::Retained` не отдаёт pre-seek кадр за ответ на новую цель. Исключение — paused seek, где первый подходящий кадр показывается сразу.
- `SourceEof` снимает pending seek без сбоя (нет `SeekFailed`, поверхность не `Failed`); terminal фильтруется по identity источника. Остальные terminal завершают seek как `EndOfStream`.
- `StreamingPlayback::seek` обходит все clips; ошибки отдельных clip приходят событиями `PresentationEvent::Error` ближайшего turn/clear.
