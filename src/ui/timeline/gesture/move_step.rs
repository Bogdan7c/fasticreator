//! Перемещение клипов: план размещения, прилипание и магнит главной дорожки.
//!
//! Здесь собирается решение по перемещению. Порядок разбора один и тот же на каждом кадре:
//! 1. полный сдвиг считается от точки нажатия, а не от прошлого кадра;
//! 2. прилипание притягивает границы клипа к важным точкам и запоминает направляющую линию;
//! 3. с магнитом клип встаёт между другими на главной дорожке; без него работает обычный план;
//! 4. над верхней дорожкой картинке заводится новая, под нижней — звуку.
//!
//! Решение считается на **значениях** и только затем применяется к состоянию жеста: пока план
//! читает документ, изменяемого доступа к состоянию нет, поэтому расчёт остаётся честным.

// Импортируем план размещения и его итоги: по ним строится предпросмотр.
use crate::model::project::{EditPlan, EditStep, NewTrackPlace, ShiftPlan, TrackKind};
// Импортируем перенос с магнитом, политику связи и ответ магнита.
use crate::model::project::{LinkPolicy, MagneticMove, RipplePlan};
// Импортируем документ: по нему проверяется место.
use crate::model::project::Project;
// Импортируем устойчивый идентификатор клипа: занимать место может конкретный клип.
use crate::model::ids::ClipId;
// Импортируем точное время: сдвиг считается в тиках.
use crate::model::time::Time;
// Импортируем состояние интерфейса: жест живёт в нём.
use crate::state::UiState;
// Импортируем состояние активного жеста.
use crate::state::drag::{PendingTrack, TimelineDrag};
use crate::ui::timeline::rows::RowUnderPointer;
// Импортируем вид цели прилипания для направляющей линии.
use crate::state::timeline::SnapGuide;
// Импортируем прилипание сдвига клипа.
use crate::timeline::snap::{snap_shift, targets};
// Импортируем видимое окно времени: через него порог прилипания переводится во время.
use crate::timeline::view::TimelineView;
// Импортируем действия интерфейса: панель отправляет их владельцу документа.
use crate::editor::{EditorAction, EditorCommand};
// Импортируем описание места клипа: по нему рисуется предпросмотр.
use crate::model::project::PlacedClip;
// Импортируем действия и режимы монтажа из родительского модуля жеста.
use super::{DragStep, EditModes, actions_for_steps};

// Решение по перемещению: что считать и что отправить документу.
enum MovePlan {
    // Обычный план группы: клипы встают на места, свободная дорожка ищется перескоком.
    Group(ShiftPlan),
    // Магнит главной дорожки: правка и хвост дорожки идут шагами одного действия.
    Magnet(EditPlan),
    /// Клип увели за край списка дорожек.
    NewTrack(PendingTrack),
}

// Считаем предпросмотр перемещения и решаем, что отправить документу.
pub(super) fn advance(
    // Состояние интерфейса: активный жест.
    state: &mut UiState,
    // Документ: по нему проверяется место.
    project: &Project,
    // Видимое окно времени: через него порог прилипания переводится во время.
    view: TimelineView,
    // Время под курсором в текущем кадре.
    pointer_time: Time,
    // Номер дорожки, над которой стоит курсор.
    row: RowUnderPointer,
    // Режимы монтажа: прилипание и магнит.
    modes: EditModes,
) -> DragStep {
    // Плейхед — тоже цель прилипания, а живёт он в состоянии плеера, а не в документе.
    let playhead = state.player.playhead();
    // Читаем жест: он держит стартовые значения жеста и не меняется на этом шаге.
    let Some(drag) = state.timeline.drag() else {
        // Жеста нет: считать нечего.
        return DragStep::Idle;
    };
    // Прилипание и план считаются на неизменяемом жесте, поэтому результат собирается в значения.
    let decision = decide(project, view, playhead, drag, pointer_time, row, modes);
    // Записываем направляющую линию прилипания: её рисует панель поверх дорожек.
    let guide = decision.guide;
    // Направляющая линия живёт один кадр.
    super::set_snap_guide(state, guide);
    // Применяем решение к состоянию жеста и собираем команды.
    apply(
        state,
        decision.plan,
        decision.time_shift,
        decision.track_delta,
    )
}

// Решение по жесту перемещения, посчитанное по документу.
struct MoveDecision {
    // Сдвиг группы по времени после прилипания.
    time_shift: Time,
    // Сдвиг группы по дорожкам: он виден из номера дорожки под курсором.
    track_delta: i64,
    // План правки: обычный или магнит.
    plan: MovePlan,
    // Направляющая линия прилипания: `None`, если правка ни к чему не притянулась.
    guide: Option<SnapGuide>,
}

// Считаем решение по перемещению: прилипание, затем план.
fn decide(
    // Документ: по нему проверяется место.
    project: &Project,
    // Видимое окно времени.
    view: TimelineView,
    // Время плейхеда: оно тоже цель прилипания.
    playhead: Time,
    // Активный жест: стартовые значения и опорный клип.
    drag: &TimelineDrag,
    // Время под курсором в текущем кадре.
    pointer_time: Time,
    // Номер дорожки, над которой стоит курсор.
    row: RowUnderPointer,
    // Режимы монтажа.
    modes: EditModes,
) -> MoveDecision {
    // Сдвиг не даёт группе уехать левее начала проекта: клип двигается целиком.
    let requested_shift = drag.clamped_move_shift(pointer_time);
    // Номер дорожки опорного клипа на момент нажатия.
    let primary_row = drag
        .anchors()
        .iter()
        .find(|anchor| anchor.clip == drag.primary())
        .map(|anchor| anchor.track_index);
    // Сдвиг по дорожкам: курсор мог уйти на другую строку или за пределы списка.
    let track_delta = match (primary_row, row) {
        // Сдвиг считается как разница номеров дорожек.
        (Some(primary_row), RowUnderPointer::Track(target)) => {
            i64::try_from(target).unwrap_or(0) - i64::try_from(primary_row).unwrap_or(0)
        }
        // Курсор вне дорожек: вертикальный сдвиг не меняется.
        _ => drag.track_delta(),
    };
    // Прилипание притягивает границы клипа к важным точкам.
    let (time_shift, guide) = snap_move(project, view, playhead, drag, requested_shift, modes);
    let edit = MagneticMove {
        moving: drag.anchors(),
        primary: drag.primary(),
        snapshot: drag.snapshot(),
        time_shift,
        track_delta,
        links: LinkPolicy::of(modes.linked),
    };
    let plan = if let Some(place) = place_outside_rows(project, drag, row) {
        // Клип увели за край списка: дорожку заведёт отпускание кнопки.
        match project.plan_lift_companions(edit, modes.magnet) {
            Ok(companions) => MovePlan::NewTrack(PendingTrack { place, companions }),
            Err(error) => MovePlan::Magnet(EditPlan::Refused(error)),
        }
    } else {
        let magnetic = if modes.magnet {
            project.plan_magnetic_move(edit)
        } else {
            RipplePlan::NotApplicable
        };
        match magnetic {
            RipplePlan::Applied(plan) => MovePlan::Magnet(plan),
            // Главной дорожки правка не касается: работает обычный план группы.
            RipplePlan::NotApplicable => MovePlan::Group(project.plan_shift(
                drag.anchors(),
                drag.primary(),
                time_shift,
                track_delta,
            )),
        }
    };
    // Клип, вставший на склейку, к цели прилипания уже не относится: линия бы врала.
    let guide = guide.filter(|_| !lands_elsewhere(&plan, drag, time_shift));
    // Отдаём посчитанное решение.
    MoveDecision {
        // Сдвиг после прилипания.
        time_shift,
        // Вертикальный сдвиг группы.
        track_delta,
        // План правки.
        plan,
        // Направляющая линия прилипания.
        guide,
    }
}

/// Место новой дорожки, если указатель вышел за край списка: картинке сверху, звуку снизу.
///
/// Работает для клипа со своей связью. Клип, который и так один на крайней дорожке,
/// новой не получает: старая осталась бы пустой.
fn place_outside_rows(
    project: &Project,
    drag: &TimelineDrag,
    row: RowUnderPointer,
) -> Option<NewTrackPlace> {
    if !project.moves_alone(drag.anchors(), drag.primary()) {
        return None;
    }
    let home = drag
        .anchors()
        .iter()
        .find(|anchor| anchor.clip == drag.primary())?
        .track_index;
    let kind = project.tracks().get(home)?.kind();
    let place = match (row, kind) {
        (RowUnderPointer::AboveAll, TrackKind::Video | TrackKind::Text) => {
            project.place_for_new_track(kind)
        }
        (RowUnderPointer::BelowAll, TrackKind::Audio) => NewTrackPlace::Bottom,
        _ => return None,
    };
    let edge = match place {
        NewTrackPlace::Above(neighbour) => project
            .tracks()
            .iter()
            .position(|track| track.id() == neighbour)?,
        NewTrackPlace::Bottom => project.tracks().len().checked_sub(1)?,
    };
    let neighbours = drag
        .snapshot()
        .iter()
        .filter(|planned| planned.track_index == home)
        .count();
    (home != edge || neighbours > 1).then_some(place)
}

/// Поставил ли магнит клип не туда, куда его ведёт прилипание.
fn lands_elsewhere(plan: &MovePlan, drag: &TimelineDrag, time_shift: Time) -> bool {
    let MovePlan::Magnet(EditPlan::Steps(steps)) = plan else {
        return false;
    };
    let wanted = super::shift_start(drag, time_shift);
    steps.iter().any(|step| {
        matches!(*step, EditStep::Move { clip, start, .. }
            if clip == drag.primary() && start != wanted)
    })
}

// Прилипаем сдвиг перемещения к важным точкам таймлайна.
//
// Прилипают границы опорного клипа: он и есть тот клип, за который взялся пользователь.
// Свои границы в список целей не попадают — иначе клип притягивался бы к самому себе.
fn snap_move(
    // Документ: из него собираются цели прилипания.
    project: &Project,
    // Видимое окно времени: через него порог переводится во время.
    view: TimelineView,
    // Время плейхеда: оно тоже цель прилипания.
    playhead: Time,
    // Активный жест: стартовые значения и опорный клип.
    drag: &TimelineDrag,
    // Запрошенный сдвиг правки.
    requested_shift: Time,
    // Режимы монтажа.
    modes: EditModes,
) -> (Time, Option<SnapGuide>) {
    // Выключенное прилипание не меняет сдвиг.
    if !modes.snapping {
        // Сдвиг остаётся таким, каким его запросили.
        return (requested_shift, None);
    }
    // Клип, за который потянули: по его границам считается прилипание.
    let Some(clip) = project.clip(drag.primary()) else {
        // Клипа нет: прилипать нечем.
        return (requested_shift, None);
    };
    // Положение клипа на момент нажатия: от него считается прилипание, а не от текущего места.
    let Some(anchor) = drag
        .anchors()
        .iter()
        .find(|entry| entry.clip == drag.primary())
    else {
        // Опорного клипа в жесте нет: прилипать нечем.
        return (requested_shift, None);
    };
    // Прежний диапазон клипа: длительность правка перемещения не меняет.
    let before = crate::model::time::TimeRange::assume(
        anchor.start,
        Time::from_ticks(anchor.start.ticks().saturating_add(clip.duration().ticks())),
    );
    // Клипы жеста не притягивают сами себя.
    let moving: Vec<ClipId> = drag.anchors().iter().map(|entry| entry.clip).collect();
    // Собираем цели прилипания из документа.
    let targets = targets(project, playhead, &moving);
    // Прилипаем сдвиг клипа: к цели тянутся его границы на момент нажатия.
    let snapped = snap_shift(
        view,
        before,
        requested_shift,
        &targets,
        modes.snap_threshold_px,
    );
    // Направляющая линия показывает, к чему именно притянулась правка.
    let guide = snapped.target.map(|target| SnapGuide {
        // Время цели.
        at: target.at,
        // Вид цели: по нему выбирается цвет линии.
        kind: target.kind,
    });
    // Отдаём сдвиг после прилипания и направляющую линию.
    (snapped.shift, guide)
}

// Применяем решение к состоянию жеста и собираем команды для документа.
fn apply(
    // Состояние интерфейса: активный жест.
    state: &mut UiState,
    // План правки.
    plan: MovePlan,
    // Сдвиг группы по времени.
    time_shift: Time,
    // Сдвиг группы по дорожкам.
    track_delta: i64,
) -> DragStep {
    // Берём жест на изменение: решение уже посчитано по документу.
    let Some(drag) = state.timeline.drag_mut() else {
        // Жест закрылся между расчётом и применением: команд не будет.
        return DragStep::Idle;
    };
    // Разбираем план правки.
    match plan {
        // Обычный план группы: места клипов приходят готовыми.
        MovePlan::Group(ShiftPlan::Placed(placed)) => {
            // Запоминаем предпросмотр для отрисовки.
            drag.set_preview(time_shift, track_delta, placed.clone(), None);
            // Новая дорожка больше не нужна: место нашлось.
            drag.set_pending_track(None);
            // Сбрасываем прошлый отказ: место нашлось.
            drag.set_refusal(None);
            // Стоящий на месте курсор не отправляет повторную команду.
            if !drag.should_send() {
                // Ничего не изменилось.
                return DragStep::Idle;
            }
            // Отмечаем сдвиг отправленным до сборки команд.
            drag.mark_sent();
            // Собираем команды переезда: по одной на каждый клип группы.
            let commands = placed
                .iter()
                .map(|placement| {
                    // Клип переезжает на свою дорожку в своё время.
                    EditorAction::Command(EditorCommand::MoveClip {
                        // Клип, который переезжает.
                        clip: placement.clip,
                        // Дорожка, на которую он встаёт.
                        to_track: placement.track,
                        // Новое начало клипа на таймлайне.
                        start: placement.start,
                    })
                })
                .collect();
            // Отдаём команды панели: жест открыт, поэтому история получит одну запись.
            DragStep::Commands(commands)
        }
        // На главной дорожке место занято: команда не отправляется, плашка краснеет.
        MovePlan::Group(ShiftPlan::Conflict { by }) => {
            // Предпросмотра нет: показываем конфликт.
            drag.set_preview(time_shift, track_delta, Vec::new(), Some(by));
            // Новая дорожка здесь не поможет: клипы не расставить с сохранением смещений.
            drag.set_pending_track(None);
            // Отказ объяснять нечего: конфликт виден на экране.
            drag.set_refusal(None);
            // Команд не будет.
            DragStep::Blocked
        }
        // Свободной дорожки нет: нужна новая — но создаёт её только подтверждение жеста.
        MovePlan::Group(ShiftPlan::NeedsTrack { above, .. }) => {
            // Предпросмотр пуст: место для клипа появится при подтверждении.
            drag.set_preview(time_shift, track_delta, Vec::new(), None);
            // Запоминаем, что под клип нужна новая дорожка.
            drag.set_pending_track(Some(PendingTrack {
                place: NewTrackPlace::Above(above),
                companions: Vec::new(),
            }));
            // В документ во время движения не пишем ничего: дорожка появится на отпускании.
            DragStep::Blocked
        }
        // Правка не описывает монтаж: объясняем причину при отпускании.
        MovePlan::Group(ShiftPlan::Refused(error)) => {
            // Предпросмотра нет: правка невозможна.
            drag.set_preview(time_shift, track_delta, Vec::new(), None);
            // Новая дорожка отказ не лечит: причина в самой правке.
            drag.set_pending_track(None);
            // Запоминаем причину отказа: её покажет служебная полоса.
            drag.set_refusal(Some(error));
            // Команд не будет.
            DragStep::Blocked
        }
        MovePlan::NewTrack(pending) => {
            drag.set_preview(time_shift, track_delta, Vec::new(), None);
            drag.set_pending_track(Some(pending));
            drag.set_refusal(None);
            DragStep::Blocked
        }
        // Магнит посчитал шаги: правка и хвост дорожки идут одним действием.
        MovePlan::Magnet(EditPlan::Steps(steps)) => {
            // Предпросмотр строится из шагов переезда: клипы встают на новые места.
            drag.set_preview(
                time_shift,
                track_delta,
                steps
                    .iter()
                    .filter_map(|step| match *step {
                        // Переезд клипа — часть предпросмотра.
                        EditStep::Move {
                            clip,
                            to_track,
                            start,
                        } => Some(PlacedClip {
                            // Клип, который переезжает.
                            clip,
                            // Дорожка, на которую он встанет.
                            track: to_track,
                            // Новое начало клипа.
                            start,
                        }),
                        // Остальные шаги магнита места клипа не описывают.
                        _ => None,
                    })
                    .collect(),
                None,
            );
            // Новая дорожка магниту не нужна: он работает по той же дорожке.
            drag.set_pending_track(None);
            // Сбрасываем прошлый отказ: магнит посчитал правку.
            drag.set_refusal(None);
            // Стоящий на месте курсор не отправляет повторную команду.
            if !drag.should_send() {
                // Ничего не изменилось.
                return DragStep::Idle;
            }
            // Отмечаем сдвиг отправленным до сборки команд.
            drag.mark_sent();
            // Переводим шаги плана в команды документа.
            DragStep::Commands(actions_for_steps(&steps))
        }
        // Магнит назвал помеху: показываем конфликт.
        MovePlan::Magnet(EditPlan::Blocked { by }) => {
            // Предпросмотра нет: показываем конфликт.
            drag.set_preview(time_shift, track_delta, Vec::new(), Some(by));
            // Новая дорожка магниту не поможет: он не перескакивает по дорожкам.
            drag.set_pending_track(None);
            // Отказ объяснять нечего: конфликт виден на экране.
            drag.set_refusal(None);
            // Команд не будет.
            DragStep::Blocked
        }
        // Магнит отказал по причине модели: объясняем её при отпускании.
        MovePlan::Magnet(EditPlan::Refused(error)) => {
            // Предпросмотра нет: правка невозможна.
            drag.set_preview(time_shift, track_delta, Vec::new(), None);
            // Новая дорожка отказ не лечит.
            drag.set_pending_track(None);
            // Запоминаем причину отказа: её покажет служебная полоса.
            drag.set_refusal(Some(error));
            // Команд не будет.
            DragStep::Blocked
        }
    }
}
