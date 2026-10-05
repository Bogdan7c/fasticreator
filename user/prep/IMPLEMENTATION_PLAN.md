# Подготовка Fasticut к Fastiplayer: план и промпты отдельных сессий

Дата: 2026-10-04. Основание: user/prep/README.md. Документ описывает будущую реализацию; наличие плана не означает, что этапы выполнены.

## 1. Как работать с планом

1. Открывай **новую сессию для каждого S01–S30**, прикладывай этот Markdown и копируй соответствующий блок «Промпт» целиком. Общий протокол раздела 5 применяется к каждому промпту.
2. Выполняй сессии по порядку. Следующая начинается после выполнения критерия готовности предыдущей. Аппаратный пункт с честным статусом «не проверено: нет окружения» не блокирует подготовку границ, но блокирует заявление о проверенном аппаратном playback.
3. Агент читает общий контекст, свой раздел и актуальную передачу состояния в репозитории. Не нужно повторно исследовать весь проект и читать все предыдущие отчёты.
4. После каждой сессии остаются код, проверки и короткий handoff на диске. Передача контекста не зависит от истории чата.
5. Если объём выходит за пределы этапа, агент **до существенных правок** выделяет Sxx-a/Sxx-b с отдельными критериями и промптами. Выполненная часть оставляет проект собираемым; следующий основной этап ждёт обе части.

**Гарантировать отсутствие автоматической компакции невозможно:** это зависит от окна модели, инструментальных ответов и сложности ошибок. План снижает риск одной задачей на сессию, ограниченным исследованием, короткими отчётами и ранним дроблением. Не следует ждать исчерпания контекста для записи handoff.

Приоритет: явные решения владельца → применимые AGENTS.md → исходный README → этот план. Фактический код уточняет расположение API; расхождение с архитектурой нужно объяснить, важное решение обсудить. План не разрешает молча менять scope README.

## 2. Общий контекст и результат

Fasticut уже имеет монтажный документ, controller/history/savepoint, keyframes, effects/transitions, файловые сценарии, egui UI и синтетические медиасервисы. Текущий preview запрашивает отдельные RGBA-кадры; PlayerState::tick двигает время от UI. Это не continuous playback contract.

Fastiplayer предоставляет живые worker-сессии, staged install, кадры с PTS и обязательства освобождения GPU-ресурсов. Между этими моделями нужны отдельные владельцы плана, времени, сессий и presentation. Заменой одного mock-provider задача не решается.

**Результат подготовки:** самостоятельный Fasticut workspace с библиотеками движка, новым Linux shell, полным runtime-планом монтажа, общими часами, playback-адаптером и проверенными границами на управляемых исполнителях и тестовых кадрах.

Утверждённые решения:

- Проверяемая система — **Linux**. Владелец подтвердил: Windows/macOS — отдельный этап.
- Донор: /home/bogdan/projects/fastiplayer, строго commit **a6d0c0d2d876c7916e6346c79fd7be9684d45b67**. Fastiplayer не изменяем. На дату плана его рабочее дерево содержит незакоммиченные изменения: текущие файлы оттуда не копировать.
- Переносим библиотеки, необходимое локальное замыкание, tests/shaders/resources/licenses. Build/test не обращаются к соседнему checkout. Исходный перенос отделён от редакторских адаптаций.
- Toolchain — **Rust 1.99.0**. Graphics baseline: egui/egui-wgpu/egui-winit **0.36.2**, wgpu **30.0.1**, winit **0.30.13**; совместимость итогового lock проверяется.
- Native eframe shell заменяется адаптацией Fastiplayer. EditorApp::compose остаётся единым путём UI для native и headless.
- Hardware path сохраняет DMA-BUF/zero-copy. Software path передаёт HostPlanar YUV в GPU, где shaders выполняют цветовую конверсию. **CPU-конверсию реального видео в RGBA не добавляем.** Существующая явно подписанная RGBA-синтетика UI допустима как временная тестовая совместимость.
- Общими часами владеет редактор: с аудио — реально потреблённые сэмплы **общего выхода**, без аудио — монотонное время. Worker не имеет конкурирующего master clock.
- Позднее видео пропускается. Audio underrun замораживает часы; восстановление не создаёт скачка. Звуковой gap заполняется тишиной; monitor-off не останавливает время.
- Playback-значимая монтажная правка ставит проект на паузу, заменяет план и запрашивает новый кадр на прежней позиции, ограниченной новой длительностью.

**За пределами подготовки:** реальные opener/decode/audio-device factories, настоящий mixer, многослойный compositor, исполнение текста/эффектов/переходов, экспорт видео. Данные и контракты для них передаются полностью; capabilities честно отмечают неисполняемые элементы. Следующий этап отдельно доказывает **файл → decode → render**, software fallback и реальную audio/video синхронизацию.

## 3. Архитектура для всех сессий

| Владелец | Состояние и обязанности | Граница |
| --- | --- | --- |
| EditorController | Документ, revision, история, savepoint, жесты | Read-only данные для owned snapshot; результаты действий |
| Планировщик в src/playback | Immutable PlaybackPlan, visual/audio ветви, активные instances | План, capability report, project/source mapping |
| Общие часы в src/playback | Position, Play/Pause/Seek, buffering, audio/monotonic mode | Clock snapshot, source presentation deadlines |
| PlaybackAdapter | Workers, staged install, correlation, cancellation, bounded work, shutdown | Typed results, snapshots, continuous frame stream |
| Presentation в src/playback | Кадры, materializers, GPU cache, leases/retiring resources | Prepared draw; actual submit/completion receipts |
| Shell в src/shell | Окно, ввод, shared GPU device/queue, submit, surface, wake | UI frame, placement, submit/completion/failure events |
| UI / PlayerState | Намерения, scrubbing, zoom, monitor, отображение | Transport actions; самостоятельных playback-часов нет |
| MediaService | Конечные analysis/thumbnail/waveform/background tasks | Существующие request/results, без continuous playback |

Названия новых методов/типов — предлагаемые роли, не требование создать API с точным написанием. Сначала сверяться с API донора. PlaybackPipeline остаётся private внутри копии player-core; внешний фасад — PlayerWorker и нейтральные контракты.

Обязательные инварианты:

1. Worker/presentation не читают изменяемый документ. План owned, не зависит от selection и не входит в project file/history.
2. Document identity, revision, plan generation, worker session, media instance и seek generation имеют разные смыслы. Их нельзя объединять.
3. Requested seek, actual source PTS и наблюдаемая project position различны. Unknown PTS не превращается в ноль и не подтверждает seek.
4. Ack Play подтверждает команду, а не завершает frame stream. Lifecycle действует независимо от pending requests.
5. Capacity учитывает active/cancelling/retiring работу до подтверждённого завершения. Desired latest target не равен очереди отправленных команд.
6. Lease submitted только после actual GPU submit. Release — исходному owner; до submit abort, после submit completion либо отдельная доказанная device-loss процедура.
7. Gap, EOF source и EOF проекта различаются. Retained старый frame не подтверждает новую цель/план.
8. Каждый модуль владеет своими инвариантами; central modules не раздуваются. Документ/history, I/O, scheduling и форматирование не смешиваются.

### 3.1 Проверенные точки текущего Fasticut

Исследованный HEAD: **7d48f978f15e60e7b85480219b15bbfbaa76b33c**. Это baseline исследования, не указание откатывать будущие изменения.

| Участок | Точка входа и риск |
| --- | --- |
| App / UI | src/app/mod.rs: EditorApp, compose, transport routing, replace_document; большой файл, новая логика выносится |
| Часы | src/state/player.rs: PlayerState::tick; src/state/ui_state.rs: tick_playback |
| Preview | src/app/preview.rs: PreviewPipeline, preview_composition; one-shot и exact target equality не подходят streaming |
| Texture | src/app/presentation.rs: FramePresentation; TextureHandle drop не заменяет release lease |
| Документ | src/editor/controller.rs, outcome.rs; revision растёт и от неповлияющих на playback changes |
| Time / evaluator | src/model/time.rs, rational.rs, project/mod.rs, keyframe.rs; 35 280 000 ticks/s, rational speed/FPS, общие model правила |
| Media identity | src/model/media/content.rs; content key защищает Undo/ветвление/relink, одного MediaId мало |
| Native старт | src/main.rs; fixtures/window/workspace/list-fixtures CLI |
| Headless/raster | src/app/tests.rs, visual_tests.rs; build_eframe root без обычного 8-point margin |
| Placement | src/ui/preview.rs, preview/canvas.rs, app/panel_chrome.rs; opaque панель может скрыть video-before-egui |

Invalidation нельзя свести к «revision изменилась → Pause». Маркеры, links, lock и неиспользуемые media меняют revision. TrackStateChanged не различает lock/mute/visible. Gesture rollback меняет документ без обычного DocumentChange. Нужна semantic projection/проверка playback-значимого состояния на документных переходах, без полной пересборки на каждом UI frame.

Существующие ключевые tests: src/app/media_tests.rs, preview_transport_tests.rs, acceptance_tests/failures.rs, save_tests.rs, gesture_tests.rs, visual_tests.rs, panel_geometry_tests.rs; src/editor/tests/history.rs. Некоторые tests напрямую вызывают PlayerState::tick — их нужно перевести на observed state, сохранив смысл.

### 3.2 Предварительная карта переноса pinned commit

Для seed-crates player-core, video-frame-contract, video-backend-api, video-present-core, render-wgpu-video, render-wgpu-shell с тестовыми зависимостями проверено замыкание **17 first-party crates**:

audio-core, capability-core, codec-core, fastiplayer-config (каталог crates/config), frame-server-core, media-core, player-core, render-core, render-wgpu-shell, render-wgpu-video, settings-core, settings-derive, video-backend-api, video-core, video-frame-contract, video-present-core, vp9-parser.

С обоими backend-ами и их tests замыкание содержит **24 уникальных first-party crates**: к исходным 17 добавляются audio, demux-api, mpeg-ts-demux, source-core, symphonia-demux, video-ffmpeg, video-vaapi. Dependency patches считаются отдельно. S01 повторно сверяет graph на дату реализации. Не переносить приложение/network/playlist без реальной зависимости.

Применимые patches: cros-codecs/cros-libva, четыре Symphonia patches и wayland-scanner; исходный inventory — docs/dependency-patches.toml донора. Сохраняются исходные лицензии: cros BSD-3-Clause, Symphonia MPL-2.0, wayland MIT. В pinned cros-libva patch отсутствует отдельный LICENSE при заявленном BSD-3-Clause: S01 должен восстановить корректный license text из проверенного upstream provenance и явно зафиксировать происхождение, не объявлять vendor MIT.

Ресурсы/пути: render-wgpu-video/shaders, shell window_corner_mask.wgsl, cros fixtures/test_data, cros-libva test_frame.nv12, symphonia-format-isomp4-patch/fixtures/smooth-piff с PROVENANCE.md. Test scrub_driver читает ../frame-server-core/Cargo.toml; symphonia-demux включает binary fixture соседнего patch crate. **Sibling layout сохраняется.**

Native prerequisites проверяются отдельно: VAAPI/libva/DRM/GBM/pkg-config/libclang, FFmpeg headers/libs/bindgen при feature ffmpeg, CPAL/ALSA/Opus из test closure. Реальное устройство здесь не подключается. Default video-ffmpeg build не требует FFmpeg, enabled ffmpeg feature — требует.

render-wgpu-shell — GPU renderer с surface/device/queue, **не весь оконный shell**. Reference native loop: crates/app-egui/src/app_shell/{mod,event_loop,shutdown}.rs; app_wake.rs; frame_prepare/{sequence,submit,shared_frame_materialization}.rs; state/present_frame_cache.rs. Адаптировать bounded reference-механизмы, не копировать весь app-egui.

В доноре уже есть typed worker receipts, QueueFull/Disconnected, staged install, release_installed_media и timeline wake — переиспользовать. External clock injection отсутствует: нужны position/projection/deadline и wake-planning boundaries, не update_current_position на каждом tick.

GPU: VideoFrameLease::mark_submitted_to_renderer, completion-aware provider wrap_video_backend_for_wgpu_submission и WgpuSubmissionQueueBinding имеют существующую семантику — сохранять. Surface shell не имеет offscreen API: тестовый harness WgpuVideoRenderer с readback строится отдельно. required_wgpu_video_texture_features всегда требует NV12; **проверить, не блокирует ли это software-only adapter**, поддерживающий HostPlanar. Hardware ignored test udmabuf_render_tests требует /dev/udmabuf и подходящий Vulkan/NV12.

## 4. Передача состояния между сессиями

S01 создаёт:

- user/prep/STATUS.md — компактная таблица S01–S30, статус, зависимости, ссылка на handoff; blockers/решения. Целевой размер до 150 строк.
- user/prep/sessions/Sxx.md — отчёт только своей сессии, обычно 60–100 строк; для дробления отдельные Sxx-a/Sxx-b.
- docs/engine-preparation/ — долгоживущие specs, provenance, capability matrix и evidence; без полных tool logs.

Статусы сессии: pending, in-progress, done, blocked. Внешняя проверка имеет отдельный статус not-verified с причиной. Частичное доказательство не превращается в done всей функциональности.

Каждый handoff содержит:

~~~text
Сессия / результат / исходный HEAD
Что работает и какие границы изменились
Точные файлы и ключевые symbols
Инварианты и решения для следующей сессии
Проверки: команда, результат, причина отказа/пропуска
Непроверенное / ограничения / blockers
Serena memories: что обновлено либо почему не требуется
Следующая сессия: что читать и какой готовый API использовать
~~~

Сырые logs/images/readbacks — отдельные evidence files со ссылками. В финал чата не копировать весь план/diff/log. Не коммитить/публиковать автоматически. Pristine import должен иметь проверяемую границу происхождения через manifest/hashes и отдельный набор изменений, даже без commit.

## 5. Общий протокол каждой coding-сессии

Этот раздел — обязательная часть **каждого** промпта.

1. Прочитать применимые AGENTS.md. Serena initial_instructions, если ещё не прочитаны; activate Fasticut; mem:core и только relevant memories. Явно устаревшее знание обновить до правок. Не сбивать активный Serena project параллельной активацией донора.
2. Прочитать STATUS, handoff непосредственных зависимостей и свой раздел. Проверить git status; сохранить пользовательские изменения. При расхождении статуса с кодом проверить точные symbols, не начинать исследование с нуля.
3. **До написания/изменения кода обратиться к Context7** по используемой library/API. Сверить версии с lock/local sources: latest не гарантирует 0.36.2/30.0.1. Недоступность обязательного инструмента сообщить и обсудить; не притворяться, что требование выполнено.
4. Широкое незнакомое исследование делегировать read-only исследователю согласно /home/bogdan/projects/AGENTS.md; независимые bounded направления можно исследовать параллельно. Основной агент принимает решения и правит. Не поручать пересекающиеся записи. Handoff исследователя короткий, с paths/symbols/tests.
5. До правок кратко описать state owners, boundary methods, invariants и tests. Важное отклонение обсудить с владельцем простым языком; утверждённые решения не переспрашивать.
6. Code exploration сначала через Serena symbols/references/implementations; перед API change также diagnostics. Не читать целые длинные files/logs без необходимости. Целые symbols менять символически, когда это точнее patch.
7. Одна сессия — обозначенная граница. Имена по-английски, ключевая production-логика/инварианты документированы по-русски. Без новых positional bool, silent errors, magic constants и доступа к чужим internal fields. Budgets/tolerances имеют владельца, смысл и конфигурацию.
8. Каждая новая boundary: absent resource, active fake/stub, error, edge accounting, non-interference. Дополнительно функциональный результат, не только helper tests. Recording presenter доказывает доставку, **не GPU-render**; финальная приёмка требует actual rendering.
9. Self-review, исправления, targeted tests и затронутые regressions. Goldens/thresholds не меняются для скрытия регрессии; tests не выключаются ради green build.
10. Обновить handoff/status и relevant Serena memories при изменении фактических boundaries/API/workflow/invariants/tests. Будущие намерения не выдавать за implemented architecture. Если memory update не нужен, сказать это явно.

### Проверки и размер сессии

После S03 toolchain задаёт rust-toolchain.toml. Базовые gates:

~~~bash
cargo +1.99.0 fmt --all --check
cargo +1.99.0 check --workspace --all-targets --locked
cargo +1.99.0 test --workspace --all-targets --locked
cargo +1.99.0 build --workspace --locked
git diff --check
~~~

Обычно сначала targeted tests затронутых пакетов/сценариев, затем check/fmt. Полный workspace gate — S03, S09, S17, S21, S26, S29. S30 использует S29 evidence на unchanged HEAD, не повторяя без причины. Feature combinations из S01 — на переносе и связанных backend/GPU changes.

Первый baseline измерить заново. Исторический аудит: 629 non-raster tests; это справка, не новый результат. Raster требует matched native graphics environment; skip не означает pass. Native smoke проверяет действия и реакцию, а не только наличие окна.

Лимит: один owner/boundary, обычно 2–5 production modules плюс tests. Pristine import и namespace migration — механические исключения; ручной анализ всего импортированного кода в той же сессии запрещён. При росте объёма дробить заранее. Следующие Sxx автоматически не запускать.

## 6. Последовательность

| Сессии | Результат | Этап README |
| --- | --- | --- |
| S01–S03 | Инвентаризация, pristine import, independent pinned build | 1 |
| S04–S05 | Полный plan, capabilities, active instances | 2 |
| S06 | Время и достоверный seek | 3 |
| S07–S09 | Общие часы, audio boundary, external engine clock | 4 |
| S10–S15 | Протокол, install, lifecycle, capacity, scheduler, streaming | 5 |
| S16–S17 | Mock playback в UI, paused rebuild после монтажа | 4–5 |
| S18–S21 | Egui boundary, native shell, input/close, placement | 6 |
| S22–S26 | Leases, HostPlanar/DMA-BUF, actual submit/completion, failures | 7 |
| S27–S28 | Wake/idle и diagnostics | 8 |
| S29–S30 | Приёмка, review и финальная готовность | 8 |

## 7. Готовые промпты

### S01. Baseline и карта переноса

**Зависимости:** нет. **Область:** документация/инвентаризация; production не менять.

**Промпт:**

~~~text
Выполни только S01 приложенного IMPLEMENTATION_PLAN.md по общему протоколу раздела 5.
Проверь Fasticut baseline и Fastiplayer commit a6d0c0d2d876c7916e6346c79fd7be9684d45b67 read-only. Не используй dirty working tree донора как источник. Подтверди unique local dependency closure для player-core, frame/backend contracts, presentation, render-wgpu-video/shell и обоих video backends: production/dev/build/optional dependencies, workspace inheritance, patches, shaders, include-файлы, fixtures/licenses/native prerequisites и feature combinations.
Инвентаризацию делегируй bounded read-only исследователям. Создай docs/engine-preparation/import-manifest.md: package/path, причина переноса, commit, licenses/patches/assets, извлечение из git и independent-build check. Сверь предварительный crate count плана по graph. Отдельно укажи neutral renderer и нужные reference app_shell/frame_prepare files; app-egui/playlist/network без зависимости не переносить.
Проверь cros-libva license gap, восстанови нужный upstream license с проверенным provenance в документации будущего переноса. Если это невозможно, явно зафиксируй blocker и спроси владельца, не выдавая все patches за MIT.
Запусти доступные baseline проверки Fasticut, запиши environment/results/ограничения. Создай STATUS.md и шаблон handoff; будущие этапы pending. Готовность: перенос имеет проверенную карту и baseline без скрытых scope изменений. Нет commit/ресурса — обсуди. Заверши handoff, S02 не начинай.
~~~

### S02. Pristine перенос исходников

**Зависимости:** S01. **Область:** исходный перенос, без редакторской Rust-логики.

**Промпт:**

~~~text
Выполни только S02 по общему протоколу. По S01 извлеки выбранные crates, backend/test closure, patches/tests/shaders/fixtures/licenses строго из pinned commit через git objects/archive. Fastiplayer не меняй; dirty/untracked файлы не копируй. Сохрани package names, sibling directory layout и отличие fastiplayer-config от каталога config.
Создай machine-readable provenance с source paths и hashes. First-party MIT и отдельные patch licenses сохраняются; восстановленный S01 upstream license имеет отдельное provenance. Include fixtures и policies/patch inventory переносятся по реальной необходимости, весь application/backlog не копировать.
Исходные Rust-файлы не адаптируй и playback не исправляй. Сохрани pristine baseline для сравнения будущих изменений; commit автоматически не создавай. Проверка: hashes совпадают с извлечёнными git blobs, assets/test paths полны, случайных файлов/секретов нет.
Если механический перенос велик, раздели S02-a core/contracts/render и S02-b backend/tests/patches с отдельными handoffs. Сборку интегрированного workspace выполняет S03 — не объявляй её успешной сейчас. Готовность: перенос воспроизводим из pinned objects, local provenance отделён от будущих адаптаций. Запиши handoff/status.
~~~

### S03. Самостоятельный workspace и toolchain

**Зависимости:** S02. **Область:** manifests/lock/build settings и переносимые resource paths.

**Промпт:**

~~~text
Выполни только S03 по общему протоколу. Закрепи Rust 1.99.0, совместимые graphics версии, workspace.package/dependencies/lints, members/excludes и необходимые patches. Patch crates не должны случайно наследовать first-party license/metadata. Перенеси нужные оптимизационные profiles без ссылок на отсутствующие packages. MSRV/hardware path ради green build не снижать.
Адаптируй local paths и include/test-resource paths внутри Fasticut, сохрани предсказуемый lock. Настоящие Rust-дефекты вне paths локализуй и вынеси отдельным fix этапом. Абсолютных build ссылок на checkout донора не должно быть.
Проверь cargo metadata/tree, workspace check/build/tests/fmt, default и backend feature combinations из S01. Native prerequisites покажи отдельно: отсутствие lib/device не маскировать отключением tests. При недостающих библиотеках объясни точный prerequisite и обсуди способ подготовки окружения.
Докажи independent build на чистой копии переносимых Fasticut files вне донорской папки или равнозначной изоляцией; донор не переименовывать/удалять. Registry dependency допустима; offline build заявляй только при фактической проверке.
Готовность: библиотеки и copied tests работают внутри самостоятельного workspace, prerequisites/blockers честно отмечены. Обнови build memories и handoff; S04 не начинай.
~~~

### S03-fix. Обновление перенесённого test harness cros-codecs

Выделен 2026-10-05 по требованию S03 выносить Rust-дефекты вне paths отдельно.
Самостоятельный workspace и production backend matrix собираются; дополнительный
standalone VAAPI patch suite обнаружил устаревшие test-only API pinned исходников.
Это отдельное исправление тестов, не изменение production clock/frame/lease границ.

**Зависимости:** S03. **Область:** `crates/cros-codecs-patch` test harness.
**До S04:** этот fix должен завершить backend/VAAPI focused gate.

**Промпт:**

~~~text
Выполни только S03-fix по общему протоколу. Читай STATUS, sessions/S03.md и docs/engine-preparation/S03-fix.md. Обнови test-only dummy decoder, codec adapters и общий decode-stream harness под текущие frame/allocation/reset контракты cros-codecs. Не возвращай удалённые production API ради старых тестов. Сохрани функциональные проверки числа/порядка выходных кадров и CRC; hardware ignore не превращать в pass. Отдельный manifest исключён из корневого workspace: focused VAAPI gate должен использовать локальный cros-libva patch через временный Cargo config, не registry libva. Сохрани pristine provenance, изменения тестов описывай как адаптацию. Проверь default, backend и vaapi suites, root workspace all-features tests/check/fmt. Обнови handoff/status/memories; S04 автоматически не начинай.
~~~

### S03-fix-backend. Backend-only feature contract

Выделен 2026-10-05 после test-only адаптации S03-fix: standalone
`--features backend` обнаружил 11 production compile errors без vaapi/v4l2.
Область расширяет test-only scope; владелец явно согласовал реализацию.
Статус done: [handoff](sessions/S03-fix-backend.md). S03-fix gates закрыты; S04 не начат.

**Зависимости:** S03-fix test adaptation. **Область:** cfg/feature contract
`video_frame/frame_pool.rs`, `c2_wrapper/c2_decoder.rs`, `c2_wrapper/c2_encoder.rs` и backend-only examples.

**Промпт:**

~~~text
После согласования с владельцем выполни только S03-fix-backend по общему протоколу. Прочитай STATUS, sessions/S03-fix.md и docs/engine-preparation/S03-fix.md. Устрани root cause backend-only production compile defects: NativeHandle существует только с hardware feature, AuxiliaryVideoFrame/conversion branch и C2 encoder field/get_encoder/encode_result используют hardware реализации без соответствующих cfg.
Сначала объясни feature contract: generic backend contracts доступны без hardware backend; недоступная hardware операция явно отклоняется, а не превращается в pass/no-op. Не отключай backend tests/examples, не включай vaapi тайно, не возвращай старые API и не меняй clock/frame/lease ownership. Добавь функциональные проверки error/available fake boundary там, где новая ветка меняет поведение.
Проверь standalone default/backend/vaapi --all-targets --locked; VAAPI только с local cros-libva через временный config/lock. Проверь root workspace all-features check/test/fmt, сохрани hardware ignores и pristine provenance. Обнови handoff/status/memories, закрой S03-fix только после всех gates. S04 автоматически не начинай.
~~~

### S04. Полный owned PlaybackPlan

**Зависимости:** S03 и S03-fix. **Область:** src/playback/plan и snapshot boundary.

**Промпт:**

~~~text
Выполни только S04 по общему протоколу. Создай immutable owned PlaybackPlan с отдельными visual/audio branches из read-only EditorController/Project. Передай media content identity/resolved metadata/chosen streams, intervals/trim/speed, layer order, transforms с обоими scale/crop, keyframes, text presentation, ordered effects/transitions, project geometry/FPS/quality/audio settings. Не выдумывай отсутствующий path/stream.
Переиспользуй validated model types. Plan runtime-only: JSON/history не меняются, selection отсутствует, второй mutable документ не создаётся. Keyframe данные полны, общая evaluator семантика сохраняется. Controller boundary расширяй только при реальной недостаточности read API после references.
Tests: после изменения документа executor snapshot прежний; смена selection даёт тот же план; mixed project с keyframes/crop/text/effects/transitions сохраняет значения и порядок до recording consumer. Audio-only/empty/missing metadata имеют явную форму.
Проверяй полученный исполнителем plan, не только builder helper. Готовность: весь монтажный смысл передаётся без доступа исполнителя к документу. Запиши handoff и память о plan boundary.
~~~

### S05. Capabilities и активные instances

**Зависимости:** S04. **Область:** plan queries/evaluation, не исполнение compositor/mixer.

**Промпт:**

~~~text
Выполни только S05 по общему протоколу. Добавь active visual/audio queries по project time, полуоткрытым intervals, gaps и устойчивому layer order. Clips одного MediaId с разными trim/speed — разные instances. Переиспользуй keyframe evaluator; если нужен owned input, выдели общий model contract, не дублируй Hold/Linear.
Сделай typed capability report supported/simulated/unavailable с конкретным элементом/операцией/причиной. Раздели данные плана, возможность исполнения и origin output. Наличие effect/text/transition или всех layers в плане не означает real execution.
Tests доводят full plan до consumer: clip boundaries, overlaps, hidden/muted ветви, audio-only/gap/unknown effect. Selection/viewport не меняют набор. Unsupported элемент не исчезает и не выдаётся за успешный render.
Готовность: scheduler получает полный active set, capability matrix объясняет ограничения подготовки. При неутверждённой семантике спроси владельца, не блокируя независимые queries. Сохрани handoff.
~~~

### S06. Project/source/frame time и seek

**Зависимости:** S05. **Область:** time mapping/seek acceptance.

**Промпт:**

~~~text
Выполни только S06 по общему протоколу. Реализуй typed project/source/frame timestamps и единый mapping clip start/source trim/rational speed, согласованный с Clip::source_time_at. Не копируй формулы в adapter/scheduler/UI. Engine timebase преобразования имеют documented rounding, checked overflow, signed/unknown PTS; ошибки не насыщать молча нулём.
Раздели seek target, actual source PTS и project shown time. Допустимое окно frame определяй из frame coverage/seek contract, а не exact equality или произвольного большого epsilon. Early/stale/unknown PTS не подтверждает seek; terminal refusal завершает ожидание с причиной.
Функциональный test fractional FPS 30000/1001, trim/speed, target между frames: подходящий actual frame доходит до consumer, pending завершён, shown time правдив. Отдельно negative/unknown PTS, stale response, near-overflow/end boundary.
Доставка сейчас не является GPU proof; этот же сценарий усиливается readback в S29. Готовность: seek window/mapping определены и работают без зависших ожиданий. Сохрани спецификацию времени/handoff/memory.
~~~

### S07. Общие часы без аудио

**Зависимости:** S06. **Область:** project clock; UI переключается S16.

**Промпт:**

~~~text
Выполни только S07 по общему протоколу. Создай отдельного владельца project position/Play/Pause/Seek и monotonic anchor без аудио. Источник времени инъецируемый; UI cadence не определяет прогресс. Typed state/errors, диапазон проекта и EOF имеют явную семантику.
Clock snapshot отличается от requested seek и frame PTS. Подготовь buffering freeze/resume с новым anchor, чтобы простои не добавлялись к позиции. Deadline API описывает presentation intent, не storage layout.
Tests controllable time: Play/Pause/resume/seek, empty/zero duration, EOF, длинный UI delay и разные polling cadence на одинаковом интервале. Два source mappings получают согласованное время и не меняют clock.
Старый PlayerState пока не переключай; временное сосуществование описать и исключить два active clock в новом route. Готовность: clock работает через собственную границу с функциональными tests. Сохрани handoff.
~~~

### S08. Общий audio output и buffering

**Зависимости:** S07. **Область:** sample accounting/ports/fake; mixer/device не подключать.

**Промпт:**

~~~text
Выполни только S08 по общему протоколу. Подготовь общий audio output contract и source input ports. Audio-mode clock идёт от фактически потреблённых общим output samples, не queued/submitted/decoded counts. Определи sample rate/layout/epoch после seek и consumption report; stale epoch не двигает часы.
Раздели намеренный gap (потребляемая тишина), underrun (frozen buffering) и monitor-off (accounting продолжается). Fake управляет consumption/underrun/resume/errors. Настоящий mix/per-source device не добавляй. Mode switch и EOF не создают скачка.
Tests clock+output: два input ports, consumed vs queued, gap silence, monitor-off, долгий underrun/resume, seek epoch, absent/error/disconnect, крайние counters и stop на project EOF.
Готовность: source времени и buffering доказаны consumption поведением. Реальная синхронизация устройства не заявляется. Обнови clock/audio memories и handoff.
~~~

### S09. External clock boundary в скопированном core

**Зависимости:** S08. **Область:** neutral engine API и source clock bridge.

**Промпт:**

~~~text
Выполни только S09 по общему протоколу. После references/implementations/diagnostics добавь в копию player-core нейтральный external presentation clock: source position, advancing/frozen state, projection/deadline. Engine не знает Project/egui/controller. PlaybackPipeline private; worker/session/tick/wake-planning используют boundary.
SourceClockBridge отображает общий clock в instance time с trim/speed. Не отправляй seek/update_current_position на каждом UI tick. Existing internal standalone clock сохрани явно, если tests/clients требуют; режимы исключают конкуренцию master clocks. Audio worker в editor mode не включает собственный master output.
Tests: два controllable workers, разные offsets/speeds/tick cadence, frozen/late video, absent external/error и existing internal mode. Несколько frames доходят до observer, seek flood отсутствует.
Полный workspace gate и backend feature checks. Если private assembly мешает, обсуди точную нейтральную границу, не раскрывай fields. Готовность: все position/projection/deadline пути используют выбранный clock mode. Запиши local engine divergence/provenance и handoff/memories.
~~~

### S10. Continuous protocol и идентичности

**Зависимости:** S09. **Область:** adapter/host contracts и test executor.

**Промпт:**

~~~text
Выполни только S10 по общему протоколу. Введи typed playback commands/events/snapshots/continuous frame stream отдельно от MediaService конечных запросов. Различи document identity/revision, plan generation, worker session, media instance и seek generation.
Переиспользуй typed receipts донора. Acceptance/ack/frame/EOF/terminal error имеют разные смыслы; Ack Play не закрывает stream. Executor boundary неблокирующий, wake hook явный. Absent/no-op, QueueFull, disconnect, fatal не сводить к bool.
Controllable fake: задержки, reordered/stale/duplicate events и recording consumer. Boundary tests плюс один Play ack и несколько frames одной session, wrong plan/instance/seek identity, unknown PTS/terminal.
Не натягивай MediaEvent::FrameReady terminal request на streaming исключениями. Готовность: protocol достаточен для lifecycle/capacity без доступа к internals. Сохрани contract/handoff.
~~~

### S11. Staged install и host assembly

**Зависимости:** S10. **Область:** adapter installation/factory boundary.

**Промпт:**

~~~text
Выполни только S11 по общему протоколу. Реализуй PlaybackAdapter host с injected factories/controllable prepared sources. Сохрани prepare -> ReadyToCommit -> explicit authorization -> confirmed Installed или Failed/Cancelled. Submit success и ReadyToCommit не равны installed.
Assembly, скрытая у донора в app-egui/video_pipeline_candidate, адаптируется через neutral resource/factory contracts. Не копируй весь app-egui, не открывай PlaybackPipeline и не используй test-only load_prepared_media как production shortcut. Ownership visible, реальные opener/decode/audio factories не подключены.
Tests: успешный install до usable frame, prepare/commit failure, cancel каждой стадии, replacement во время prepare, stale Ready/Installed, repeated authorization, absent resource. Prepared/retired candidates освобождаются; current source не заменяется до разрешённого commit.
Готовность: confirmed install наблюдаем, old candidate не оживляет старый plan. Сохрани handoff/memories.
~~~

### S12. Lifecycle независимо от requests

**Зависимости:** S11. **Область:** replacement/release/shutdown state machine.

**Промпт:**

~~~text
Выполни только S12 по общему протоколу. Добавь project/plan replacement, release installed source и shutdown, работающие без pending requests. Active/cancelling/retiring/terminal переходы проверяемы; New/Open Empty явно останавливает installed old session и audio.
Request cancel/channel drop/timeout не считать confirmed shutdown. Outstanding leases пока отражаются contract-ом до ledger S22. Сохрани исходного release owner и drain retiring. Repeated stop/shutdown не удваивают release; fatal/disconnect имеют observable terminal outcome.
Tests: Play -> ack -> Empty replacement без frame requests, старый output/session прекращены. Варианты до/после commit; source EOF не завершает проект, project EOF останавливает transport/output. Delayed shutdown ack/orphan late event/repeated call/absent source.
Готовность: lifecycle не зависит от request и не оставляет живой old output. Обнови lifecycle memory/handoff.
~~~

### S13. Physical capacity и latest target retry

**Зависимости:** S12. **Область:** actual work accounting/backpressure.

**Промпт:**

~~~text
Выполни только S13 по общему протоколу. Bounded accounting учитывает реальную preparation/decode, cancelling до ack и retiring workers/resources. Отдельно храни latest desired transport/seek. Superseded logical request не освобождает physical capacity преждевременно.
Limits имеют owner/configuration/unit. QueueFull сохраняет latest target и retry после capacity event, включая paused seek без input. Disconnect/fatal не лечатся бесконечным retry. Stop/shutdown не должны блокироваться полной ordinary command queue; используй existing urgent/terminal contract либо отдельную смысловую границу.
Seek flood test с delayed cancellation: peak active+cancelling+retiring <= budget, latest target после capacity достигает consumer. Commit/release/shutdown под нагрузкой, duplicate ack, invalid config/no-op; controllable time, без sleeps как доказательства.
Готовность: реальные ресурсы bounded и последняя цель не теряется. Сохрани counter/error semantics/handoff.
~~~

### S14. Scheduler нескольких source instances

**Зависимости:** S13. **Область:** orchestration, не compositor/mixer.

**Промпт:**

~~~text
Выполни только S14 по общему протоколу. Свяжи active PlaybackPlan queries, общий clock и adapter: activate/retire instances на clip boundaries, source mapping, budgets. Clips одного source с разным trim/speed не разделяют transport state случайно; reuse только через безопасный явный contract.
Scheduler зависит от contracts, не queue/thread fields. Передавай ordered visual contributions и audio ports, не объявляя real composite/mix. Gaps/adjacent split/overlap/audio-only/source EOF имеют timeline semantics. Prefetch, если необходим, bounded и не превращается в большую отдельную фичу.
Tests: два distinct fake sources/common clock, active set boundaries, same media twice, independent EOF, gap/empty/factory error. Retired late response освобождается, поверхность не меняет.
Готовность: sources следуют общим часам; creative plan полон на следующей границе, unsupported execution честно указан. Сохрани handoff.
~~~

### S15. Streaming, deadlines и позднее видео

**Зависимости:** S14. **Область:** transport/frame selection с test presenter.

**Промпт:**

~~~text
Выполни только S15 по общему протоколу. Соедини Play/Pause/Seek, continuous adapter stream и clock deadlines. Поздние frames пропускаются по общей позиции без seek на каждом tick; paused seek ждёт frame по S06. Origin/actual timestamps доходят до presentation consumer.
Ack Play не terminal. Producer latency больше UI cadence не должна отменять каждый результат до показа. Backpressure сохраняет latest target. Retained last frame, NoFrame/gap и pending seek различимы.
Functional controllable tests: несколько distinct frames одной session доходят до presenter, slow producer не голодает, stale target не показывается, fractional seek завершён, audio buffering замораживает sources.
Recording presenter доказывает routing, actual GPU proof придёт S23/S25/S29. Existing synthetic texture bridge допустим только с simulation origin, без CPU conversion real YUV. Готовность: continuous behavior и delays работают. Сохрани handoff; UI переключает S16.
~~~

### S16. UI от observed playback state

**Зависимости:** S15. **Область:** app routing, PlayerState projection, mock preview.

**Промпт:**

~~~text
Выполни только S16 по общему протоколу. Подключи mock playback через отдельный небольшой app bridge. PlayerState хранит UI intentions/zoom/scrubbing/monitor, position/Playing/Paused/Buffering приходят от clock/adapter snapshot. Убери authoritative PlayerState::tick в новом active route.
Button/timecode/ruler/keyboard имеют один transport route. Отображение clock position не создаёт seek. Анализ/thumbnail/waveform/export/caption остаются finite MediaService tasks. Старый one-shot preview/transport не работает параллельно за ту же surface. Synthetic output сохраняет Simulated preview.
UI-frame tests реальной кнопки Play -> несколько frames/presentation, Pause, ruler/timecode, auto-follow, fractional FPS, monitor-off/buffering/offline/unsupported. Requested и shown time различны. Synthetic texture test не объявлять actual GPU proof.
Готовность: UI следует observed state без собственных часов и double-submit. Обнови preview-transport/media memories/handoff.
~~~

### S17. Монтаж: Pause, новый plan, новый frame

**Зависимости:** S16. **Область:** semantic invalidation/controller-app boundary.

**Промпт:**

~~~text
Выполни только S17 по общему протоколу. Добавь playback invalidation после actions/Undo/Redo/relink/gesture rollback. Не используй любую revision как Pause: marker/selection/lock/save-state не обязаны менять playback. Различай mute/visible и lock при общем TrackStateChanged; semantic snapshot/key сравнивается на документных переходах, не строится каждый UI frame.
При реальном изменении: Pause clock/output, invalidate old generation, build/install new plan и request frame на прежней позиции clamped новой duration. No-op план не меняет. Late old frame rejected/released; rebuild/unsupported errors видны.
Сохрани one gesture = one history entry. Apply внутри gesture уже меняет документ: нельзя ждать только Commit. CancelGesture rollback без обычного change event также обновляет preview.
UI acceptance split/trim/speed/delete/mute/crop/keyframe во время Play -> Paused/new frame; Undo/Redo/cancel drag/duration shrink/Empty; marker/lock/selection/no-op playback не прерывают. Полный workspace gate.
Готовность: все routes покрыты без лишних остановок. Обнови memories/handoff.
~~~

### S18. Egui boundary и прежний headless root

**Зависимости:** S17. **Область:** imports/compose host boundary/harness.

**Промпт:**

~~~text
Выполни только S18 по общему протоколу. Отдели UI от eframe::egui в пользу прямой согласованной egui dependency. Доступ compose расширь только до нужной shell boundary. Native eframe временно работает; визуальный дизайн не меняй.
Headless/raster harness переведи на shell-independent compose. Сохрани build_eframe root geometry: build_ui_state по умолчанию добавляет 8-point margin. Shared root helper не создаёт вторую UI implementation; viewport/platform effects contract явный, fixtures/workspace прежние.
Tests empty/demo/mixed-media/root bounds/zoom плюс input/save/transport regressions. Raster comparison в matched native environment без golden updates.
Namespace migration — механическое исключение к лимиту files; manual behavior changes вынеси отдельно. Legacy host до S19–S20 не удаляй. Готовность: UI/headless доступны без eframe lifecycle, геометрия прежняя. Сохрани handoff.
~~~

### S19. Linux native window и GPU loop

**Зависимости:** S18. **Область:** src/shell startup/window/frame loop.

**Промпт:**

~~~text
Выполни только S19 по общему протоколу. Адаптируй bounded donor app_shell reference и render-wgpu-shell в Linux shell. Shell владеет window/surface/shared device/queue/egui renderer, вызывает единственный compose. Donor app state/playlist/opener/controls не копировать.
Сохрани fixture/window/workspace/list-fixtures CLI, undecorated custom window и config. Startup/surface errors имеют причину. Введи typed encode/submit outcomes; готовый command buffer не означает submitted lease. Resize/redraw базово работают; complete wake/idle — S27.
Tests config/startup/error boundary и native empty/demo smoke с видимым UI/resize; headless продолжают работать. Новый host доступен явно, main switch после basic smoke; legacy имеет срок удаления S20/S21. Shared GPU создаётся один раз shell-ом.
Готовность: native host реально рисует UI. Сохрани evidence/handoff.
~~~

### S20. Input/platform effects и save-close

**Зависимости:** S19. **Область:** egui-winit event/output integration, close lifecycle.

**Промпт:**

~~~text
Выполни только S20 по общему протоколу. Доведи keyboard/focus/IME/text/clipboard/pointer/wheel/drop/cursor, window move/resize/maximize и все нужные viewport commands, system DPI и independent UI zoom. Input не обрабатывается дважды shell/app.
Сохрани unsaved close: CloseRequested -> вопрос/save worker result -> approval -> close. Cancel/failed save оставляют окно. Playback shutdown/lease cleanup привязаны к confirmed close. New/Open/Save As/picker/workspace и errors прежние.
Headless functional tests keyboard/text/close/save failure; native checklist IME/clipboard/drop/DPI/titlebar/unsaved Cancel/Discard/Save. Нет automation — конкретный manual result, не fake automated pass.
После parity удали legacy native eframe route; dev остатки отдельно от runtime. Готовность: input/file сценарии работают в новом shell. Обнови shell/workspace/project-file memories/handoff.
~~~

### S21. Placement, clipping и порядок рисования

**Зависимости:** S20. **Область:** preview UI/shell drawing contract.

**Промпт:**

~~~text
Выполни только S21 по общему протоколу. Введи PreviewPlacement: video content rect, clip rect, aspect mapping, points -> physical pixels с DPI/UI zoom. Geometry принадлежит UI layout, shell/presentation не вычисляют панели сами. Согласуй с canvas ViewportTransform.
Video draw находится в правильном месте: opaque панель его не закрывает, handles/status/transport/modal поверх, clipping верный. Используй existing renderer viewport/exclusion/callback/pass boundaries после проверки возможностей, без internal fields. Placement не меняет lease owner.
Tests geometry/rounding/clip/resize/DPI/zoom/narrow; actual offscreen/native test image в preview, overlays/modal выше. Offscreen pass alone не доказывает native window composition — её smoke отдельно. UI goldens/root сохраняются без автоматической перезаписи.
Полный workspace gate. Готовность: test GPU image видим в правильной области, UI regressions отсутствуют. Сохрани handoff.
~~~

### S22. Presentation owner и lease ledger

**Зависимости:** S21. **Область:** frame/cache/lifetime; completion fake.

**Промпт:**

~~~text
Выполни только S22 по общему протоколу. Создай presentation owner для engine leases/resources/cache с existing donor release contracts. Receipt связывает source session/media owner/GPU generation. Received/prepared/submitted/retiring/released и abort различимы.
Resources живы до последнего GPU use. Retained frame может рисоваться несколько submits: completion первого не освобождает ещё используемый frame. Cache eviction/replacement не обходят obligations. UI/shell не получают decoder state ownership.
Deterministic tests fake submit/completion: frame до draw consumer, stale/unknown metadata abort, replace outstanding, no-submit, duplicate/foreign receipts/completion, eviction/multiple uses. Release exactly once исходному owner; чужой clock/document не меняются.
Готовность: state machine доказана, actual GPU proof отдельно S25. Переиспользуй completion-aware provider донора вместо дублирования его release механики. Обнови lease memory/handoff.
~~~

### S23. HostPlanar YUV и actual GPU-readback

**Зависимости:** S22. **Область:** software materializer плюс bounded offscreen harness.

**Промпт:**

~~~text
Выполни только S23 по общему протоколу. Подключи HostPlanar/render-wgpu-video к shared device и placement. Layouts/strides/color metadata/разрешённые formats соответствуют contracts; конверсия shaders на GPU. CPU YUV->RGBA production path запрещён.
Surface shell не offscreen API: сделай отдельный test harness WgpuVideoRenderer. Distinct controllable YUV frames идут plan/adapter/presentation route, не напрямую helper. Production ресурсы безопасно удерживаются до actual submit; полную receipt integration делает S25.
Actual test plan/adapter -> materializer -> render pass -> queue submit -> readback: несколько итоговых изображений различимы и соответствуют known color/image с обоснованным tolerance. RGBA readback как test observation разрешён. Padded stride/invalid planes/unsupported format/clipping/overlay/errors.
Проверь device feature policy: mandatory NV12 не должен ошибочно блокировать HostPlanar-capable software adapter; изменение policy выдели отдельно, если требует новой boundary. Нет GPU — not-verified, не passed.
Готовность: software YUV actual rendering доказан в доступном окружении. При росте объёма раздели materializer/harness до правок. Сохрани evidence/handoff.
~~~

### S24. DMA-BUF и выбор backend/fallback

**Зависимости:** S23. **Область:** native import/capability selection, реальных opener нет.

**Промпт:**

~~~text
Выполни только S24 по общему протоколу. Сохрани отдельный DMA-BUF materializer и backend selection hardware-preferred/software fallback при unsupported format/capability. Formats/modifiers/planes/device compatibility/synchronization ограничения донора сохраняются; неизвестное явно отвергается. Причины choice/fallback видны.
HostPlanar/DMA-BUF — разные пути одного presentation contract. CPU copy/readback не становится hidden zero-copy fallback. Fatal import error не сводить к unsupported. Реальные decoder factories не подключать, selection проверять controllable factories.
Tests absent hardware/unsupported/fatal/fallback и exactly-once failed import abort. Включённые backend feature builds из S01 проверить отдельно от runtime devices.
Если доступно, known DMA-BUF -> import -> actual render/readback, documented allocator/device/format. Existing udmabuf ignored test требует /dev/udmabuf; alternative fixture допустим с доказанным native import. Нет оборудования — not-verified с причиной; fake не доказывает zero-copy.
Готовность подготовки: путь и limits сохранены, policy работает, hardware acceptance честный отдельный статус. Сохрани handoff.
~~~

### S25. Actual submit и completion receipts

**Зависимости:** S24. **Область:** shell queue/presentation integration.

**Промпт:**

~~~text
Выполни только S25 по общему протоколу. Соедини actual Queue::submit с lease ledger. Encode/surface acquire не разрешают mark_submitted. Typed receipt привязан к фактически submitted work/GPU generation/frame uses, completion зарегистрирован для этой работы.
Используй existing donor completion-aware provider/binding. Callback короткий, публикует событие/wake; release делает owner исходному worker. Device polling продвигает callbacks без новых video submits; unified idle доводит S27. TextureHandle drop/present/elapsed time не completion.
Actual GPU tests YUV readback + receipt -> submitted -> completion -> release; no-submit abort; retained/redrawn frame живёт до всех uses. Fake edge tests foreign/stale/duplicate receipt и completion другой GPU generation.
Готовность: submitted/release привязаны к реальной queue работе, exactly-once сохранён. Запиши pinned wgpu API/evidence/handoff.
~~~

### S26. Failures и shutdown с outstanding frames

**Зависимости:** S25. **Область:** surface/device recovery и cleanup.

**Промпт:**

~~~text
Выполни только S26 по общему протоколу. Раздели surface resize/minimized/timeout/lost/outdated/acquire errors, encode/import failure, device loss, shutdown с submitted/unsubmitted leases. До submit abort; после submit surface error не означает GPU completion.
Device loss имеет proven cleanup по donor/wgpu contract и новую GPU generation. Если безопасный restore вне scope — terminal unavailable с корректным release; stale resources/бесконечный retry запрещены. Repeated failure/shutdown release не удваивают.
Injectable tests каждой стадии, source replacement during GPU work, cancel/stale frame, repeated completion, close while outstanding. Actual GPU normal path плюс deterministic failure accounting. После shutdown active/cancelling/retiring/outstanding counts корректны, orphan audio/session нет.
Полный workspace/feature gate. Готовность: каждый ресурс имеет один законный terminal release, ошибки видны и old surface не оживает. Сохрани handoff/memories.
~~~

### S27. Unified wake и idle

**Зависимости:** S26. **Область:** producer wake hooks/shell wait/deadlines.

**Промпт:**

~~~text
Выполни только S27 по общему протоколу. Общий shell wake принимает frames/install/ack/capacity/cancel/fatal/shutdown, audio consumption/buffering, конечные MediaService/file-worker results, GPU completion. Producers не трогают egui/controller, drain делает owner.
Clock не зависит от redraw cadence. Wait/deadline обслуживает playback и pending GPU poll; empty project завершает cancelling/retiring/completion. Lost wake между drain/sleep исключён, notification coalescing bounded, после исчезновения работы busy loop отсутствует.
Tests без input: paused seek, QueueFull retry, delayed cancellation после Empty, idle thumbnail/save result, GPU completion/shutdown. Затем queues/leases drained, loop переходит в wait без постоянного 16ms repaint.
Fake event loop детерминированный, native idle/input smoke отдельно. Готовность: terminal/resource events продвигаются и idle ждёт. Обнови wake/workflow memory/handoff.
~~~

### S28. Диагностика и capability matrix

**Зависимости:** S27. **Область:** read-only наблюдение, без новых transport решений.

**Промпт:**

~~~text
Выполни только S28 по общему протоколу. Добавь read-only snapshots от owners: requested/project/shown time/source PTS, clock mode/buffering, plan/session/instance/seek generations, selected backend/materializer/fallback reason, work queues/capacity/cancelling/retiring/outstanding counts/terminal errors.
Diagnostics не читает internals, не меняет transport и не раскрывает sensitive locators. Пользовательские причины простые, технические counters отдельно от обычного preview. Simulated/actual GPU/hardware verified различаются.
Functional tests buffering/QueueFull retry/stale frame/unsupported fallback/Empty/completion: snapshot соответствует observed behavior и не меняет document/clock/resources.
Обнови capability matrix фактической поддержкой/evidence. Готовность: зависание/ошибка/непроверенный путь объяснимы без debugger и ложных success labels. Сохрани handoff.
~~~

### S29. Сквозная и визуальная приёмка

**Зависимости:** S28. **Область:** acceptance/evidence; большие fixes отдельно.

**Промпт:**

~~~text
Выполни только S29 по общему протоколу и матрице раздела 8. Functional tests проходят UI/clock/adapter/presentation/actual GPU route. Не ограничивайся helper/submit count/shape presence: несколько YUV frames дают ожидаемые distinct readback pixels.
Проверь fractional seek trim/speed, late/slow frames, два sources/common clock/audio underrun, монтаж во время Play, Play ack -> Empty, seek flood/capacity retry, EOF, release/abort/device loss/shutdown, wake/idle. Real decoding/mix/composition вне scope, поддержка не заявляется.
Полный workspace check/test/build/fmt/diff и backend feature matrix. Existing raster в matched native GPU environment; native input/clipboard/IME/drop/resize/DPI/zoom/save-close smoke. Goldens/thresholds не обновлять, чтобы скрыть geometry regression.
Сохрани commands/environment/readback/native evidence, not-verified причины. Значительный defect — отдельный bounded fix prompt, затем затронутый gate; не ремонтируй весь проект внутри acceptance. Готовность: доступные обязательные сценарии доказаны, аппаратные ограничения перечислены. Сохрани handoff/status.
~~~

### S30. Review и документ готовности

**Зависимости:** S29. **Область:** self-review/документация; больших features нет.

**Промпт:**

~~~text
Выполни только S30 по общему протоколу. Bounded read-only review отдельных направлений: ownership/time/lifecycle, capacity/wake, GPU lease/failures, coverage. Сам оцени findings, читай только спорные exact symbols. Проверь отсутствие internals access/bool-error collapse/UI clocks/seek-on-tick/CPU video conversion/donor build links/ложных capabilities.
Малые defects исправь с targeted tests; большие — отдельная сессия с prompt, done до закрытия обязательных критериев не ставить. Без причины не повторяй весь S29 gate на unchanged HEAD.
Создай docs/engine-preparation/readiness.md: actual architecture, commands/results, independent-build provenance, functional/GPU/hardware evidence, limitations, следующий scope real factories. Обнови текущие readiness/integration docs; исторический аудит не переписывай как сегодняшний. Relevant Serena memories отражают фактическое состояние.
Финал: Linux preparation ready либо точные blockers. Real file playback/mixer/compositor/native zero-copy acceptance не заявлены без доказательств. STATUS/handoffs согласованы. Передай владельцу краткий результат/ссылки, следующий этап автоматически не начинай.
~~~

## 8. Обязательная матрица приёмки

| Сценарий | Сессии | Наблюдаемое доказательство |
| --- | --- | --- |
| Full visual/audio plan | S04–S05 | Executor получает все streams/styles/keyframes/effects/transitions; selection не влияет |
| Fractional seek 30000/1001 + trim/speed | S06/S15/S29 | Подходящий frame, честный actual PTS, pending завершён; final readback новой цели |
| Несколько frames одной Play session | S15/S23/S25/S29 | Ack не terminal, distinct итоговые GPU pixels через новый route |
| Producer медленнее UI | S15/S29 | Frames достигают render без starvation |
| Два sources, общие часы | S07–S09/S14/S29 | Worker cadence не меняет project time, mappings соответствуют trim/speed |
| Audio underrun/gap/monitor-off | S08/S29 | Consumption accounting, freeze/resume без скачка, silence/monitor-off продолжают время |
| Монтаж во время Play | S17/S29 | Pause/new plan/new frame, Undo/Redo/rollback; marker/lock без лишней Pause |
| Play ack → New/Open Empty | S12/S17/S29 | Old worker/output stopped без pending, late frames rejected/released |
| Seek flood / QueueFull | S13/S27/S29 | Physical work bounded до cancel ack; latest target достигает render без input |
| Source/project EOF | S12/S14/S29 | Source EOF не завершает другие instances; project EOF stop clock/output |
| Lease lifecycle | S22/S25–S26/S29 | Pre-submit abort, post-use release, exactly once исходному owner |
| Retained frame повторный draw | S22/S25 | Ресурс жив до последнего use, ранний completion не освобождает |
| HostPlanar YUV | S23/S29 | Plan/adapter → planes/stride → shader → known actual readback pixels |
| Native DMA-BUF | S24 | Known native buffer → import/render; hardware not-verified отдельно при отсутствии окружения |
| Shell input/save-close | S18–S21/S29 | Shared root, native input/DPI/zoom; Cancel/failed save сохраняют окно |
| Empty/idle wake | S27/S29 | Resource/file/media events без input, после drain loop ждёт |
| Каждая новая boundary | Своя сессия | Absent/active fake/error/edge accounting/non-interference + функциональный результат |

## 9. Когда нужно обсудить решение

Уже утверждены перенос, Linux scope, общий clock, новый shell, paused rebuild и сохранение zero-copy. Повторное разрешение не требуется.

Важный вопрос нужен, если pinned source/license/resource недоступен; engine API требует существенного изменения утверждённой границы; предлагается менять монтажную семантику/file format/support promise; нужен CPU RGBA path/per-worker master audio/public pipeline/real mixer уже сейчас; требуется системная установка или сознательное принятие нового visual baseline.

Объяснить последствие для владельца простым языком и дать 2–3 варианта. Зависимую реализацию остановить, независимые проверки продолжать. Fake не заменяет аппаратную проверку.

### Промпт восстановления прерванной сессии

~~~text
Продолжи только SXX из приложенного IMPLEMENTATION_PLAN.md по общему протоколу. Прочитай STATUS и последний handoff этой сессии, проверь git status/exact symbols. Сохрани existing edits, не повторяй широкое исследование/успешные checks без причины. Восстанови оставшиеся критерии; если объём вырос, сначала раздели остаток на bounded подсессии. Заверши реализацию/tests/handoff только этого этапа, следующий не начинай. Важное неутверждённое решение объясни владельцу и обсуди.
~~~
