# Ввод таймлайна: жест, выделение и скраббинг (шаг 10)

## Где что живёт
| Забота | Владелец |
| --- | --- |
| Время↔пиксели | `timeline::view::TimelineView`; вертикаль строк = `ui::timeline::rows::TrackRows` |
| Выделенные клипы | `state::selection::ClipSelection`, методы на `UiState`; одиночного `Option<ClipId>` больше нет |
| Активный жест и рамка | `state::drag::TimelineDrag` + `Marquee`; хранятся в `TimelineState` |
| План места | `model::project::placement`: `Project::plan_shift`, `plan_trim`, `plan_move`, `main_track`, `track_of_clip` |
| Транзакция жеста | `editor::EditorController`: begin/commit/cancel_gesture |

## Правила, которые нельзя нарушать

- **Один жест = одна запись истории.** Панель посылает BeginGesture на нажатии, команды живого предпросмотра каждый кадр движения и CommitGesture (CancelGesture при конфликте) на отпускании.
- **Превью считается от стартовых значений.** Каждая команда — абсолютное место, а не дельта, поэтому погрешность не копится.
- **Точка нажатия — `press_origin`, а не `interact_pointer_pos`.** На кадре начала жеста egui отдаёт уже сдвинутый курсор.
- **Стартовые значения в таймлайне, транзакция — у владельца документа** (согласовано с человеком).
- **Замки и конфликт размера проверяет модель, не только курсор.** `project::placement` повторяет проверки команд и называет помеху; панель спрашивает план перед командой.
- **На главной видеодорожке (`main_track` = последняя Video дорожка списка) наложение запрещено, на оверлейных разрешено** — как в CapCut Desktop. Занятое место: перескок на свободную дорожку того же вида (выше, затем ниже); если свободной нет и это одиночный клип — план просит новую дорожку, и переезд идёт одной командой `MoveClipToNewTrack` в момент подтверждения жеста (в проект до конца жеста ничего не пишется).
- **Группа — всё или ничего:** сохраняются взаимные смещения и сдвиг на то же число дорожек.
- **Trim** — только тот клип, за край которого потянули; края с приоритетом над телом.
- **«пауза при скраббинге»** живёт в `workspace.toml` (`pause_on_scrub`, по умолчанию true); кнопка «Pause on scrubbing» в тулбаре меняет её через `WorkspaceAction::SetPauseOnScrub`.

## Маршрут ввода
- `ui/timeline/grab.rs` — зоны нажатия (без egui и документа).
- `ui/timeline/rows.rs` — раскладка строк и поиск строки под курсором.
- `ui/timeline/gesture.rs` — решения: якоря, план, команды, завершение, рамка.
- `ui/timeline/clips.rs` — отрисовка плашек и связка событий egui с жестом, тень предпросмотра.
- Автопрокрутка у краёв вида — `ui/timeline/mod.rs::follow_pointer_edges`.
- Рамка НЕ открывает жест документа: она меняет только выделение (состояние интерфейса).

## Тесты
- Модель: `model::project::tests` и `model::time::tests::half_open_ranges_intersect_only_when_they_share_a_tick`.
- Жест без окна: `state::drag::tests`, `ui::timeline::grab::tests`, `ui::timeline::rows::tests`, `ui::timeline::gesture::tests`.
- Сквозные жесты в настоящем кадре: `app::gesture_tests::{dragging_a_clip_moves_it_and_records_one_undo, dragging_a_clip_onto_a_neighbour_creates_an_overlay_track, left_trim_at_double_speed_moves_the_source_offset_twice, grabbing_the_edge_trims_instead_of_moving, trim_past_the_source_changes_nothing, escape_cancels_a_clip_drag_without_history, marquee_selects_the_touched_clips_and_empty_click_clears_it, scrubbing_the_ruler_moves_the_playhead_and_pauses_playback, scrubbing_keeps_playing_when_the_pause_setting_is_off}`.
- Приёмка шага 10: `docs/ui-readiness.md` §5.14.
