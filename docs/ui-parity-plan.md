# План достижения визуального паритета Fasticut с CapCut Desktop 1:1

> Снимки CapCut удалены из репозитория 26.12.2026 по решению владельца: чужой интерфейс и лица людей. Текст ниже исторический.

Дата: 2026-10-01. Статус: этапы A (частично) и B выполнены, этап C реализован в коде; golden-снимки новой геометрии ждут ручного принятия. Этапы D–I не начаты. Замеры: [ui-parity-measurements.md](ui-parity-measurements.md).

## 1. Цель и эталон

Довести геометрию, иерархию, стиль и состояния работающего интерфейса Fasticut до
визуального соответствия настоящему CapCut Desktop в явно зафиксированной области.
Каждый итоговый статус должен подтверждаться парой снимков и проверкой взаимодействия.
Одного похожего пустого экрана для приёмки недостаточно.

Для этой итерации эталон — **установленный Windows Desktop 9.5.0.4050 в локальном Wine**:
по уточнению владельца используем актуальную установленную версию. На время итерации
build фиксируется; автообновление не должно незаметно менять эталон. При смене build
создаётся новый реестр и повторяется приёмка. Это последний найденный и проверенный
build на 2026-09-30, а не утверждение о последней версии во всех регионах сегодня.

Исторические English macOS Desktop 9.2.0 референсы сохраняются отдельно. Геометрию,
шрифты и controls 9.5 нельзя выдавать за доказательство паритета с 9.2.
Web/Mobile, иллюстрации и сгенерированные изображения в эталон не входят.

**«1:1» означает соответствие всех проверяемых элементов в одинаковом состоянии,
размере и масштабе, с отдельно перечисленными намеренными отличиями.** Побитовое
равенство двух целых окон с разным названием, платформой и предупреждениями не обещается.
Необъяснённые различия за пределами этих исключений препятствуют приёмке 1:1.
Полный функциональный паритет, decoder/GPU/zero-copy/encoder Fasticut — отдельные задачи.

## 2. Исходная база

| Область | Подтверждённое состояние |
| --- | --- |
| Fasticut | 594 теста прошли, 1 ignored — явный генератор визуальных кандидатов; check/fmt/diff/build прошли в последнем прогоне |
| Документ | Единственный mutable owner — EditorController; панели возвращают typed actions; history/savepoint работают |
| Медиасервисы | Медиадвижка Fasticut нет; preview/analysis/export используют явную simulation/unavailable |
| Общая отрисовка | `crates/fasticut-ui` содержит независимые egui painters; input/capabilities остаются в widgets приложения |
| Регрессии | 34 принятых Fasticut golden PNG; native before/after для empty/demo: 4 размера × 3 UI zoom |
| Настоящий CapCut | В свежем Wine-prefix проверены import → timeline → playback → H.264/AAC MP4 export; это не возможности Fasticut |
| Референсы 9.5 | 20 настоящих PNG, provenance; empty/video/text/keyframe diamond/catalogs/transport/export |
| Паритет | Partial; совпадение всех состояний 1:1 пока не доказано |

Источники текущего состояния:

- [Реальный CapCut, установка и таблица состояний](references/capcut-local/README.md).
- Manifest референсов.
- Матрица расхождений и существующие наложения 1:1.
- [Историческая визуальная приёмка 9.2 и Fasticut regressions](visual-parity/README.md).
- [Сквозная приёмка UI](ui-final-acceptance.md).
- [Контракт интеграции медиасервисов](fastiplayer-ui-integration.md).

## 3. Условия сопоставимости и блокировки

Перед каждой парой фиксировать build, платформу, язык, файл проекта/fixture, выделение,
время, zoom timeline, scroll, состояние панелей, размер окна и клиентской области,
системный DPI/monitor scale, независимый UI zoom, шрифт и graphics backend.
Сохранять исходный PNG, размеры, SHA256, происхождение/URL и последовательность действий.
Кадр видеозаписи помечать отдельно от прямого screenshot. Референсы не генерировать.

| Размер окна | Fasticut: UI zoom 100/125/150% | CapCut: текущая база | Условие закрытия |
| --- | --- | --- | --- |
| 1360×780 | Проверять все три | Есть точный native default-scale snapshot | Подтвердить независимый масштаб CapCut и снять одинаковые состояния |
| 1366×768 | Проверять все три | Есть точный native default-scale snapshot | То же |
| 1200×640 | Проверять все три, доступность controls обязательна | Окно ограничивается минимумом 1268×650 | Equal-viewport parity blocked; сохранить исходную проверку Fasticut и отдельно добавить общий допустимый размер 1268×650 |
| 1920×1080 | Проверять все три | Есть точный native default-scale snapshot | Подтвердить независимый масштаб CapCut и снять одинаковые состояния |

Wine LogPixels=96 и monitor scale=1 подтверждены в существующем сеансе; CapCut UI zoom
оставлен default, отдельный control пока не подтверждён. Изменение Wine DPI нельзя
выдать за UI zoom. Если независимый zoom отсутствует, пары 125/150% остаются blocked,
а Fasticut проходит собственную usability/regression-проверку этих масштабов.
Проверка системного DPI проводится отдельно и не заменяет эту матрицу.

Сейчас Fasticut использует английские подписи, локальный CapCut — русские.
Сначала переключить CapCut на английский через реальные настройки и проверить сохранение
после перезапуска. Если это невозможно, одинаковый язык и точная типографика blocked;
геометрию сравнивать отдельно, без маскирования всех текстовых областей.

Не растягивать, не произвольно обрезать и не деформировать референс для совпадения.
Сравнение отдельной области допустимо только с описанными bounds и сохранёнными целыми
снимками. Исключения из diff перечислять по областям и причинам, а не подбирать под результат.

## 4. Архитектура и владельцы

| Ответственность | Владелец | Граница |
| --- | --- | --- |
| Цвета, шрифты, общие размеры | `src/config.rs`: AppTheme, LayoutConfig, WidgetLayout | Один источник tokens; panel/widget-specific metrics принадлежат соответствующему widget |
| Панели, ограничения, zoom, persistence | `src/workspace/`: Workspace, settings, limits/PanelPlan | Размеры и жизненный цикл workspace не переносятся в app или painters |
| Сборка кадра | `src/app/layout.rs` | Применяет план и связывает панели; не становится вторым layout/state owner |
| Reusable painter primitives | `crates/fasticut-ui/src/` | Отдельные модули panel surfaces/icons/import/clip/keyframe primitives по необходимости; без Project/controller/media/input |
| Hitbox, focus, hover, availability | `src/widgets/`: control, chrome, number_field, menu, overflow | Widget вызывает painter и возвращает typed intent; disabled блокирует мышь и клавиатуру |
| Library composition | `src/ui/left_library/`, `src/library/` | Панель собирает toolbar/sidebar/cards/empty states; ImportQueue и provider boundaries сохраняются |
| Timeline geometry | `src/timeline/`: View, ruler, layout; `src/ui/timeline/` | Единственное Frame/Time↔x mapping, viewport/scroll/snap; painter читает рассчитанную геометрию |
| Inspector/creative UI | `src/ui/inspector/` | Read-only selection/capability view, секции возвращают actions; не изменяют документ напрямую |
| Preview/transport/canvas | `src/ui/preview.rs`, `src/ui/preview/`, `src/app/preview.rs` | UI показывает presented frame и requested/shown status; pipeline остаётся владельцем доставки |
| Export/menu/modal UI | `src/ui/export.rs` и профильные UI-модули | Видимость/компоновка отделены от очереди задач и реального capability |
| Документ/история/сохранность | EditorController и существующие history/savepoint/save flow | Единственный маршрут мутаций, одна gesture transaction — одна запись history |
| Wine/reference capture | `tools/`, `.local/capcut-wine/` | Изолированное tooling, не зависимость приложения; prefix/installers/logs исключены из Git |

Новые painter-элементы сначала искать среди существующих primitives, затем выделять
в профильный модуль общего crate. Не копировать paths и размеры в соседние панели.
Модули около 700–800 строк не расширять новой подсистемой. Production-комментарии
о нетривиальной логике и инвариантах писать по-русски.

Изменение API/владельца оформлять отдельным шагом от визуального изменения.
До правок: Serena initial instructions/activate/core/relevant memories, символы и ссылки,
Context7 для используемых egui/eframe 0.36 и egui_kittest 0.36.2 API, локальная проверка
совместимых версий. Новые boundary APIs проверять на отсутствие ресурса, активный fake,
ошибку, пограничный учёт и сохранение состояния, которым API не владеет.

## 5. Последовательность работ

### Этап A. Зафиксировать измеряемый эталон

- [ ] Проверить установленный build и создать отдельный reference project без аккаунтных данных.
- [x] Подтвердить язык, шрифты, системный DPI и доступный UI zoom. Язык: английский через `LC_ALL` launcher (сохраняется после перезапуска); UI zoom в CapCut отсутствует. Default/reset layout при resize — по замерам четырёх размеров, fresh launch не повторялся.
- [ ] Снять reset layout при последовательном resize и после fresh launch: отделить
      responsive rule от сохранённых вручную размеров панелей.
- [ ] Собрать одинаковый набор материалов: короткое видео, audio, image, text; зафиксировать
      duration/fps/размеры, порядок дорожек, playhead, timeline zoom и selection.
- [ ] Для Fasticut подготовить детерминированный fixture того же документа. Где frame delivery
      simulated, явно исключить сравнение изображения видео, сохранив сравнение controls.
- [ ] Доснять applied effect, transition на границе двух клипов, keyframe lanes/navigation,
      menus/modals, hover/pressed/selected/disabled/focus; записать реальные действия.
- [ ] Обновить provenance и таблицу blocked причин; неизвестные значения не считать 100%.

Результат: протокол воспроизведения каждого состояния и manifest сопоставимых пар.
Приёмка: другой запуск воспроизводит state/geometry, входные PNG не масштабируются.
До закрытия scale/language blockers допустимы локальные исправления подтверждённой геометрии,
но статус полного 1:1 не выставляется.

### Этап B. Измерить расхождения и зафиксировать tokens

- [~] Для каждой пары измерить panel bounds, gutters, corner radii, sidebar/header/toolbar,
      baseline текста, line height, padding, icon bounds/stroke, control/hitbox размеры.
- [ ] Добавить rows/ruler/chips/cards, inspector sections, transport, menus и modals.
- [ ] Отделить paint bounds от hitbox и logical points от физических pixels.
- [ ] Для цветов измерять внутреннюю плоскую область, не antialiased край.
- [ ] Записать каждое отличие: reference → current → целевое правило → владелец → проверка.
- [ ] Объяснить responsive зависимости по нескольким viewport; не выводить глобальную формулу
      из одного screenshot и не лечить неправильный owner случайными отступами.

Текущие наблюдения при 1360×780: CapCut library x9–407, preview x414–976,
inspector x983–1352, нижняя граница верхних панелей y432; Fasticut границы x520/1040,
верхняя область до y490. CapCut Import tile 252×295, Fasticut 420×64. Это исходные
пиксельные наблюдения, не готовые значения для всех viewport/масштабов.

Результат: конкретная versioned discrepancy matrix и спецификация tokens.
Приёмка: у каждого размера один владелец, целевые значения имеют измеряемое обоснование.

### Этап C. Исправить каркас и иерархию панелей

- [x] Разделить outer panel bounds, inset surface и resize hitbox; добавить общие gutters,
      фон, скругления и headers через reusable primitives/config.
- [x] Исправить стартовые предпочтения и responsive limits в workspace plan (авто-режим по долям окна, формат workspace.toml v2 со сбросом размеров один раз).
- [x] Сохранить явные пользовательские размеры, show/hide, reset layout, debounce persistence;
      не перезаписывать сохранённый workspace новыми defaults без описанной миграции.
- [ ] Проверить порядок верхнего chrome, library, player, inspector и timeline.
- [ ] Проверить минимальный центр, клиппинг и доступность controls на узком окне/150%.

Приёмка: измеренные panel bounds соответствуют эталону в доступных парах; drag resize,
reset/show/hide/zoom и повторное открытие работают; документ/history/savepoint не изменились.

### Этап D. Library, Import, navigation и общий стиль controls

- [ ] Исправить sidebar width, вкладки, toolbar, Import tile и empty-state hierarchy.
- [ ] Сохранить разные empty/no-results/loading/error/offline/unavailable состояния.
- [ ] Согласовать list/grid cards, filmstrip area, label truncation и selection marks.
- [~] Довести palette, typography, outline/filled icons, borders и control sizes по tokens. Значки: 49 измерены и подключены (среднее RMSE 0.043), статус и пробелы — [icon-parity.md](icon-parity.md); palette, borders и размеры кнопок остаются.
- [ ] Вынести новые painter shapes в fasticut-ui, input оставить в соответствующем widget.
- [ ] Проверить hover/pressed/selected/disabled/focus, tooltip и pointer/keyboard hitbox.

Приёмка: Import → подтверждённый source → нарисованная карточка; вкладка выбирает свой
provider; drag/drop вставляет клип; Retry/Cancel работают; disabled не меняет состояние.
Drop hint допустим только там, где реальный drop receiver существует.

### Этап E. Timeline

- [ ] Исправить toolbar/gutters, track headers, ruler, rows, chip height/padding/rounding,
      filmstrip/waveform presentation, text/audio variants и selection/edge handles.
- [ ] Сопоставить одинаковые duration, timeline zoom, scroll и track arrangement.
- [ ] Сохранить единственное time mapping; geometry chips/ruler/playhead/drop preview
      должна использовать один frame/viewport contract.
- [ ] Проверить scroll/zoom/seek/drop, move/trim/split, snapping, links/ripple и Undo/Redo.
- [ ] Проверить отсутствие накопленного drift при live gesture и неверных hitbox после zoom.

Приёмка: ruler/playhead/clip boundaries совпадают в сопоставимой паре; реальные жесты
дают ожидаемые Time/Frame и history, а не только похожий raster.

### Этап F. Inspector и keyframes

- [ ] Согласовать tabs/section hierarchy, поля, sliders, switches, resets и diamonds
      для video/audio/text и empty/multi/mixed selection.
- [ ] Сохранить contextual capabilities и unavailable причины; неподдерживаемые функции
      не превращать в активные декоративные controls.
- [ ] Согласовать keyframe lanes, outline/filled/current/selected diamonds и navigation.
- [ ] Проверить field edit/reset, gesture cancel, create/update/delete/move keyframe,
      previous/next и clip-local time после trim/split/speed.
- [ ] Curve editor и иной interpolation не добавлять косметическим шагом: это отдельное
      расширение model/controller/evaluator; до его реализации состояние blocked.

Приёмка: action доходит до документа, Undo восстанавливает прежнее значение; inspector,
canvas и preview snapshot используют существующий единый evaluator.

### Этап G. Text, effects и transitions

- [ ] Сопоставить выбранный text clip, content/style controls, catalog cards и search/filter.
- [ ] Доснять и сопоставить applied effect stack, порядок/enabled/selection и inspector.
- [ ] Сопоставить переход на той же boundary между двумя смежными клипами.
- [ ] Сохранить document-owned TextPresentation/EffectStack/Transition, typed actions,
      history и сериализацию. Никакого отдельного UI-only creative документа.
- [ ] Различать визуальное соответствие settings UI и реальное выполнение renderer.

Приёмка: text/effect/transition сохраняется и восстанавливается через Save/Open и Undo/Redo;
каталог сам по себе не закрывает applied-state parity. Rendered result остаётся blocked,
если требуется отсутствующий медиадвижок.

### Этап H. Preview, transport, menus и modals

- [ ] Согласовать header/canvas surround, transport time/play/fit/aspect и overflow.
- [ ] Сохранить requested/shown time, latest-frame gate, offline/loading/error/no-frame,
      canvas gestures и явную simulation.
- [ ] Исправить geometry file/layout/context menus, tooltips, confirmations и export dialog.
- [ ] Проверить keyboard focus, Escape/Enter, click outside, cancellation, dirty-close
      и unavailable export без ложного обещания production encoding.

Приёмка: transport запускает mock playback до представления texture; устаревший ответ
не становится новым кадром. Export modal открывается рабочим control, simulation/cancel
сохраняют существующую семантику и не объявляют создание настоящего MP4.

### Этап I. Финальная визуальная и сквозная приёмка

- [ ] Повторить все состояния в native window и regression harness после последней группы.
- [ ] Снять Fasticut при 4 размерах × UI zoom 100/125/150%; для допустимых CapCut пар
      снять то же состояние, размер и подтверждённый scale.
- [ ] Проверить повторный launch/reset и persisted user layout отдельно от default layout.
- [ ] Пройти New → Import → Drop → Move/Trim/Split → Inspector/Keyframes → Save/Open →
      Undo/Redo → preview → export simulation, включая ошибки/offline/cancel.
- [ ] Выполнить self-review по ownership/API/module size, устранить найденные проблемы.
- [ ] Обновить status report, документы и релевантные Serena memories.

## 6. Цикл проверки каждой небольшой группы

1. Сохранить before и измерения причины расхождения.
2. Описать owner/границу, затем сделать локальную правку без сопутствующего рефакторинга.
3. Добавить interaction-регрессию изменённого работающего control, проверяющую конечный
   документ/представление, history и ошибочные/disabled пути по необходимости.
4. Прогнать профильные тесты и посмотреть настоящий native window.
5. Снять after; сохранить overlay/diff равных размеров и повторные снимки для проверки
   стабильности. Не использовать общий AE как процент достигнутого паритета.
6. Сгенерировать golden candidates отдельно; просмотреть их, объяснить изменения,
   затем явно принять только относящиеся к группе эталоны. Обычный test не обновляет PNG.
7. Зафиксировать результат и остаточные расхождения в таблице. Новая проблема меняет
   следующий шаг, а не скрывается увеличением допустимого pixel budget.

Использовать существующие `tools/capture-ui.py`, `tools/compare-ui.py` и
`src/app/visual_tests.rs`; новые сценарии выделять в профильные test modules,
если текущий harness начинает расти. Не вводить второй production compose для screenshots.

Для Fasticut golden-regressions сохранять текущую строгую политику:
threshold=0.6, max_failed_pixels=0, missing golden — failure, автоматический
UPDATE_SNAPSHOTS запрещён. Это gate собственного raster, не критерий совпадения с CapCut.
Native и harness снимки не считать взаимозаменяемыми.

В последней проверке sandbox дал 2/9 отличающихся pixels в двух snapshots, тот же native
graphics прогон прошёл. Точная причина не установлена: зафиксировать renderer/adapter/fonts
и воспроизводить среду, прежде чем принимать новый baseline. Threshold не ослаблять.

## 7. Критерии завершения

| Критерий | Требуемое доказательство |
| --- | --- |
| Сопоставимый эталон | Один build/platform/language/state; подтверждённые dimensions/DPI/UI zoom и provenance |
| Геометрия 1:1 | Измерения bounds/baselines/control sizes в исходных pixels; все расхождения объяснены, отсутствует систематический сдвиг |
| Стиль 1:1 | Совпадающие tokens/icons/типографические metrics в подтверждённой среде; antialiasing отличие исследовано, не скрыто blanket tolerance |
| Все обязательные состояния | Empty, imported timeline, selected video, keyframes, text, applied effects/transitions, transport и menus/export; одна empty-пара недостаточна |
| Working controls | Pointer/keyboard interaction достигает конечного состояния; hover/selected/disabled/focus подтверждены |
| Инварианты | Controller/history/savepoint, time mapping, persistence и capability semantics сохранены |
| Регрессии | Просмотренные фиксированные goldens, native before/after/overlay/diff и воспроизводимый протокол |
| Проверки | Все обязательные команды ниже проходят; baseline test count не подменяет отсутствие failures |

Для геометрии цель — точное совпадение измеренных границ; округление logical→physical
pixel описывать явно. Любую допустимую погрешность цвета/antialiasing определить по
повторным захватам **до** принятия пары, указать область/причину и не распространять
на положение, размер или отсутствие controls.

Намеренные отличия сохраняются: Fasticut branding, platform-specific window chrome,
явные simulation/unavailable и requested/shown диагностика. Для каждой пары исключения
записываются отдельно; ими нельзя оправдывать произвольные расхождения соседних элементов.

Статусы итоговой таблицы:

- **verified** — состояние сопоставлено, все критерии его области выполнены; указан scope.
- **partial** — референс есть, но сохраняются различия либо неподтверждённый параметр пары.
- **blocked** — отсутствует референс/сопоставимый viewport/scale/capability; указано условие снятия.

Если хотя бы одна обязательная область partial/blocked, глобальный статус остаётся partial.
Не объявлять полное 1:1 с формулировкой «за исключением всех непроверенных состояний».

## 8. Финальные команды и отчёт

После self-review и необходимых исправлений:

```bash
cargo test --all-targets
cargo check --all-targets
cargo fmt --check
git diff --check
cargo build
```

Rust tests выполнять с доступным, зафиксированным graphics environment. После прохождения
не повторять полную батарею без новых изменений/ошибок; профильные проверки выбирать по группе.
Wine compatibility probe повторять при изменении runner/adapter; это не тест медиадвижка Fasticut.

Финальный отчёт должен содержать по строке на состояние/viewport/scale:

| Состояние и параметры | Статус | Reference | Fasticut before/after | Overlay/diff | Отличия и interaction evidence | Условие снятия blocker |
| --- | --- | --- | --- | --- | --- | --- |
| Заполняется фактическими результатами | verified / partial / blocked | Исходный PNG + provenance | Native PNG | Только равные размеры | Конкретные измерения + test route | Конкретное недостающее доказательство |

Обновлять [ui-readiness](ui-readiness.md), [ui-final-acceptance](ui-final-acceptance.md),
versioned visual report и релевантные memories после изменения границ, workflow или
важных инвариантов. Исторические снимки и отчёты не перезаписывать новым build.

Ближайшая работа: **этап A — язык/scale/reset-layout и сопоставимый reference fixture**,
затем B → C. Работающий Wine уже позволяет измерять настоящий интерфейс; следующие
правки должны опираться на эти измерения, а не на старый обрезанный пустой экран.
