# Значки Fasticut и эталон CapCut Desktop 9.5.0.4050

Дата: 2026-10-01. Версия документа: 1. Статус: **partial** — значки основных панелей совпадают
с эталоном по пикселям при 100%, часть значков эталона не снята или не имеет аналога.

## Как измерено

Форма каждого значка — таблица штрихов (`crates/fasticut-ui/src/glyphs/`), подогнанная под пиксели
настоящего окна инструментом [`tools/icon-fit`](../tools/icon-fit/README.md). Значок растеризуется
в маску покрытия и выводится картинкой, привязанной к физическим пикселям, поэтому сглаживание
не зависит от токенизатора линий egui, а при UI zoom 125/150% маска строится заново из тех же
штрихов.

**Ошибка** — RMSE по карте покрытия (0 — совпадение, 1 — противоположные значения) между
реальным рендером egui (лист значков, `cargo test capture_icon_sheet -- --include-ignored`) и
эталонным снимком; область — рамка значка плюс 2 px. Для ориентира: 0.05 соответствует различию
в полутоновых пикселях на краях линий, невидимому глазом при 100%.
Средняя ошибка по 49 значкам: **0.043**.

## Значки с эталоном

| Таблица | Вид в приложении | Модуль | Эталон (файл, рамка) | RMSE | Оценка |
| --- | --- | --- | --- | --- | --- |
| `pause` | Pause | `glyphs/controls.rs` | `playback-1360x780-fresh-1` (691, 404, 8, 12) | 0.025 | отлично |
| `reset` | Reset | `glyphs/controls.rs` | `selected-video-1360x780-fresh` (1282, 149, 12, 13) | 0.088 | хорошо |
| `filter` | Filter | `glyphs/library_bar.rs` | `project-media-en-1360x780` (353, 97, 15, 10) | 0.017 | отлично |
| `search` | Search | `glyphs/library_bar.rs` | `effects-catalog-1360x780` (148, 97, 11, 10) | 0.067 | хорошо |
| `sort` | IconKind::Sort | `glyphs/library_bar.rs` | `project-media-en-1360x780` (312, 96, 13, 11) | 0.017 | отлично |
| `audio` | Audio | `glyphs/library_tabs.rs` | `empty-project-en-1360x780` (74, 43, 16, 16) | 0.076 | хорошо |
| `captions` | Captions (покой) | `glyphs/library_tabs.rs` | `empty-project-en-1360x780` (333, 44, 17, 14) | 0.069 | хорошо |
| `captions_active` | Captions (выбрана) | `glyphs/library_tabs.rs` | `dbg.png` (333, 44, 17, 14) | 0.047 | отлично |
| `effects` | Effects (покой) | `glyphs/library_tabs.rs` | `empty-project-en-1360x780` (221, 42, 17, 18) | 0.128 | приемлемо |
| `effects_active` | Effects (выбрана) | `glyphs/library_tabs.rs` | `effects-catalog-1360x780` (262, 42, 17, 18) | 0.079 | хорошо |
| `media` | IconKind::Media (покой) | `glyphs/library_tabs.rs` | `effects-catalog-1360x780` (44, 44, 18, 14) | 0.059 | хорошо |
| `media_active` | Media (выбрана) | `glyphs/library_tabs.rs` | `empty-project-en-1360x780` (24, 44, 18, 14) | 0.028 | отлично |
| `stickers` | Stickers | `glyphs/library_tabs.rs` | `empty-project-en-1360x780` (172, 43, 16, 16) | 0.104 | приемлемо |
| `text` | Text (покой) | `glyphs/library_tabs.rs` | `empty-project-en-1360x780` (123, 44, 16, 14) | 0.036 | отлично |
| `text_active` | Text (выбрана) | `glyphs/library_tabs.rs` | `text-selected-1360x780` (162, 44, 17, 14) | 0.020 | отлично |
| `transitions` | Transitions (покой) | `glyphs/library_tabs.rs` | `empty-project-en-1360x780` (277, 44, 16, 14) | 0.083 | хорошо |
| `transitions_active` | Transitions (выбрана) | `glyphs/library_tabs.rs` | `transitions-catalog-1360x780` (314, 44, 16, 14) | 0.032 | отлично |
| `add` | — (не подключён: кнопки «+» тулбара нет) | `glyphs/timeline_toolbar.rs` | `empty-project-en-1360x780` (19, 448, 12, 12) | 0.026 | отлично |
| `chevron_down` | — (не подключён) | `glyphs/timeline_toolbar.rs` | `selected-video-1360x780-fresh` (85, 453, 7, 4) | 0.144 | приемлемо |
| `crop` | Crop | `glyphs/timeline_toolbar.rs` | `selected-video-1360x780-fresh` (379, 446, 16, 16) | 0.045 | отлично |
| `cursor` | TimelineIconKind::Cursor | `glyphs/timeline_toolbar.rs` | `selected-video-1360x780-fresh` (60, 447, 12, 14) | 0.014 | отлично |
| `delete` | Delete | `glyphs/timeline_toolbar.rs` | `selected-video-1360x780-fresh` (308, 447, 14, 14) | 0.023 | отлично |
| `fit_width` | Fit | `glyphs/timeline_toolbar.rs` | `empty-project-en-1360x780` (1146, 448, 18, 13) | 0.033 | отлично |
| `link` | Link | `glyphs/timeline_toolbar.rs` | `empty-project-en-1360x780` (1033, 450, 18, 8) | 0.049 | отлично |
| `magnet` | Magnet | `glyphs/timeline_toolbar.rs` | `empty-project-en-1360x780` (961, 450, 18, 8) | 0.042 | отлично |
| `marker` | Marker | `glyphs/timeline_toolbar.rs` | `selected-video-1360x780-fresh` (345, 447, 12, 14) | 0.033 | отлично |
| `mic` | Mic | `glyphs/timeline_toolbar.rs` | `empty-project-en-1360x780` (915, 447, 12, 15) | 0.030 | отлично |
| `preview_axis` | PreviewAxis | `glyphs/timeline_toolbar.rs` | `empty-project-en-1360x780` (1082, 447, 21, 16) | 0.028 | отлично |
| `snap` | Snap | `glyphs/timeline_toolbar.rs` | `empty-project-en-1360x780` (997, 445, 18, 18) | 0.045 | отлично |
| `split` | Split | `glyphs/timeline_toolbar.rs` | `selected-video-1360x780-fresh` (201, 448, 12, 12) | 0.026 | отлично |
| `split_left` | SplitLeft | `glyphs/timeline_toolbar.rs` | `selected-video-1360x780-fresh` (238, 448, 11, 12) | 0.019 | отлично |
| `split_right` | SplitRight | `glyphs/timeline_toolbar.rs` | `selected-video-1360x780-fresh` (273, 448, 11, 12) | 0.019 | отлично |
| `undo` | Undo | `glyphs/timeline_toolbar.rs` | `selected-video-1360x780-fresh` (129, 447, 12, 13) | 0.024 | отлично |
| `zoom_in` | ZoomIn | `glyphs/timeline_toolbar.rs` | `empty-project-en-1360x780` (1328, 447, 14, 14) | 0.028 | отлично |
| `zoom_out` | ZoomOut | `glyphs/timeline_toolbar.rs` | `empty-project-en-1360x780` (1184, 447, 14, 14) | 0.022 | отлично |
| `eye` | Eye | `glyphs/track_header.rs` | `selected-video-1360x780-fresh` (66, 626, 10, 7) | 0.059 | хорошо |
| `film` | TimelineIconKind::Film | `glyphs/track_header.rs` | `selected-video-1360x780-fresh` (17, 625, 12, 10) | 0.036 | отлично |
| `lock` | Lock | `glyphs/track_header.rs` | `selected-video-1360x780-fresh` (43, 625, 8, 9) | 0.043 | отлично |
| `more` | More | `glyphs/track_header.rs` | `selected-video-1360x780-fresh` (114, 628, 9, 2) | 0.039 | отлично |
| `text_track` | TextTrack | `glyphs/track_header.rs` | `project-media-en-1360x780` (15, 573, 16, 10) | 0.047 | отлично |
| `volume` | Volume (дорожка) | `glyphs/track_header.rs` | `selected-video-1360x780-fresh` (89, 626, 12, 8) | 0.079 | хорошо |
| `close` | Close | `glyphs/window_chrome.rs` | `empty-project-en-1360x780` (1338, 13, 10, 10) | 0.059 | хорошо |
| `fit_frame` | FitFrame | `glyphs/window_chrome.rs` | `empty-project-en-1360x780` (880, 402, 16, 16) | 0.014 | отлично |
| `keyboard` | Keyboard | `glyphs/window_chrome.rs` | `empty-project-en-1360x780` (1157, 11, 18, 14) | 0.036 | отлично |
| `layout` | Layout | `glyphs/window_chrome.rs` | `empty-project-en-1360x780` (1119, 11, 18, 14) | 0.010 | отлично |
| `maximize` | Maximize | `glyphs/window_chrome.rs` | `empty-project-en-1360x780` (1306, 13, 10, 10) | 0.000 | отлично |
| `menu_bars` | Menu | `glyphs/window_chrome.rs` | `empty-project-en-1360x780` (946, 51, 14, 11) | 0.014 | отлично |
| `minimize` | Minimize | `glyphs/window_chrome.rs` | `empty-project-en-1360x780` (1274, 17, 10, 2) | 0.000 | отлично |
| `play` | Play | `glyphs/window_chrome.rs` | `empty-project-en-1360x780` (691, 404, 9, 12) | 0.027 | отлично |

Оценка: «отлично» — меньше 0.05; «хорошо» — меньше 0.09; «приемлемо» — выше. Значки с ошибкой
выше 0.09 (шеврон выпадающего списка, звезда Effects, Stickers) нарисованы у эталона жёстко по
сетке или имеют сложный контур, который штриховая модель повторяет приближённо.

## Намеренные приёмы и ограничения

- **Redo** — зеркало Undo. В эталоне redo снят только в отключённом состоянии (тусклый), его
  геометрия та же.
- **Выбранная вкладка** рисуется залитым вариантом (`IconState::Active`). Для Media, Text, Effects,
  Transitions, Captions он измерен. **Audio и Stickers: залитый вариант в эталоне не снят** (клики по
  этим вкладкам в Wine не сработали из-за загрузки каталога из сети), они остаются контурными.
- Цвет значков задаёт тема, а не таблица. У эталона неактивные значки вкладок и тулбара ярче
  (`#C8C8C8`), чем текущий цвет темы Fasticut: это задача этапа D (палитра), а не формы значков.
- Размер значка фиксирован эталоном (например, 12×13 у undo) и не масштабируется размером
  кнопки: кнопка Fasticut (26 px, иконка 15 px) пока крупнее кнопки эталона (шаг 36 px). Размеры
  кнопок и порядок элементов тулбара — отдельный шаг D/E.

## Значки без эталона или без аналога (не менялись)

| Вид | Причина |
| --- | --- |
| Grid / List (вид карточек) | В эталоне виден только один значок вида, он перекрыт кнопкой «Record» из-за ширины библиотеки |
| Plus (кнопка Import) | В CapCut это циановый круг с плюсом внутри кнопки; значок двухцветный и привязан к конструкции кнопки (этап D) |
| Share, Export | В эталоне нет кнопки Share; значок Export — часть составной кнопки (этап D) |
| Align×6 | Секция Align в эталоне не снята |
| Keyframe ◇/◆ | Рисуется текстовым символом; контурный ромбик измерен (`kf_diamond`), залитого варианта в эталоне нет. Тесты ищут ромбик по символу, замена — отдельное изменение |
| Trash (инспектор), Filters (вкладка), Aspect, Volume (превью), JumpStart/StepBack/StepForward/JumpEnd | У CapCut нет таких кнопок в снятых состояниях |
| Freeze, Reverse, Mirror, Rotate, Transcript, SplitScreen, Keyframes (тулбар), PauseOnScrub | В эталоне другой набор инструментов выбранного клипа; значки «зеркало» (414) и AI-инструменты не имеют полных аналогов |
