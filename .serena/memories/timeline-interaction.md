# Ввод таймлайна: жест, выделение, скраббинг, прилипание, магнит и маркеры (шаги 10–11)

## Где что живёт
| Забота | Владелец |
| --- | --- |
| Время↔пиксели | `timeline::view::TimelineView`; вертикаль строк = `ui::timeline::rows::TrackRows` |
| Выделенные клипы | `state::selection::ClipSelection`, методы на `UiState`; одиночного `Option<ClipId>` больше нет |
| Активный жест и рамка | `state::drag::TimelineDrag` + `Marquee`; хранятся в `TimelineState` |
| Снимок жеста | `Project::clip_snapshot()` → `TimelineDrag::snapshot()`: положения всех клипов на момент нажатия, из него магнит выбирает хвост и места участников связи |
| Режимы кадра | `ui::timeline::gesture::EditModes` (прилипание, магнит, связь, порог прилипания) |
| Прилипание и направляющая | `timeline::snap`, `state::timeline::SnapGuide` |
| Маркеры | документ `Project::markers()`; выбор и жест — `state::marker::MarkerState` |
| План места | `model::project::placement`: `Project::plan_shift`, `plan_trim`, `plan_move`, `main_track`, `track_of_clip` |
| План связи и магнита | `model::project::link`, `model::project::ripple`; шаги плана — `EditStep`/`EditPlan` |
| Удаление с последствиями | `ui::timeline::delete::delete_clip` |
| Транзакция жеста | `editor::EditorController`: begin/commit/cancel_gesture |

## Правила, которые нельзя нарушать

- **Один жест = одна запись истории.** Панель посылает BeginGesture на нажатии, команды живого предпросмотра каждый кадр движения и CommitGesture (CancelGesture при конфликте) на отпускании.
- **Превью считается от стартовых значений.** Каждая команда — абсолютное место, а не дельта, поэтому погрешность не копится. Это же правило обязательно для магнита: и хвост дорожки, и места участников связи считаются по снимку документа на момент нажатия (`Project::clip_snapshot`); чтение «текущего места» из документа копило бы сдвиг у тех клипов, которых двигает не сам жест (найдено тестом `app::link_tests::extending_the_first_pair_pushes_the_second_pair_and_undo_restores_everything`).
- **Точка нажатия — `press_origin`, а не `interact_pointer_pos`.** На кадре начала жеста egui отдаёт уже сдвинутый курсор. Правило действует и для маркеров.
- **Стартовые значения в таймлайне, транзакция — у владельца документа** (согласовано с человеком).
- **Масштаб вида заморожен на время жеста** (`TimelineState::frozen_scale`): в режиме вписывания длительность проекта меняется от правки, и без заморозки клип уезжал бы сам, а прилипание слетало бы.
- **Замки и конфликт размера проверяет модель, не только курсор.** `project::placement` повторяет проверки команд и называет помеху; панель спрашивает план перед командой.
- **На главной видеодорожке (`main_track` = последняя Video дорожка списка) наложение запрещено, на оверлейных разрешено.** С магнитом включённым по умолчанию горизонтальный переезд на главной дорожке везёт хвост; перескок на свободную дорожку остаётся правилом шага 10 и работает при выключенном магните.
- **Группа — всё или ничего:** сохраняются взаимные смещения и сдвиг на то же число дорожек.
- **Набор жеста перемещения** собирается из выделения, если клип под курсором уже выделен, иначе — только из этого клипа; при включённой связи к основе добавляются партнёры каждого участника.
- **Trim** — только тот клип, за край которого потянули; края с приоритетом над телом. С включённой связью к нему добавляются участники пары (тот же край, та же величина таймлайна).
- **«пауза при скраббинге»** живёт в `workspace.toml` (`pause_on_scrub`, по умолчанию true); кнопка «Pause on scrubbing» в тулбаре меняет её через `WorkspaceAction::SetPauseOnScrub`.
- **Клик по маркеру имеет приоритет над скраббингом**: `ruler::show` возвращает `RulerOutcome { seek, actions }`, и попадание по маркеру съедает клик.

## Маршрут ввода
- `ui/timeline/grab.rs` — зоны нажатия (без egui и документа).
- `ui/timeline/rows.rs` — раскладка строк и поиск строки под курсором.
- `ui/timeline/gesture/mod.rs` — общая часть жеста; `gesture/move_step.rs` и `gesture/trim_step.rs` — расчёт каждой правки.
- `ui/timeline/clips.rs` — отрисовка плашек и связка событий egui с жестом, тень предпросмотра, связанное выделение и разрез.
- `ui/timeline/ruler.rs` — скраббинг, маркеры, направляющая прилипания; `ui/timeline/marker_editor.rs` — поле имени маркера.
- `ui/timeline/toolbar.rs` — инструменты, зум, режимы, удаление клипа и маркера.
- Автопрокрутка у краёв вида — `ui/timeline/mod.rs::follow_pointer_edges`.
- Рамка НЕ открывает жест документа: она меняет только выделение (состояние интерфейса).

## Тесты
- Модель: `model::project::tests`, `model::project::link::tests`, `model::project::ripple::tests`, `model::time::tests::half_open_ranges_intersect_only_when_they_share_a_tick`.
- Жест без окна: `state::drag::tests`, `state::marker::tests`, `ui::timeline::grab::tests`, `ui::timeline::rows::tests`, `ui::timeline::gesture::tests`, `ui::timeline::gesture::trim_step::tests`, `timeline::snap::tests`.
- Сквозные жесты в настоящем кадре: `app::gesture_tests` (шаг 10), `app::edit_modes_tests`, `app::link_tests`, `app::marker_tests` (шаг 11).
- Приёмка шагов: `docs/ui-readiness.md` §5.14 (шаг 10) и §5.15 (шаг 11).


## Timeline keyframes
- `ui::timeline::keyframes`: lanes of the one selected clip, each lane is a small graph (`Levels`: key height = its value). More than five lanes scroll. Diamond: click selects, drag → `MoveClipKeyframe` in one gesture, right click → menu. The line between two keys is a button: any click opens the easing menu.
- `ui::key_menu::KeyMenu` is the only easing menu (inspector diamond, lane key, lane stretch): presets, `widgets::curve_editor` (one drag = one undo), delete key, remove all.
- `paint_marks` draws key marks on the clip itself, not interactive.
- `TimelineState` owns `keyframe_lanes_expanded`, `KeyframeSelection`, `KeyframeDrag`; previous/next stay on the selected knob, otherwise the nearest key of any knob.
