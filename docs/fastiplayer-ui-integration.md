# Передача UI fastiplayer

> **Исторический документ.** Описывает этап до перехода на FFmpeg (декабрь 2026). Сейчас: [media-engine.md](media-engine.md), [editing.md](editing.md).

Дата приёмки: 2026-09-30. Область: Fasticut 0.1.0, egui/eframe 0.36, синтетические медиасервисы.
Документ описывает существующий контракт и явно отмечает необходимые расширения. Он не
подтверждает готовность декодирования, композитинга, encoder-а или полного паритета CapCut.

Архитектурный чекап текущих Fasticut/Fastiplayer от 2026-10-04:
[готовность PlaybackPipeline](playback-pipeline-readiness.md). Он уточняет блокеры
continuous playback, actual PTS, session lifecycle и GPU ownership. Версии egui/wgpu
теперь совпадают; это не означает готового адаптера.

## Владельцы состояния

| Состояние | Единственный владелец | Граница |
| --- | --- | --- |
| Монтажный документ, ревизия, history, savepoint, открытая gesture transaction | `editor::EditorController` | `document()` только read-only; `EditorAction`/`EditorCommand`, Undo/Redo, `replace_document` |
| Sources, clips, streams, links, markers, keyframes, effects и transitions | `model::Project` внутри controller | Валидирующие model methods; панели не получают `&mut Project` |
| Requested playhead, playback и audio monitoring | `state::player::PlayerState` | `TransportAction`; `TransportReady` не переписывает playhead |
| Focus, selection, временный drag, раскрытые lanes | `UiState` | UI-state methods; не сериализуются в проект |
| Пути проекта, unsaved question, offline IDs, file-worker lifecycle | `app::save_flow::SaveFlow` | `FileMenuChoice`, `UnsavedAnswer`, события записи/загрузки |
| Незавершённый импорт | `library::ImportQueue` | Queued → analysis → подтверждённый `SourceReport` → `AddMediaSource` |
| Request IDs, session generation, in-flight accounting, актуальность | `media::MediaService` | `submit`, `cancel`, `pump_into`, `begin_session`, `set_document` |
| Последняя разрешённая цель preview | `app::preview::PreviewPipeline` | Snapshot документа; gate по request/document/time |
| Preview texture | `app::presentation::FramePresentation` | `present`, `current`, `clear`; панели заимствуют handle |
| Library textures/waveforms и pending content keys | `app::library_media::LibraryMediaPresentation` | Ограниченные кэши, `MediaContentKey`; read-only `LibraryVisuals` |
| Export/caption snapshot и task phase | `export::ExportQueue` / `app::auto_caption::AutoCaptionQueue` | Typed UI actions → queue → `MediaEvent` |
| Размеры/видимость панелей, UI scale | `workspace::Workspace` | Отдельный TOML; настройки окна не меняют проект |

`EditorApp` маршрутизирует действия и ответы. Дополнительный mutable документ у медиапровайдера,
панели, worker-а или fastiplayer session создавать нельзя. Owned snapshot экспортной задачи —
не второй редактируемый документ.

## Команды, события и ошибки

`MediaProvider` не зависит от egui: `capabilities`, `submit(&MediaRequest, MediaClock)`,
`drain(MediaClock, &mut Vec<MediaEvent>)`, `cancel(RequestId, CancelReason, MediaClock)`.
Все три рабочих вызова обязаны возвращаться без ожидания декодирования/I/O/GPU. Сам trait
сейчас не требует `Send`/`Sync`; перенос worker-а между потоками не является обещанием API.

| Intent | Ответ | Входные данные |
| --- | --- | --- |
| `AnalyzeSource` | `SourceAnalyzed` / `Failed` | Непустой `MediaPath`; до ответа source в документе отсутствует |
| `Thumbnail` | `FrameReady` | `ResolvedMediaSource`: ID, optional checked path, intrinsic video size, время и target size |
| `Waveform` | `WaveformReady` | Разрешённый источник и source range |
| `PreviewFrame` | `FrameReady` | Timeline time, размер/качество проекта, owned `PreviewComposition` |
| `Transport` | `TransportReady` | Requested time, Playing/Paused, monitor audio |
| `LongTask` | `Progress`, `TaskFinished` | **Только `TaskWork` units для simulation**, не данные encoder-а |
| Отмена | `Cancelled` | ID и причина; возможен уже завершившийся поздний ответ |

`SubmitError::Unsupported(reason)` и `QueueFull { limit }` различимы. `CancelError::UnknownRequest`
не равен успешной отмене. Отказ и отсутствие ресурса не превращаются в «готово». Ошибки
`MediaFailure` показываются владельцем соответствующей задачи/поверхности; terminal result
закрывает pending accounting. Provider не должен бесконечно скрывать fatal error как loading.

## Время и source/timeline mapping

Документ использует `Time`: signed `i64`, **35 280 000 ticks/s**. Это не миллисекунды и не
номера кадров. `FrameRate` и `Speed` — точные рациональные дроби, включая 30000/1001.
`MediaClock` — секунды часов UI-frame, используется управляемым mock; реальный executor может
использовать свои часы для выполнения, но не подменять document time.

Диапазоны полуоткрытые `[start, end)`. `Clip::source_time_at(timeline_time)` — единственное
отображение времени источника: `source_start + (timeline_time - clip.start) × speed` с проверкой
арифметики и округлением тиков в model. Preview выбирает активные слои по документу и времени,
не по selection. Audio-only stream не считается visual layer. Keyframe time — clip-local,
ноль соответствует началу клипа; `Clip::evaluated_style_at` — общий Hold/Linear evaluator.
Pixels/points и декоративная минимальная ширина плашки не меняют duration/trim/source range.

Реальный адаптер PTS обязан явно преобразовать timebase fastiplayer в `Time`, обработать
неизвестные/отрицательные PTS и округление; перенос raw PTS как будто это ticks запрещён.
Такой адаптер и рассинхронизация audio/video пока не проверены.

## Ревизии, отмена, offline и поздние ответы

`MediaService` выдаёт ID, `SessionGeneration` и `DocumentStamp`, caller не конструирует их сам.
Ревизия controller растёт и при Undo/Redo; New/Open начинает новую media session, закрывает
task mappings, очищает selection, preview и library presentation старого проекта.

`Actuality::SessionAndDocument` отклоняет ответ на старый монтаж; `SessionOnly` позволяет
source analysis/cache пережить монтажные изменения. Для thumbnail/waveform актуальность
содержимого дополнительно проверяет `MediaContentKey` (source ID + сессионная content revision).
Relink, повторный ID после Undo и ветвление истории не могут присвоить прежнюю текстуру новому
файлу. Content revision не входит в JSON и не делает документ Dirty сама по себе.

Seek coalesces старые PreviewFrame и Transport. Pipeline дополнительно сверяет ID, document
и requested time. Поздние кадры после новой цели/смены session отбрасываются до texture upload.
Отмена long task показывает Cancelling до ответа executor; поздний Progress не оживляет terminal job.
Отмена должна освобождать реальные decoder/frame leases у будущего executor даже если UI уже
отказался от результата.

После Open `SaveFlow` сообщает missing source IDs. Активный visual layer с таким ID блокирует
preview как Offline до submit, неактивный source не блокирует другие кадры. Gap показывает
No frame; отсутствие legacy path само по себе не является Offline. Проверка исчезновения
файла уже после Open и ошибок открытия реального decoder-а остаётся задачей provider-а.

## Владение кадром, текстурой и threading

Сегодня путь: owned `FrameImage { RGBA8, width, height, FrameOrigin }` → `ColorImage` →
`Context::load_texture` → owned `TextureHandle` → mesh preview. Размер буфера проверяется.
`FrameOrigin::Simulated` явно подписан в preview/thumbnail; UI не определяет происхождение
по пикселям. Presentation заменяет/освобождает старый handle; panels только рисуют его.

Все обращения к egui, controller и caches идут на UI thread. File writing выполняет отдельный
worker с owned bytes/snapshot; результат записи применяется к тому savepoint, который реально
записан. Правки во время записи сохраняют Dirty. Atomic replacement не сообщает Saved до
подтверждённого успеха. Системные rfd-диалоги синхронные и проверяются вручную отдельно.

Реальный provider должен владеть своими workers, bounded queues, shutdown и decoder resources;
готовые события вычитываются UI без ожидания. Передача immutable payload через очередь не
даёт worker-у права менять документ или загружать egui texture.

**Реальный GPU/zero-copy путь не проверен и не реализован этим контрактом.** Здесь нет GPU
frame lease, native texture import, shared device contract, fence/synchronization, generation-aware
release, NV12/P010 planes, color/HDR conversion или device-loss recovery. Eframe отображает
UI и CPU-upload mock-текстуры; pinned eframe 0.36.2 по умолчанию использует wgpu.
Это не доказательство аппаратного decode или zero-copy. Для
fastiplayer GPU frame потребуется отдельный явный контракт владения и release после завершения
использования renderer-ом, с tests stale/cancel/device-loss, до объявления поддержки этой capability.

## Capabilities и точки замены mock

1. `EditorApp::build` создаёт `MediaService(Box<MockMediaProvider>)`. Подставляется адаптер
   `MediaProvider`; UI/provider-route tests уже используют подставного executor-а без доступа к Project.
2. `MediaCapabilities` объявляет SourceAnalysis, Thumbnails, Waveform, PreviewFrames, Transport,
   LongTasks отдельно; неподдерживаемые controls показывают причину. Поддержка mock не доказывает
   hardware/backend capability. После замены real provider должен объявлять только проверенные пути.
3. `PreviewComposition` передаёт ordered visual layers, resolved media/text content, source time и
   `PreviewTransform` (scale, position, rotation, opacity, uniform scale, blend). Он **не передаёт весь
   creative graph**: crop, независимый ScaleY, effect stack, transitions и text presentation не образуют
   полноценный renderer contract. Их расширение и проверка — отдельная работа до композитинга.
4. CPU preview можно подключить через нынешний `FrameReady`/`FrameImage`; zero-copy требует
   описанного выше расширения presentation boundary. Ошибки/очередь/session gates сохраняются.
5. Caption/export capabilities и snapshots принадлежат отдельным queues. `LongTasks Supported`
   само по себе не включает реальный export. Production export сейчас Disabled, simulation явно
   обещает отсутствие video file. Реальный экспорт потребует отдельного executor boundary.

## Экспортный снимок

`ExportSnapshot` содержит clone `Project`, `DocumentRevision`, `ExportRequest`: output path,
range, frame size, rational FPS, format/container/codec, quality, audio include/omit.
Снимок не меняется при последующем монтаже; retry сохраняет тот же снимок. Поздние task events
проверяются по request mapping; New/Open закрывает задачи прежней session.

**Текущий provider получает только число units `LongTask`, а не ExportSnapshot.** Нельзя
подключить encoder, объявив прежнюю simulation production export: нужен отдельный typed API,
передающий snapshot/paths и возвращающий подтверждённый output artifact либо typed error,
с cancel/progress, source availability preflight и atomic output policy. Этот путь ещё не реализован.

## Проверяемая передача

Interaction tests: `src/app/acceptance_tests.rs`, `src/app/acceptance_tests/failures.rs`.
Они запускают тот же `EditorApp::compose` через egui 0.36 `Context::run_ui`, подают pointer/key/wheel,
находят controls в нарисованном кадре и проверяют реальный JSON, документ, texture mesh и task result.
Проверки чистых структур не заменяют эти маршруты. Протокол, итоговые статусы, скриншоты и
остаточные риски: [ui-final-acceptance.md](ui-final-acceptance.md).

## Общий UI-крейт и visual regressions

`crates/fasticut-ui` зависит только от egui и содержит отдельные painter-модули icons,
timeline_icons, import_tile, empty_hint. Его API принимает геометрию/подписи/разрешённые цвета,
не Project или media service. Input/focus/Availability остаются у app widgets; ImportFiles
идёт прежним маршрутом в app/controller. Границы CPU media/preview/export не менялись.

`src/app/visual_tests.rs` рисует настоящий eframe root UI и имеет 34 fixed Fasticut raster
baselines плюс pointer/AccessKit Import/Retry/provider tests. Это UI renderer testing,
не тестирование fastiplayer GPU leases, decode, zero-copy или encoder. Происхождение
референсов и CapCut blockers: [visual-parity/README.md](visual-parity/README.md).
При замене mock-а реальным provider-ом нужно также актуализировать честные empty-state
подписи о simulation; сегодня в приложении есть только mock.

## Настоящий reference editor в Wine

По уточнению владельца актуальный CapCut Desktop 9.5.0.4050 работает в проектном
gitignored prefix: настоящий import → timeline → playback → H.264/AAC MP4 export
проверен повторно в свежем окружении. [Снимки, версия, DPI, матрица и доказательства](references/capcut-local/README.md).
Это отдельный reference setup: медиадвижок/capabilities Fasticut не изменились,
исторические 9.2 blockers и полный визуальный/функциональный паритет не сняты.
