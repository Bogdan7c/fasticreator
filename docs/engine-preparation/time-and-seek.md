# S06 — время проекта, источника и приёмка seek

> **Исторический документ.** Описывает этап до перехода на FFmpeg (декабрь 2026). Сейчас: [media-engine.md](../media-engine.md), [editing.md](../editing.md).

Реализовано 2026-10-05. Это контракт подготовки; runtime workers/UI transport
и GPU rendering ещё не подключены.

## Владельцы и единая формула

`model::time::mapping` владеет `ProjectTime`, `SourceTime`, `ClipTimeMapping`.
Оба timestamp-типа хранят signed `Time` с базой 35 280 000 тиков/сек.
`Clip::source_time_at` и `PlaybackClip::time_mapping` используют один mapping:

- source = trim + round((project − clip.start) × rational speed);
- project = clip.start + round((source − trim) / rational speed).

Source/project не взаимозаменяемы. Mapping не владеет документом, часами,
поколениями, worker или presentation. Он допускает экстраполяцию для preroll;
`contains` отдельно проверяет полуоткрытый timeline interval. Seek request
принимает только активную позицию клипа: gap/end обрабатывает будущий scheduler.
Ошибочный request сохраняет прежнее ожидание. End проекта не превращается
в seek за пределы последнего клипа: общий clock остановит проект в S07/S15.

Округление сохраняет прежний контракт модели: ближайший тик, половина от нуля,
ненулевой результат не исчезает (минимум ±1 тик). Обратимость ограничена этим
разрешением; exact равенства target и actual PTS не требуется. Все операции
checked; ошибка сохраняет `ModelError`, а не насыщается нулём/MAX. Исправлен
старый overflow в `Time::rounded_division`: частное/остаток вместо удвоения
огромного i128 числителя, без изменения правила округления.

## Engine timebase и кадр

`playback::time::EngineTimebase` принимает реальный `media_core::TimeBase`,
проверяет ненулевые numer/denom и преобразует signed `TrackTimestampUnits`.
Raw units → тики и обратное преобразование используют указанное округление.
`source_units` даёт представление цели в базе engine; adapter обязан сохранить
исходный `SeekTarget.source` и получить covering frame через preroll, даже
если округлённые units попадают на следующую границу. Это не обещание exact PTS.
`TrackTimestamp::to_media_time` не используется: он теряет отрицательный PTS.

`FrameTimestamp::from_engine(None)` даёт `Unknown`, а не target/ноль.
Known хранит фактическую signed source-позицию с разрешением тика редактора.
TrackId не подтверждает montage identity; проверка выбранного stream и полных
session/media identities принадлежит будущему protocol S10.

`FrameCoverage` — валидный полуоткрытый interval [actual PTS, end).
End поставляет decoder: следующая известная PTS либо достоверная duration
кадра/контракт источника. Номинальный FPS не заменяет VFR coverage. End <= start
отвергается. Unknown coverage не подтверждает seek; при EOS или невозможности
установить coverage исполнитель обязан выдать terminal refusal.

## Приёмка и ресурсы

`SeekAcceptance` владеет только monotonic generation и одним pending request.
`request` возвращает `SeekTarget` с раздельными project/source целями и ключом
clip + generation. Один owner живёт на протяжении замен plans; его поколение
не сбрасывается. Полные document/plan/session/media identities фильтруются S10
до этой границы. Переполнение поколения — явный отказ, не повтор старого ключа.

`accept` разрешает доставку только для текущего ключа, Known PTS, совпадающего
coverage.start и coverage, содержащего source target. Early означает
coverage.end <= target; late — coverage.start > target. Unknown, stale, early,
late, missing/inconsistent coverage оставляют pending и не меняют поверхность.

Signed preroll сам по себе не ошибка: отрицательный actual PTS может быть
подходящим, если его достоверный coverage содержит цель (например кадр через
нулевую границу). Negative-only interval до target отвергается. AcceptedFrame
сохраняет actual_source и обратную проекцию shown_project без clamp; displayed
PTS не подменяется requested project time. Requested project position остаётся
отдельным полем. При trim показанный кадр может начинаться раньше clip.start.

Подходящий кадр завершает приёмку и возвращается как `Ready`. Ошибка обратной
проекции снимает pending с `Failed`. `refuse` снимает только совпадающий request
и возвращает конкретную причину (unavailable/EOS/cancel/error); stale refusal
не снимает новый seek. Завершение приёмки не означает GPU submit/completion.
Все исходы `accept` возвращают исходный frame payload caller-у: приёмка не
освобождает leases и не скрывает ответственность presentation/worker за release.

## Доказательства и продолжение

`src/playback/seek/tests.rs`: owned plan → mapping → engine PTS → acceptance →
recording presentation. Для 30000/1001, trim 100 frames, speed 3/2 и target между
кадрами actual frame 102 доставляется, pending завершён, actual/source target
и shown/requested project times различаются честно. Отдельные сценарии:
negative/unknown/stale, exclusive end, absent source/terminal errors, overflow,
preroll через ноль, payload release ownership и plan/document non-interference.

[Evidence S06](evidence/S06/validation.json), [handoff](../../user/prep/sessions/S06.md).
Recording consumer доказывает доставку, а не рендер. GPU readback усилит сценарий
в S29; clock S07 использует эти типы/mapping, не копирует формулы.

## Исправления по ревью (2026-10-07)

- Кадр, который начинается после цели seek, завершает seek (`AfterTarget` удалён): decode стартует с keyframe не позже цели либо с начала stream, поэтому раньше уже ничего не придёт; seek до первого PTS источника больше не зависает.
- Для `FrameCoverage` контракт прежний: `coverage.start()` обязан равняться PTS кадра (`InconsistentCoverage` иначе); owner coverage строит его из того же timestamp.
- `acknowledge_audio` возвращает `AudioAckOutcome` (`Completed`/`NoPending`/`Stale`/`NotAudioGate`), `refuse` — `RefusalOutcome` (`Cleared`/`NoPending`/`Stale`); выбор completion gate — явный `match` по `SelectedStream` без wildcard (сгенерированный текст, как и video, подтверждается кадром worker-а).
- `EngineTimebase` использует const-проверенный `TICKS_PER_SECOND_U64`.
