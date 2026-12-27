# Архитектурная готовность к интеграции PlaybackPipeline

> **Исторический документ.** Описывает этап до перехода на FFmpeg (декабрь 2026). Сейчас: [media-engine.md](media-engine.md), [editing.md](editing.md).

Дата: 2026-10-04. Проверены Fasticreator `8835364403ee74b4ac8dade65fdc7e84d314c350`
и Fastiplayer `3345d3b17c734d55bb4f3efcd09dc47220cb6439`; исходные рабочие деревья чистые.
Область: границы подключения движка, непрерывное воспроизведение, время, кадры,
ресурсы, смена документа и существующие тесты. Исходники Fastiplayer изучены,
его сборка и реальное воспроизведение в этом аудите не запускались.

## Вердикт

**Fasticreator имеет основу для адаптера, но пока не готов к подключению полноценного
playback заменой одного mock-provider.** Можно начинать ограниченный пилот одного
источника после согласования времени, lifecycle и пути кадра. Готовность всего
монтажного таймлайна со звуком, несколькими слоями и переходами не подтверждена.

Корневая причина: контракт Fasticreator описывает конечные запросы отдельных кадров,
а Fastiplayer предоставляет живую медиасессию с собственными часами, установкой
источника и обязательствами освобождения ресурсов. Между ними нужен отдельный
владелец интеграции. Раскрывать внутренние поля движка для этого не требуется.

| Область | Готовность | Основание |
| --- | --- | --- |
| Единственный владелец документа, read-only snapshot, typed UI actions | Готово | Provider не получает mutable Project; существующий controller сохраняется |
| Request/session/document gates и защита от поздних CPU-ответов | Готово для текущей модели | Есть функциональные проверки upload и texture mesh |
| Публичная граница движка | Есть | `PlayerWorker`; внутренний `PlaybackPipeline` остаётся закрытым |
| Непрерывное playback и согласование часов | Блокер | UI tick, конечный FrameReady и latest-request coalescing не описывают streaming |
| EOF, замена проекта, закрытие backend | Блокер | Отмена request не равна остановке установленной media session |
| Requested time ↔ фактический PTS | Блокер | Точное равенство времени ответа; нет отдельного actual frame time |
| Монтажная композиция и звук | Блокер для полного таймлайна | В provider уходит неполный visual snapshot, audio plan отсутствует |
| GPU presentation и lease lifecycle | Блокер для прямого GPU-пути | Совпадающие версии есть; shared device и release boundary отсутствуют |
| Backend backpressure и асинхронное пробуждение UI | Требуют работы | Логическая очередь ограничена; фактическая backend work этим не ограничена |
| Готовая сборка независимого адаптера | Требует работы | Production assembly ресурсов частично принадлежит shell Fastiplayer |

## Приоритетные замечания

### 1. Живой playback нельзя выразить потоком одноразовых PreviewFrame

Доказательства: [UI tick](../src/state/player.rs#L246),
[compose](../src/app/mod.rs#L451), [sync](../src/app/preview.rs#L82),
[вытеснение запросов](../src/media/service.rs#L311),
[terminal FrameReady](../src/media/event.rs#L141).

Каждый новый playhead создаёт новую цель и вытесняет прежний PreviewFrame.
FrameReady закрывает request; второй кадр того же request будет отброшен службой.
При задержке декодирования дольше интервала UI обновлений предыдущая работа может
постоянно отменяться до получения результата. Это вывод из контрактов, а не
измеренная неисправность реального адаптера: адаптер ещё отсутствует.

У Fastiplayer часы принадлежат session: audio clock, а без него monotonic anchor
([position_clock.rs](../../fastiplayer/crates/player-core/src/session/position_clock.rs#L49)).
Простая подстановка движка оставит два независимых источника времени.

Нужно разделить явный seek/paused frame request и непрерывное playback. UI хранит
намерение пользователя; адаптер публикует наблюдаемую позицию и состояние движка.
Для пилота одного источника позицию можно отображать из engine clock через явное
преобразование времени. Правило общего времени многослойного проекта — отдельное
решение владельца; его нельзя незаметно спрятать в provider.

### 2. Lifecycle установленной сессии отсутствует на границе Fasticreator

Доказательства: [begin_session](../src/media/service.rs#L149),
[TransportReady](../src/media/event.rs#L76),
[replace_document](../src/app/mod.rs#L252), [EOF](../src/state/player.rs#L281).

begin_session уведомляет provider только через отмену незавершённых requests.
После TransportReady transport request уже закрыт. При замене документа на пустой
проект новый PreviewFrame не нужен: у живого backend нет гарантированного сообщения,
что старую media session необходимо остановить. Аналогично EOF меняет is_playing
в UI, но compose не посылает Pause движку. Для реального backend это риск продолжающегося
старого звука и удержания ресурсов; сегодня mock не воспроизводит звук.

Нужны самостоятельные операции остановки/замены сессии и shutdown, независимо от
наличия requests. Идентичности Fasticreator session/document и engine install/media instance
должны сопоставляться явно. В Fastiplayer уже есть
[exact release](../../fastiplayer/crates/player-core/src/worker/handle.rs#L184) и
[typed shutdown](../../fastiplayer/crates/player-core/src/worker/terminal.rs#L171).
Завершение UI-запроса или закрытие канала не означает завершённого shutdown.

### 3. Requested time и фактическое время кадра смешаны

Доказательство: [take_frame](../src/app/preview.rs#L177) принимает ответ лишь при
`pending.request == request && pending.at == at`.

Реальный кадр имеет PTS источника, который обычно не совпадает с произвольной целью seek.
Если provider честно вернёт actual time вместо target, service закроет terminal request,
а PreviewPipeline сохранит pending: кадр не попадёт в presentation. Если provider
подменит actual time запрошенным, shown time станет недостоверным.

Контракт должен отдельно описывать requested target, actual source/frame PTS,
отображаемое timeline time и правило выбора кадра для seek. Корреляция по request,
session, document и media instance остаётся обязательной. Простое ослабление проверки
равенства без этих смыслов не решает проблему.

`Time` Fasticreator — 35 280 000 ticks/s ([time.rs](../src/model/time.rs#L19)).
У Fastiplayer playback window использует относительную позицию, а frame/source PTS —
абсолютное время источника
([position_clock.rs](../../fastiplayer/crates/player-core/src/session/position_clock.rs#L234)).
Trim, speed, отрицательный/неизвестный PTS и округление требуют явного адаптера.

### 4. Snapshot недостаточен для воспроизведения монтажного проекта

Доказательства: [preview_composition](../src/app/preview.rs#L236),
[PreviewTransform](../src/media/request.rs#L380),
[Transport intent](../src/media/request.rs#L434).

Есть порядок visual layers, пути, source time, часть transform и текстовая строка.
Не передаются crop, независимый ScaleY, effect stack, transitions и text presentation.
Transport получает только at, play/pause и monitor_audio: нет audio clips, их source
mapping, volume/keyframes и плана микширования. Audio-only слои из visual snapshot
исключены. Один source player не выполняет монтажную композицию автоматически.

Для полного таймлайна нужен owned playback plan с раздельными visual/audio ветвями
и правилами смены источников. Composer/mixer владеют исполнением; Project и history
остаются у EditorController. До реализации неподдерживаемые возможности должны
иметь явную capability/причину. Пилот одного источника следует маркировать своим
ограниченным набором возможностей.

### 5. Кадр движка не соответствует FrameImage, а GPU требует своего владельца

Доказательства Fasticreator: [FrameImage](../src/media/frame.rs#L33),
[present](../src/app/presentation.rs#L88), [startup](../src/main.rs#L125).
Сегодня это owned RGBA8 → ColorImage → TextureHandle. Приложение создаётся до
CreationContext и не использует его graphics state.

У движка есть CPU-visible HostPlanar и DMA-BUF
([descriptor.rs](../../fastiplayer/crates/video-core/src/resource/descriptor.rs#L20)).
HostPlanar — плоскости YUV с layout/stride/bit depth, а не готовый RGBA8. CPU-пилот
возможен, но требует проверенного преобразования цвета и времени жизни исходного
ресурса. Альтернатива — существующий
[host-YUV renderer](../../fastiplayer/crates/render-wgpu-video/src/video/mod.rs#L418)
на общем device/queue.

GPU presentation должен удерживать VideoFrameLease, помечать его submitted только
при фактическом GPU submit и освобождать через исходного владельца после завершения
использования. См. [mark_submitted](../../fastiplayer/crates/video-present-core/src/lib.rs#L510),
[lease drop](../../fastiplayer/crates/video-present-core/src/lib.rs#L617),
[queue-completion wrapper](../../fastiplayer/crates/render-wgpu-video/src/resource_provider.rs#L17).
Обычная замена TextureHandle не заменяет этот протокол. Нужны stale/cancel, смена
источника при живом lease, abort до submit, device loss и shutdown с outstanding frames.

### 6. Логический лимит requests не ограничивает реальные workers и ресурсы

Доказательства: [submit](../src/media/service.rs#L163),
[retire_replaced](../src/media/service.rs#L311),
[provider submit](../src/media/provider.rs#L67).

Очередь service имеет лимит 32, но вытеснённый request удаляется из учёта до
подтверждения отмены. Если backend завершает отмену позже, его фактическая работа
может накапливаться при seek flood. Provider::submit возвращает `()`: логический
успех service не означает принятую команду worker или завершённую установку source.

Адаптеру нужны bounded backend queues, отдельный учёт cancelling/retiring ресурсов,
различимые queue full/disconnected/fatal результаты и правило восстановления после
временной перегрузки. Сейчас PreviewPipeline запоминает отказавшую цель, поэтому
QueueFull на paused seek не повторяется автоматически после освобождения очереди.

### 7. Пробуждение и production assembly пока рассчитаны на mock

Доказательства: [создание mock](../src/app/mod.rs#L212),
[pending polling](../src/app/mod.rs#L466), [import repaint](../src/app/mod.rs#L943).
Pending preview/library/tasks опрашиваются через 16 ms; импорт постоянно просит repaint.
После замены на пустой документ owners очищены, а delayed cancel ack сам по себе
не поддерживает repaint: нет гарантии своевременного pump без нового ввода.

Нужна production фабрика адаптера с явными config/capabilities и уведомлением UI
о готовых событиях, включая отмену и shutdown. У движка уже есть
[PlayerWorkerTimelineWake](../../fastiplayer/crates/player-core/src/worker.rs#L142);
для остальных terminal/resource events также надо проверить гарантии пробуждения.

Внешняя граница — PlayerWorker, владеющий session на worker thread:
[snapshot/events/frame lease](../../fastiplayer/crates/player-core/src/worker/handle.rs#L284).
`PlaybackPipeline` — [pub(crate)](../../fastiplayer/crates/player-core/src/pipeline.rs#L498).
Production install: [stage](../../fastiplayer/crates/player-core/src/worker/handle.rs#L159)
→ ReadyToCommit → authorize_install_commit → Installed либо Failed/Cancelled.
`load_prepared_media` документирован как временный test compatibility facade.

Concrete backend factories доступны, но production resource builder
[принадлежит app-egui](../../fastiplayer/crates/app-egui/src/video_pipeline_candidate.rs#L82).
Нужен reusable assembly или Fasticreator-owned assembly через neutral resource contracts.
Audio factories подключаются отдельно: [config defaults](../../fastiplayer/crates/player-core/src/worker.rs#L184)
оставляют missing decoder/output/tempo factories. Переносить весь shell Fastiplayer
в EditorApp ради его builder не следует.

## Что изменилось относительно прежних документов

Текущие lock-файлы обоих проектов фиксируют egui/egui-wgpu **0.36.2**, wgpu **30.0.1**.
Старое расхождение 0.34/0.36 и 29/30 больше не является блокером. Историческая таблица
[ui-readiness §13](ui-readiness.md#13-совместимость-графического-стека-и-путь-кадров)
не описывает текущий checkout. В pinned eframe 0.36.2 default features включают wgpu;
Fasticreator оставляет Renderer по умолчанию. Прежнее утверждение о текущем обязательном
OpenGL/glow-пути также устарело. Общего device/queue и готового GPU adapter это не создаёт.

Fastiplayer требует Rust **1.99** (workspace rust-version, наследуется player-core),
а обычный rustc проекта сейчас **1.97.1**. Toolchain 1.99.0 уже установлен и проверен:
для совместной сборки следует явно выбрать его. Саму совместную сборку ещё надо проверить.
Context7 использован для сверки egui/wgpu integration; детали pinned версии дополнительно
сверены с локальным eframe 0.36.2, поскольку документация main может отличаться.

## Предлагаемые владельцы и порядок интеграции

Это предложение для обсуждения, не утверждённое изменение архитектуры.

| Владелец | Ответственность | Граница |
| --- | --- | --- |
| EditorController | Документ, история и ревизия | Read-only snapshot и прежние команды |
| Fasticreator PlaybackAdapter | Worker, install receipts, media identities, lifecycle | Typed play/pause/seek/session replacement и наблюдаемый playback state |
| Timeline planner/orchestrator | Project↔source mapping, активные sources, общий project clock | Owned visual/audio playback plan; для пилота один source |
| Media opener/backend assembly | Неблокирующая подготовка source, factories, bounded work | PreparedMedia и staged resource contracts |
| Graphics presentation owner | Shared device, conversion/import, frame leases и render completion | CPU image либо GPU surface с явным release |
| UI PlayerState | Намерения, requested seek, отображаемое наблюдаемое состояние | TransportAction; без второго независимого real playback clock |

1. Согласовать границы времени, lifecycle и CPU/GPU пути; проверить assembly на Rust 1.99.
2. Отдельной архитектурной правкой добавить session lifecycle, actual/requested time,
   continuous playback и wakeup/backpressure semantics. Сохранить mock как тестовый provider.
3. Подключить один локальный trimmed video+audio source: staged install, Play/Pause,
   Seek, EOF, смена проекта и освобождение кадра. Доказать decode → render.
4. Отдельно расширить playback plan до нескольких sources, visual composition и audio mix;
   затем эффекты/текст/переходы согласно capability. Это больше, чем подключение плеера.

Новая логика должна жить в отдельных модулях адаптера/плана/presentation, а не увеличивать
`src/app/mod.rs` (сейчас 1626 строк). Encapsulation движка сохраняется.

## Тесты приёмки интеграции

Существующая база полезна: `mock_frame_reaches_the_presentation_adapter`,
`split_second_clip_and_latest_seek_reach_preview_without_selection` проверяют upload;
`rapid_ruler_seeks_reject_late_frames_and_paint_only_latest_texture` проверяет mesh.
Это synthetic pixels, а не доказательство реального decode/audio/GPU release.

Перед объявлением интеграции готовой нужны наблюдаемые результаты:

- Настоящий короткий video+audio файл → Play → несколько различимых decoded кадров
  доходят до upload/render; audio sink получает правильные samples.
- Декодирование медленнее UI cadence: playback показывает новые кадры, очередь ограничена.
- Seek между кадрами при 30000/1001, source offset и speed: корректный actual frame/time,
  отсутствие вечного pending и старых кадров после смены цели.
- Play → подтверждённый transport → New/Open Empty: backend/audio остановлены,
  старая media instance и leases освобождены; EOF также останавливает backend.
- Delayed cancellation и быстрые seeks: bounded фактическая work, capacity восстанавливается,
  latest frame достигает renderer; QueueFull и disconnected видны раздельно.
- Paused seek, idle thumbnail и cancellation в пустом проекте будят UI без ручного
  нового ввода; после завершения окно перестаёт запрашивать frames.
- GPU: abort до submit, exactly-once release, queue completion, смена source с outstanding
  lease, stale frame и device loss дают корректный release исходному владельцу.
- Для полного таймлайна: split/trim/speed, два слоя, crop/ScaleY/text/effect/transition
  и audio-only/mixed/gap исполняются либо имеют явную unsupported capability.

Тест с fake обязан проверять результат и accounting; реальный adapter test — именно
decode → presentation/render. Assertions только на вызов метода или pending недостаточны.

## Выполненная проверка

- `cargo test --workspace --all-targets -- --skip visual_tests --skip capture_`:
  **608 app + 21 UI crate = 629 passed**, 0 failed; 11 app tests отфильтрованы.
- `cargo check --workspace --all-targets`: успешно.
- `cargo fmt --all --check`: успешно.
- Исходники production не менялись. Raster/golden, native playback, Fastiplayer tests,
  общая сборка, GPU import и реальная audio/video синхронизация этим прогоном не проверены.

Обновлены документация и память о текущих версиях/ограничениях; интеграция не реализована.
