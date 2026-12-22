# Прилипание, связь клипов, магнит и маркеры (шаг 11)

## Где что живёт
| Забота | Владелец |
| --- | --- |
| Цели прилипания, порог, выбор цели | `timeline::snap` (`src/timeline/snap.rs`), порог — `LayoutConfig::TIMELINE_SNAP_THRESHOLD_PX` |
| Направляющая линия | `state::timeline::SnapGuide` (живёт один кадр, рисуется в `ui/timeline/ruler.rs`) |
| Масштаб на время жеста | `state::timeline::TimelineState::frozen_scale` |
| Метка связи в документе | `Clip::link()` (`Option<LinkGroupId>`), выдача — `IdAllocator::group()` |
| Последствия правки для пары | `model::project::link`: `LinkedEdit`, `Project::linked_partners`, `has_link`, `plan_partner_edits` |
| Магнит главной дорожки | `model::project::ripple`: `RippleEdit`, `RipplePlan`, `push_linked_moves` (участники связи едут вместе с каждым сдвинутым клипом) |
| Снимок жеста | `Project::clip_snapshot()` (`model/project/placement.rs`) → `state::drag::TimelineDrag::snapshot()` (положения всех клипов на момент нажатия) |
| Выбор и перетаскивание маркера | `state::marker::MarkerState`; жесты — `ui/timeline/ruler.rs`; поле имени — `ui/timeline/marker_editor.rs` |
| Удаление клипа с последствиями | `ui/timeline/delete.rs` (хвост магнита вместе с его партнёрами и уход пары одним планом) |
| Переключатели режимов | `ui::timeline::edit_modes` собирает `EditModes`; `Preview axis` выключен с причиной (исполнитель — шаг 14) |

## Правила, которые нельзя нарушать

- **Порог прилипания — экранные точки, не время.** Перевод в тики делает `snap::tolerance_ticks` через `TimelineView`; иначе на мелком масштабе прилипание промахивалось бы, а на крупном хватало полпроекта.
- **Выбор цели детерминирован:** расстояние в тиках → вес вида (плейхед важнее границы, граница важнее маркера) → время. Сравнение идёт в тиках, поэтому результат не дрожит между кадрами.
- **Прилипание и магнит считаются от снимка, а не от текущего документа.** Живой предпросмотр применяется каждый кадр, поэтому «текущее место» уже сдвинуто. Жест приносит `Project::clip_snapshot()` со всеми клипами: хвост выбирает модель (`Project::tail_of_snapshot` — дорожка правки и точка отсчёта), места участников связи `push_linked_moves` берёт из того же снимка, и точка отсчёта хвоста тоже: у переезда это `entry.start + длительность`, а не живой `clip.end()`, иначе конец группы уползает вместе с предпросмотром.
- **Alt снимает прилипание на время удержания** (событие `ModifiersChanged` в тестах, `ui.input(|i| i.modifiers.alt)` в кадре); переключатель в состоянии остаётся включённым.
- **Масштаб вида заморожен, пока жест открыт.** Иначе в режиме вписывания клип уезжает сам: длительность проекта меняется от правки. Заморозка начинается в `begin_drag` и снимается в `end_drag`/`cancel_interaction`.
- **Связь — явная метка группы, а не соседство.** `link_clips` требует минимум два клипа на **разных** дорожках; участники одной группы на одной дорожке отклоняются и командой, и при чтении файла.
- **Связь расширяет набор жеста до его начала**, и только от основы: если клип под курсором уже выделен — расширяется всё выделение, иначе только этот клип (перетаскивание невыделенного клипа заменяет выделение и не тащит чужие).
- **Правка пары — одна групповая команда** (`EditorCommand::Group`): связанный разрез, удаление и удаление с хвостом магнита применяются целиком или не применяются.
- **Магнит действует только на главной видеодорожке и только на правку одной дорожки.** Хвост — «всё, что начинается не раньше прежнего конца правки» (обрезка — не раньше прежнего края, удаление — не раньше конца удаляемого клипа).
- **Политика связи у магнита приходит явно** (`LinkPolicy::{PreserveLinks, IgnoreLinks}`, собирается `LinkPolicy::of(modes.linked)` на месте вызова): выключенный переключатель обязан выключать и связь внутри магнита.
- **Край основного клипа проверяется до плана пары** — в обеих ветках, и в `trim_step::plan_trim` (без магнита), и в `ripple_trim` (с магнитом): пользователь взялся за этот край, поэтому причину отказа он должен узнать про свой клип. Тест `ui::timeline::gesture::trim_step::tests::primary_reason_wins_over_a_locked_partner_track` проверяет обе ветки на паре «материал ролика исчерпан + запертая дорожка голоса» и требует `SourceRangeExceedsMedia`, а не `LinkedTrackLocked`.
- **Обрезка и связь считаются одним модельным планом.** `ripple_trim` возвращает обрезку клипа, обрезку его пары и сдвиг хвоста; проверка края у самого клипа идёт с исключением хвоста (`Project::plan_trim(..., also_moving)`), поэтому расширение правого края встык проходит: сосед сам уезжает вперёд. Участники связи живут на других дорожках, где `plan_trim` отвечает `Placement::Free`, поэтому хвост главной дорожки им не помеха.
- **Хвост магнита везёт связанных партнёров каждого сдвинутого клипа** (`push_linked_moves`): иначе пара разошлась бы — один едет, второй стоит. Запертая дорожка партнёра или уход за начало проекта отклоняют всю правку (`LinkedTrackLocked`, `NegativeTimelineStart`). Партнёра, который уже в плане, второй раз не двигают; партнёра, которого нет в снимке, план называет `ClipNotFound`.
- **Чего магнит не берёт:** переезд на другую дорожку и группа с разных дорожек (связанная пара — такой случай). Ответ `RipplePlan::NotApplicable`, и правка идёт обычным порядком группы: смещения и синхронность пары сохраняются, но хвост дорожки не едет.
- **Удаление считает по своему снимку** (`ripple_delete` берёт `clip_snapshot` в момент расчёта): удаление применяется одной командой на клик, живого предпросмотра у него нет.
- **Маркер принадлежит документу.** Время и имя меняются командами (`MoveMarker`, `RenameMarker`, `DeleteMarker`); выбор и черновик имени — состояние интерфейса. Точка нажатия маркера берётся из `press_origin`, а не из текущего курсора.
- **Двойной клик и обычный клик по линейке — разные ветки одного условия:** второй клик двойного egui сообщает и как обычный, поэтому ветки соединены через `else`.
- **Поле имени маркера забирает фокус в первом кадре** (`first_frame` по отсутствию черновика) и подтверждает ввод по Enter в кадре фокуса или его потери.
- **Перетаскивание маркера не считает маркеры целями** (`snap::targets_without_markers`): иначе прежнее место маркера притягивало бы его самого. Плейхед и границы клипов притягивают по-прежнему.
- **Кнопка без исполнителя выключена с причиной.** Так сделан `Preview axis` (`ui::timeline::toolbar::preview_axis_availability`).

## Маршрут ввода
- `ui/timeline/gesture/` — каталог: `mod.rs` (режимы `EditModes`, начало жеста, завершение, защита, перевод шагов плана в команды), `move_step.rs` (прилипание + магнит + план группы), `trim_step.rs` (магнит первым, иначе край и план пары), `tests.rs`.
- `ui/timeline/clips.rs` — плашки: связанное выделение, связанный разрез, заморозка масштаба при начале жеста.
- `ui/timeline/ruler.rs` — линейка: скраббинг, маркеры (выбор, перетаскивание, двойной клик), направляющая прилипания.
- `ui/timeline/toolbar.rs` — кнопка «Delete marker» (выключена с причиной без выбранного маркера); режимы (Autosnapping, Linkage, Main track magnet) идут в `EditModes`.

## Тесты
- Прилипание без окна: `timeline::snap::tests`.
- Связь и магнит без окна: `model::project::link::tests`, `model::project::ripple::tests::{tail_move_carries_linked_partners, trim_carries_linked_partners_of_the_tail, delete_carries_linked_partners_of_the_tail, locked_partner_track_refuses_the_magnet_plan, trim_can_extend_into_the_tail, trim_can_extend_into_the_tail_with_links}`, `ui::timeline::gesture::trim_step::tests` (в том числе `primary_reason_wins_over_a_locked_partner_track`: край основного клипа проверяется до плана пары в обеих ветках — с магнитом и без, поэтому причина отказа про свой клип, а не про замок чужой дорожки), `ui::timeline::delete::tests`.
- Файл: `project_file::tests::round_trip::{markers_survive_round_trip, clip_links_survive_round_trip}`, `model::project::restore::tests::{group_on_one_track_is_rejected, group_id_matching_an_object_id_is_rejected, one_group_may_repeat_its_label, single_member_group_is_allowed}`.
- Сквозные в настоящем кадре: `app::edit_modes_tests` (положения переключателей, Alt, направляющая линия, отсутствие дрейфа), `app::link_tests` (в том числе `extending_the_first_pair_pushes_the_second_pair_and_undo_restores_everything` — расширение края первой пары везёт вторую пару целиком и одна отмена возвращает всё; этот тест ловит накопление сдвига у участника связи), `app::marker_tests`, `app::gesture_tests::dragging_an_unselected_clip_replaces_the_selection`.
- Приёмки переезда сверяют место с курсором, а не «куда-нибудь вправо»: `app::edit_modes_tests::main_track_magnet_pushes_the_next_clip_and_undo_restores_both` (магнит: клип доезжает до точки курсора) и `app::link_tests::linked_video_and_audio_move_and_split_together` (пара; прилипание в этой приёмке выключено, чтобы проверка была точной). В `app::gesture_tests::dragging_a_clip_moves_it_and_records_one_undo` расстояние не сверяется: курсор уходит за область времени и вид подкручивает автопрокрутка.
- Приёмка шага: `docs/ui-readiness.md` §5.15; изменения по файлам — §20; итог: 413 тестов, `cargo check` без предупреждений, 2 прежних предупреждения clippy, 3 прежних файла без fmt.

Known limitation: a linked clip dragged onto the track of its partner keeps the link in memory, while opening the file drops it (`restore.rs`, `group_tracks`). Found by random montages (seed 222 of 250, 2026-12-23). Dropping the link in `move_clip` is wrong: a group moves clip by clip, and two linked sounds moved one track down would be parted midway.
