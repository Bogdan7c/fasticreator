# Визуальная приёмка: подтверждённая область Desktop 9.2.0

2026-09-30. **Полный визуальный паритет не подтверждён.** Закрыты исправления
подтверждённой empty-editor иерархии и воспроизводимые регрессии собственного UI.
Медиадвижка нет; decode/GPU/zero-copy/encoder/full functional parity не заявляются.

Последующее уточнение владельца: для настоящей установки используется актуальный Desktop.
CapCut 9.5.0.4050 работает в локальном gitignored Wine-prefix: настоящий импорт, timeline,
playback и MP4 export проверены в свежем prefix. [Референсы, матрица и доказательства](../references/capcut-local/README.md)
учитываются отдельно от этого исторического сравнения с 9.2.0.

## Источники и границы сравнения

[Реестр CapCut](../references/capcut-9.2.0/README.md) и
[машинный provenance](../references/capcut-9.2.0/additional-references.json) фиксируют URL,
версию, OS/language, размеры, SHA256 и неизвестные UI zoom/DPI. Получено шесть настоящих
source-anonymized screenshots, включая исходные blank/About; кадров видео не получено.
YouTube 9.2.0 2023 года — mobile, не принят. Новые референсы не генерировались.
Источник [CapCutGuide](https://capcutguide.com/capcut-video-editor-features-guide/)
связывает снимки с signed-out English macOS Desktop 9.2.0, сеансом 2026-08-14 и About v9.2.0.
Это атрибуция автора, не независимая проверка установленного build.

Crop 893×423 нельзя растянуть до 1360×780 и объявить одинаковым viewport.
[Исходное сопоставление](reference-native-size-juxtaposition.png) сохраняет оба растра 1:1,
без ресайза; это качественное наблюдение, **не pixel benchmark**.
Diff и overlay ниже сравнивают только одинаковые Fasticut before/after.
Матрица до правок: [discrepancies.md](discrepancies.md).

## По каждому состоянию

Статусы этой таблицы относятся к **сопоставлению с CapCut**, а не к работоспособности mock.
`verified` допустим только при одинаковом подтверждённом состоянии/размере/масштабе.
Таких CapCut-пар пока нет. Своё поведение Fasticut проверено отдельно.

| Состояние | Статус | Реальный референс | Fasticut | Оставшиеся отличия / доказательства |
| --- | --- | --- | --- | --- |
| Пустой проект | partial | [blank](../references/capcut-9.2.0/blank-editor.webp), [About](../references/capcut-9.2.0/about.webp) | [native after](after/empty-1360x780-100.png), [before](before/empty-1360x780-100.png), [overlay](comparisons/empty-1360x780-100-overlay.png), [diff](comparisons/empty-1360x780-100.png) | Исправлены порядок/подписи вкладок, neutral surfaces, главное Import действие, empty timeline hint. Размеры панелей и typography точь-в-точь не доказаны; Details, AI tools, header и transport отличаются |
| Imported materials / filled timeline | blocked | Версия+полный растр не получены | [native demo](after/demo-1360x780-100.png), [golden](goldens/demo-1360x780-100.png) | Library cards/rows/ruler/chips проверены Fasticut-regressions; CapCut geometry неизвестна. Import → источник → нарисованная thumbnail проверен |
| Выбранный video + inspector | blocked | Достаточный референс не получен | [selected-video](goldens/selected-video.png) | Read-only inspector/canvas сохранены; own raster принят. Нельзя сравнить секции, отступы и controls CapCut |
| Keyframes | blocked | Достаточный референс не получен | [keyframes](goldens/keyframes.png) | Controller SetClipKeyframe Scale=100%, настоящий evaluator и expanded lane; фиксирован собственный raster. Inspector diamond/Undo проверяет прежний interaction test; lanes занимают большую часть тесного timeline, rows прокручиваются |
| Text | blocked | Captions crop не является выбранным text clip | [text](goldens/text.png) | Настоящий Manual title click создаёт selected document text; content/inspector/chip нарисованы. Нет CapCut text/inspector пары |
| Effects | blocked | Достаточный референс не получен | [effects](goldens/effects.png) | Test tint click создаёт saved effect instance; synthetic/renderer-unavailable остаются явными. Нет реального effect compositor |
| Transitions | blocked | Достаточный референс не получен | [transitions](goldens/transitions.png) | Split длинного demo → выделение соседней пары → настоящий Test crossfade click → сохранённый transition 0.50s. Набор ShortClips по 0.4s не подходит для default 0.5s transition и не использован как пример успеха |
| Captions catalog | partial | [auto captions](../references/capcut-9.2.0/auto-captions.webp), [import captions](../references/capcut-9.2.0/import-captions.webp) | [captions-selected](goldens/captions-selected.png) | Совпадают подпись/место вкладки. Содержимое намеренно task contract с mock; языки/Pro/ASS/LRC/ML не изображены рабочими |
| Preview controls | partial | Нижняя часть Player в blank crop | [native demo](after/demo-1920x1080-100.png), [narrow 150%](after/demo-1200x640-150.png) | Fasticut сохраняет requested/shown time, audio monitoring и steps; narrow wheel→Play→presented frame test проходит. Не получен равномасштабный transport reference |
| Export settings | blocked | [Empty warning](../references/capcut-9.2.0/export-empty-timeline.webp) — другое состояние, не settings | [export-simulation](goldens/export-simulation.png) | Modal открывается настоящим Export control; production disabled, simulation не создаёт файл. Настройки CapCut не сопоставлены |
| Hover / pressed / selected / disabled | blocked для CapCut | Статичные crop не подтверждают эти состояния | [hover](goldens/import-hover.png), [pressed](goldens/import-pressed.png), [disabled](goldens/import-disabled.png), [selected](goldens/captions-selected.png) | Fasticut raster/interaction verified; unavailable Import не меняет document/history/savepoint, failure сохраняет настоящий Retry |

Намеренные отличия учитываются отдельно: Fasticut, Linux window controls, simulation/unavailable,
capability-driven creative providers, requested/shown timestamps и сохранённые рабочие controls.
Generate/AI avatars/Record/Templates не добавлены как ложные действия.

## Архитектура

- `crates/fasticut-ui` зависит только от egui 0.36.2. Отдельные `icons`, `timeline_icons`,
  `import_tile`, `empty_hint` владеют painter-примитивами. Domain→icon mapping остался
  в `src/widgets/icons.rs`; UI-крейт не получает Project, controller, media service или state.
- `ImportTileMetrics` — единственный владелец размеров tile; config может переопределить их.
  `AppConfig::widget_layout` содержит общие widget tokens, `AppTheme` — палитру;
  `EditorApp::dark_visuals` читает ту же палитру, вместо второй копии RGB значений.
- `src/widgets/import_tile.rs` владеет одним Availability/focus/accessibility control;
  painter получает готовые цвета. `ui/left_library/empty.rs` возвращает ImportFiles.
  Empty document, search/filter no-results и pending/failed imports различаются. Stale card keys
  очищаются в empty ветке. Failed imports сохраняют Retry/Cancel.
- Панели/resize/zoom по-прежнему принадлежат workspace. TimelineFrame/TimelineView/TrackRows
  не менялись. Empty hint не выделяет hitbox и не создаёт fake track; drop/seek/history сохранены.
- Новые production owners выделены отдельно; центральные app/library/timeline модули
  получили только routing/token adapters, без нового document owner или media API.

## Native и scale

24 before + 24 after: `empty` и `demo` × 1360×780 / 1366×768 / 1200×640 / 1920×1080 ×
100/125/150% UI zoom. Каждый файл имеет проверенный размер PNG. Системная плотность
монитора не менялась: **KDE/Wayland, scale 1**, AMD Radeon 780M/Mesa 26.2.3.
Это не проверка системных DPI 125/150%, второго монитора или OS dialogs.
Native renderer — eframe default glow, raster harness — egui-wgpu PREDICTABLE;
их пиксели не объявляются идентичными. Ни один путь не является media GPU-import/zero-copy.

[Before manifest](before/manifest.json), [after manifest](after/manifest.json),
[desktop metadata](after/desktop.txt), [diff/overlay manifest](comparisons/manifest.json).
Просмотрены все четыре [native contact sheets](review/native-1200x640.png) и крупные
editing/control snapshots. Contact sheets уменьшаются только для обзора;
исходные сравнения и golden остаются в исходном размере.

Повторить на KDE/Wayland, монитор 1920×1080 scale=1:

```bash
cargo build
python tools/capture-ui.py /tmp/fasticut-native-after
python tools/compare-ui.py docs/visual-parity
```

Capture последователен, использует отдельный temporary workspace, активирует только
окно Fasticut, убирает pointer, проверяет PNG dimensions и завершает только свой процесс.
Diff требует одинаковые dimensions; ImageMagick AE сохраняется как исходная метрика,
не процент совпадения с CapCut.

## Принятые Fasticut goldens

34 PNG: 24 size/zoom baseline + 6 editing states + 4 control states.
`src/app/visual_tests.rs`: egui_kittest **0.36.2**, eframe route → настоящий `EditorApp::compose`,
native_pixels_per_point=1, workspace UI zoom, часы 1/60s, 16 settle frames, bundled egui fonts.
Каждый editing state изолирован; setup Scale=100 выражен в процентах. Начальные настройки
workspace загружены из temporary TOML: setup не создаёт ложной ошибки debounce-save.

Обычный прогон сравнивает принятые PNG: pixel color threshold=0.6, **max_failed_pixels=0**.
Missing golden — ошибка; `UPDATE_SNAPSHOTS` запрещён assertion. Сдвиг настоящего Import control
на 8 points обязан дать `SnapshotError::Diff`: это проверяет отдельный negative test.
`try_snapshot_options(...).unwrap()` обрабатывает результат каждого независимого harness;
goldens не обновляются ради зелёного результата.

```bash
cargo test --all-targets visual_tests
# Только явный генератор кандидатов, не goldens:
cargo test --all-targets visual_tests::capture_visual_candidates -- --ignored --nocapture
```

Генератор пишет только `/tmp/fasticut-golden-candidates`. Перед изменением baseline просмотреть
кандидаты, изменения и причины, затем отдельно скопировать одобренные файлы. Здесь
первый baseline принят после просмотра, обычный повторный прогон прошёл без update.
GPU/backend/OS могут влиять на raster: новый backend требует проверки расхождений,
а не повышения pixel budget. Нативные клики не автоматизированы; pointer/AccessKit tests
проверяют actions/document/presentation через настоящий UI.

## Завершающие проверки

После self-review: `cargo test --all-targets` — **594 passed, 0 failed, 1 ignored**.
Ignored — только явный генератор кандидатов; обычные raster и interaction tests выполнены.
Прежний helper-test соответствия enum/иконки заменён interaction-проверкой всех восьми
настоящих вкладок; существующие функциональные сценарии сохранены.
`cargo check --all-targets`, `cargo fmt --check`, `git diff --check`, `cargo build` проходят.
Self-review проверил владение геометрией, единый источник цветов, отсутствие ложного
workspace-save warning в harness, очищение stale card keys и успешный Retry до thumbnail.

Повторный `cargo test --all-targets` в native graphics environment: 594 pass, 1 ignored.
В ограниченном sandbox два snapshot differed на 2/9 pixels; goldens и thresholds не менялись.
Тот же полный прогон с доступом к graphics environment прошёл. Точная причина raster
разницы не установлена; для принятого baseline воспроизводить native graphics environment.
