# Финальная приёмка UI — шаг 21

> Снимки CapCut удалены из репозитория 26.12.2026 по решению владельца: чужой интерфейс и лица людей. Текст ниже исторический.

> **Исторический документ.** Описывает этап до перехода на FFmpeg (декабрь 2026). Сейчас: [media-engine.md](media-engine.md), [editing.md](editing.md).

2026-09-30, Fasticut 0.1.0, Rust stable 1.97.1, egui/eframe 0.36. Приёмка ограничена
подготовленным UI и синтетическими данными. Медиадвижок не внедрён.

`ready` — проверено в указанной области; `simulated` — проверен command/response route mock-а;
`partial` — проверена часть условий; `blocked` — отсутствует обязательный реальный компонент
или достаточный эталон. Статусы ниже не являются обещанием функционального паритета CapCut.

## Таблица исходного шага 21

Эта таблица фиксирует исходную функциональную приёмку. Строки об экспорте устарели: он настоящий, см. [media-engine.md](media-engine.md). Последующее визуальное сравнение,
полный native-набор и новые регрессии описаны в [visual-parity/README.md](visual-parity/README.md).

| Область | Статус | Доказательства | Остаточный риск |
| --- | --- | --- | --- |
| New → Import(mock) → Drop → Move/Trim/Split → Inspector → Keyframes → Save/Open → Undo/Redo → Preview(mock) → Export simulation | ready на синтетике | `app::acceptance_tests::new_import_drop_edit_inspector_keyframes_save_open_history_preview_export`: меню, import action, drag на пустую дорожку, move/trim, Ctrl+B, scroll/diamond inspector, настоящий JSON с equality, кнопки history, preview texture mesh, кнопка export и terminal UI label | FilePicker подменён; direct transport intent задаёт точное время split/keyframe/preview; inspector numeric edits покрыты отдельными interaction tests |
| Единственный владелец документа, history и savepoint | ready | `EditorController::document()` read-only; app gesture/history tests; проект после Undo равен сохранённому снимку | Реальный service не должен получать mutable Project |
| Inspector edits и keyframes | ready | `app::inspector_tests::{mixed_scale_edit_reaches_both_clips_and_undo_restores_them_together,inspector_transform_edit_changes_the_visible_canvas_geometry,keyframe_diamond_adds_and_removes_a_track_on_the_selected_clip}`; общий маршрут сохраняет animated track | Реальный compositor пока не выполняет полный creative graph |
| Link и ripple | ready | `app::link_tests` и `app::edit_modes_tests`; в частности `extending_the_first_pair_pushes_the_second_pair_and_undo_restores_everything`; все входят в полный прогон | Multi-track ripple сознательно отклоняется; не заявляется произвольный ripple editing |
| Offline source | ready для Open/missing file | `acceptance_tests::failures::offline_source_open_draws_offline_preview_without_dropping_clips`: клипы сохранены, активный preview Offline без upload; gap не блокируется | Исчезновение файла после Open должен обнаруживать real provider; real filesystem-watch отсутствует |
| Повреждённый проект и ошибка записи | ready | `acceptance_tests::failures::corrupt_open_and_real_save_failure_keep_document_and_draw_errors`: настоящий broken JSON и atomic write в каталог; document unchanged, SaveFailed нарисован, saved_at отсутствует | Crash/power-loss, сетевые filesystems и OS dialogs требуют отдельной проверки |
| Отмена задачи | simulated | `export_cancel_button_waits_for_executor_confirmation`: настоящий Cancel control, Running → Cancelling → Cancelled by executor, документ неизменён; late task events дополнительно в `export::tests` | Освобождение реальных encoder/decoder/GPU resources не проверено |
| Быстрые seek и stale responses | ready для CPU contract | `failures::rapid_ruler_seeks_reject_late_frames_and_paint_only_latest_texture`: три pointer seek, provider игнорирует отмену, новый ответ приходит раньше старых, один texture upload, discarded accounting и нарисованный mesh | GPU fences и frame leases отсутствуют |
| Thumbnail/waveform/preview/transport | simulated | `app::provider_route_tests`, `app::media_tests`, `app::preview_transport_tests`; origin label виден, playback проходит split boundary | Реального чтения контейнера/декодирования/audio output нет |
| Export | simulated | Snapshot/revision isolation, progress/cancel/retry/error tests в `export.rs`, кнопка simulation и no-file label в общем маршруте; существующий `app::export_tests` проверяет отсутствие output file | Generic LongTask передаёт только units; production encoder boundary ещё нужен |
| Настоящее окно при размерах и UI scale | partial | Четыре текущих PNG в `docs/acceptance`; headless wheel → Play → presented playback при 800×426,67 points; resize regression проходит | 125/150% — UI zoom на текущем мониторе, не смена системного DPI; native clicks и разные GPU/мониторы не автоматизированы |
| Визуальное сравнение CapCut Desktop 9.2.0 | partial | Зафиксированы `docs/references/capcut-9.2.0/{blank-editor,about}.webp`, происхождение и SHA-256; качественно просмотрены рядом с Fasticut empty | Референс пустого редактора обрезан, DPI/размеры неизвестны, остальные состояния отсутствуют; визуального паритета нет |
| Строгий визуальный паритет и полный функциональный паритет | blocked | Не получен полный набор одинаковых состояний/размеров фиксированной версии CapCut | Требуется ручной проход; интернет-скриншоты не заменяют воспроизводимый benchmark |
| Real GPU / zero-copy / decode / полный compositing | blocked | Сегодня CPU RGBA → egui texture; границы и пробелы описаны в `fastiplayer-ui-integration.md` | Нет GPU ownership/sync/release API и проверенного media backend |

## Исправленные дефекты

1. Узкая панель Player молча теряла Play и покадровые controls. `ui::preview` использует
   существующий `bar_with_pinned_right`: левая строка прокручивается, Fit/aspect закреплены.
   Нижний gap сохраняет resize-кромку timeline. Новый interaction test прокручивает строку,
   нажимает реально нарисованный Play и получает playback frame; прежний resize test проходит.
   Правка локальная: она сохраняет один transport invariant, новый production module для
   обёртки из нескольких строк лишь раздробил бы существующий код.
2. Open missing source отмечал карточку Offline, но mock-preview выдавал кадр. App проверяет
   каноническую активную композицию против `SaveFlow::unresolved_sources()` до submit; pipeline
   теряет право принять поздний ответ, surface показывает Offline. Неактивный source/gap не
   блокирует другие кадры. Нового document owner или provider API не введено.

## Interaction и snapshot-подход исходного шага 21

Context7 проверен для egui и egui_kittest: `Context::run_ui`/RawInput для существующего egui 0.36
подтверждены локальной компиляцией. EgUI-kittest поддерживает label interaction через AccessKit
и raster snapshots с features `wgpu`/`snapshot`; найденная документация не доказывает конкретную
совместимую dependency version с 0.36. Новая dependency не добавлялась: painter controls уже
имеют рабочий RawInput harness. Context7 latest snippets нельзя слепо переносить в pinned API.

Стабильные assertions проверяют нарисованные status strings, control shapes, texture meshes и
конечное состояние документа/файла; это interaction regressions, а не pixel snapshots.
На момент шага 21 PNG были ручными артефактами. Последующая visual-приёмка добавила
34 зафиксированных Fasticut raster goldens: [visual-parity/README.md](visual-parity/README.md).
`Context::load_texture` подтверждает CPU presentation; реальное окно использует eframe renderer
по умолчанию (glow в этой сборке), а не fastiplayer GPU import.

Документация: [egui](https://github.com/emilk/egui), [egui_kittest](https://crates.io/crates/egui_kittest).

## Нативный проход

Linux KDE/Wayland, отдельный workspace TOML в `/tmp`, без изменения пользовательских settings.
Запуск: `target/debug/fasticut --fixture <fixture> --window WxH --workspace <file>`;
workspace `version = 1`, `scale = "100" | "125" | "150"`. Захват Spectacle active-window,
последовательно, PNG проверены по размеру и просмотрены.

| Артефакт | Проверено визуально |
| --- | --- |
| `docs/acceptance/empty-1360x780-100.png` | Пустой document, No frame, library empty state, header и timeline |
| `docs/acceptance/demo-1200x640-150.png` | Минимальное окно, логические 800×426,67 points, simulation label, транспортная scrollbar, закреплённые Fit/aspect; library требует вертикальной прокрутки |
| `docs/acceptance/vertical-1366x768-125.png` | Вертикальный frame без растяжения, текст/видео/audio rows, транспортная overflow bar |
| `docs/acceptance/demo-1920x1080-100.png` | Все панели, mock texture и library previews, transport controls без переполнения |

При тесном размере длинные labels намеренно обрезаются/прокручиваются. Native smoke не
автоматизирует системные диалоги или монтаж мышью; эти маршруты проверены RawInput.

## Проверки исходного шага 21 и следующий ручной проход

- `RUSTUP_TOOLCHAIN=stable cargo test --all-targets`: **587 passed, 0 failed** (581 исходный + 6 новых).
- `cargo check --all-targets`, `cargo fmt --check`, `git diff --check`, `cargo build` — проходят; check без предупреждений.
- `cargo clippy --all-targets` — только прежний `field_reassign_with_default` в `state/ui_state.rs:93`, новых warnings нет.
- Self-review: документ не продублирован; preview/output не выдаются за реальные media results;
  offline gate не меняет document; cancellation не сообщает terminal раньше executor;
  transport overflow сохраняет timeline resize.

Для полной визуальной приёмки зафиксировать установленный CapCut Desktop 9.2.0, OS/DPI,
одинаковые frame/window/layout/selection и снимки всех этапов, включая inspector/keyframes,
link/ripple, offline, ошибки, export modal. Отдельно пройти реальные rfd Open/Save/Import/relink
и close confirmation, keyboard focus, второй монитор и смену системного DPI. Real GPU tests
возможны только после интеграции соответствующего backend и ownership contract.

UI готов к подключению реальных source/CPU-preview services через описанные границы с их
capabilities. Encoder, полный creative composition и zero-copy требуют явно описанных расширений.
Контракт: [fastiplayer-ui-integration.md](fastiplayer-ui-integration.md).

## Последующая visual-приёмка Desktop 9.2.0

Подтверждённые empty-editor расхождения исправлены: вкладки/порядок/подписи, neutral surfaces,
Import hierarchy и passive timeline hint. Painter primitives выделены в egui-only `fasticut-ui`,
новые widgets не дублируют layout/контроллер. Получены четыре дополнительных реальных
референса с provenance; filled timeline/selected inspector/keyframes/export settings остаются
blocked для CapCut parity. Полный паритет не заявлен.

Новая [таблица по состояниям](visual-parity/README.md) содержит reference/Fasticut links,
остаточные отличия, 24 native before + 24 after, diffs/overlays, 34 принятых raster goldens
и точный протокол UI zoom отдельно от system DPI. Собственные Fasticut interaction/raster
проверки verified; это не снимает CapCut blockers. Экспорт и preview остаются simulated.

## Настоящий reference editor в Wine

По уточнению владельца актуальный CapCut Desktop 9.5.0.4050 работает в проектном
gitignored prefix: настоящий import → timeline → playback → H.264/AAC MP4 export
проверен повторно в свежем окружении. [Снимки, версия, DPI, матрица и доказательства](references/capcut-local/README.md).
Это отдельный reference setup: медиадвижок/capabilities Fasticut не изменились,
исторические 9.2 blockers и полный визуальный/функциональный паритет не сняты.
