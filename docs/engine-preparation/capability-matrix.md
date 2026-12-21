# Возможности подготовки — после S05

> **Исторический документ.** Описывает этап до перехода на FFmpeg (декабрь 2026). Сейчас: [media-engine.md](../media-engine.md), [editing.md](../editing.md).

Дата: 2026-10-05. Эта матрица описывает текущий Fasticut, а не обещания
скопированных библиотек. Runtime factories и новый shell ещё не подключены.

| Объект / операция | Данные плана | Текущая возможность | Доказательство / причина |
| --- | --- | --- | --- |
| Visual/audio active queries | Полные отдельные ветви | supported | Consumer получает все активные ClipId; полуоткрытые интервалы, gaps и overlap |
| Порядок visual layers | Исходный layer_order | supported | Output снизу вверх; порядок overlap внутри дорожки сохранён |
| Порядок audio instances | Исходный порядок дорожек/клипов | supported | Три одновременных экземпляра одного source с разными trim/speed |
| Keyframes / evaluated style | Все ключи, обе scale оси, crop, audio/visual style | supported для evaluation | Единственный evaluator модели; consumer наблюдает Hold/Linear и volume |
| Media metadata / chosen streams | Content identity, optional path/geometry, выбранный поток | supported для передачи | S04 consumer tests; отсутствующее не выдумывается |
| Decode video/audio | Clip/source передаются provider-у | unavailable | PreparationCapabilities: ExecutorNotConnected; Supported decode без path отвергается |
| Text/title/subtitle rendering | Полный текст и presentation | unavailable в новом runtime | Контракт сохранён; реальный renderer не подключён |
| Visual/audio style execution | Полный style и keys | unavailable | Evaluation не означает применение в renderer/mixer |
| Compose layers / mix audio | Все instances сохранены | unavailable | Нет подключённого runtime compositor/mixer; число layers не означает исполнение |
| Known effects / transitions | Ordered IDs, kinds, parameters, enabled, endpoints/duration | unavailable для runtime execution | Существующий SyntheticPreview означает образец панели; effect на кадр не применён |
| Unknown effects / transitions | Сохраняются полностью, включая disabled | unavailable | UnknownEffect / UnknownTransition; конкретные IDs остаются в отчёте |
| Управляемый capability executor в тестах | Получает полный read-only subject | simulated | Проверяет contract/report; не доказывает rendering или GPU |
| Фактическое происхождение картинки | Отдельный FrameImage::origin | Не выводится из capabilities | FrameOrigin остаётся у output; report кадрами не владеет |
| Decode → GPU render / native DMA-BUF | Контракты перенесены ранее | not-verified | Проверяется последующими этапами; S05 не исполняет pipeline |

`PlaybackPlan::capability_report(&executor)` содержит owned `CapabilityEntry`:
конкретный Plan/ClipId/(ClipId, EffectId)/TransitionId, операция, Required /
InactiveTrack / DisabledEffect, Supported / Simulated(reason) / Unavailable(reason).
`required_unavailable()` возвращает требуемые отказы; отсутствие таких отказов
не является доказательством real execution, simulated и supported различаются.
Provider сообщает возможности, а не успешный результат операции.

`PreparationCapabilities` разрешает только реализованные plan queries и model
keyframe evaluation (эти две операции оценивает сам plan); execution недоступен.
При real decode без source/path отчёт сохраняет отказ. Unknown creative kinds
не могут стать supported/simulated из-за заявления provider-а. Для known kinds
synthetic panel support не переносится автоматически в ApplyEffect/ApplyTransition.

План сохраняет hidden/muted дорожки; active output фильтрует только участие.
Для video/text visible управляет изображением, mute его не скрывает. Для audio
звук выключает только mute — владелец подтвердил это правило в S05; visibility
его не выключает. Lock, selection и viewport не участвуют в queries/report.
Все clips одного MediaId остаются отдельными instances. Transition time windows
не выдуманы: model задаёт endpoints/duration, execution/anchor пока вне S05.

Тесты: `src/playback/plan/tests/{active,capabilities}.rs` и S04 `tests.rs`.
Evidence: [S05 validation](evidence/S05/validation.json).

## Исправления по ревью (2026-10-07)

- Transition без исходящего клипа в плане получает `CapabilityReason::MissingOutgoingClip` (usage Required) вместо молчаливого Required; source и дорожки клипов ищутся по индексам, построенным один раз.
