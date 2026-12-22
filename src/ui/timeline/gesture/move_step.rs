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
use crate::model::project::{ClipOpError, EditPlan, EditStep, NewTrackPlace, ShiftPlan, TrackKind};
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
// Импортируем описание места клипа: по нему рисуется предпросмотр.
use crate::model::project::PlacedClip;
// Импортируем действия и режимы монтажа из родительского модуля жеста.
use super::{DragStep, EditModes, actions_for_steps};

/// Решение по перемещению: что показать и что отправить документу.
enum MovePlan {
    /// Клипы встают на места. Вместе с ними могут ехать соседи и связанный звук.
    Steps(Vec<EditStep>),
    /// Место занято: мешающий клип краснеет, команда не отправляется.
    Conflict { by: ClipId },
    /// Правка не описывает монтаж: причину покажет отпускание кнопки.
    Refused(ClipOpError),
    /// Под клип нужна новая дорожка. Её заводит отпускание кнопки, а не движение мыши.
    NewTrack(PendingTrack),
}

impl MovePlan {
    fn of_magnet(plan: EditPlan) -> Self {
        match plan {
            EditPlan::Steps(steps) => Self::Steps(steps),
            EditPlan::Blocked { by } => Self::Conflict { by },
            EditPlan::Refused(error) => Self::Refused(error),
        }
    }

    /// Добавляет к плану возврат соседей, которых раздвинул прошлый кадр жеста.
    ///
    /// Магнит в этом не нуждается: он сам расставляет всю главную дорожку.
    fn with_neighbours_home(mut self, project: &Project, edit: MagneticMove<'_>) -> Self {
        let steps = match &mut self {
            Self::Steps(steps) => steps,
            Self::NewTrack(pending) => &mut pending.lift.companions,
            Self::Conflict { .. } | Self::Refused(_) => return self,
        };
        let planned: Vec<ClipId> = steps.iter().map(EditStep::clip).collect();
        let home = project.steps_back_home(edit.snapshot, edit.moving);
        steps.extend(
            home.into_iter()
                .filter(|step| !planned.contains(&step.clip())),
        );
        self
    }

    /// Клип уходит на новую дорожку, а документ говорит, где он встанет и кто поедет следом.
    fn lift(
        project: &Project,
        edit: MagneticMove<'_>,
        place: NewTrackPlace,
        modes: EditModes,
    ) -> Self {
        match project.plan_lift(edit, modes.magnet) {
            Ok(lift) => Self::NewTrack(PendingTrack { place, lift }),
            Err(ClipOpError::SpotTaken { by }) => Self::Conflict { by },
            Err(error) => Self::Refused(error),
        }
    }

    /// Обычный перенос группы: занятое место обходят по свободным дорожкам.
    fn shift(project: &Project, edit: MagneticMove<'_>, modes: EditModes) -> Self {
        let plan = project.plan_shift(edit.moving, edit.primary, edit.time_shift, edit.track_delta);
        match plan {
            ShiftPlan::Placed(placed) => Self::Steps(
                placed
                    .into_iter()
                    .map(|placement| EditStep::Move {
                        clip: placement.clip,
                        to_track: placement.track,
                        start: placement.start,
                    })
                    .collect(),
            ),
            ShiftPlan::Conflict { by } => Self::Conflict { by },
            ShiftPlan::Refused(error) => Self::Refused(error),
            ShiftPlan::NeedsTrack { above, .. } => {
                Self::lift(project, edit, NewTrackPlace::Above(above), modes)
            }
        }
    }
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
        MovePlan::lift(project, edit, place, modes).with_neighbours_home(project, edit)
    } else {
        let magnetic = if modes.magnet {
            project.plan_magnetic_move(edit)
        } else {
            RipplePlan::NotApplicable
        };
        match magnetic {
            RipplePlan::Applied(plan) => MovePlan::of_magnet(plan),
            // Главной дорожки правка не касается: работает обычный план группы.
            RipplePlan::NotApplicable => {
                MovePlan::shift(project, edit, modes).with_neighbours_home(project, edit)
            }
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
    let MovePlan::Steps(steps) = plan else {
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
    // Сетка и прилипание считаются по одному клипу, а у края стоит вся группа.
    let on_grid = drag.keep_after_start(super::frame_shift(project, anchor.start, requested_shift));
    if !modes.snapping {
        return (on_grid, None);
    }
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
    let reachable = drag.keep_after_start(snapped.shift) == snapped.shift;
    // Направляющая линия показывает, к чему именно притянулась правка.
    let guide = snapped
        .target
        .filter(|_| reachable)
        .map(|target| SnapGuide {
            // Время цели.
            at: target.at,
            // Вид цели: по нему выбирается цвет линии.
            kind: target.kind,
        });
    // Без цели клип встаёт на сетку кадров.
    (guide.map_or(on_grid, |_| snapped.shift), guide)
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
    // Что показать рядом с курсором: места клипов, помеху, новую дорожку или причину отказа.
    let (preview, conflict, pending, refusal, steps) = match plan {
        MovePlan::Steps(steps) => (moved_clips(&steps), None, None, None, Some(steps)),
        MovePlan::Conflict { by } => (Vec::new(), Some(by), None, None, None),
        MovePlan::Refused(error) => (Vec::new(), None, None, Some(error), None),
        MovePlan::NewTrack(pending) => (Vec::new(), None, Some(pending), None, None),
    };
    drag.set_preview(time_shift, track_delta, preview, conflict);
    drag.set_pending_track(pending);
    drag.set_refusal(refusal);
    let Some(steps) = steps else {
        return DragStep::Blocked;
    };
    // Стоящий на месте курсор не отправляет повторную команду.
    if !drag.should_send() {
        return DragStep::Idle;
    }
    drag.mark_sent();
    // Жест открыт, поэтому история получит одну запись на все шаги.
    DragStep::Commands(actions_for_steps(&steps))
}

fn moved_clips(steps: &[EditStep]) -> Vec<PlacedClip> {
    steps
        .iter()
        .filter_map(|step| match *step {
            EditStep::Move {
                clip,
                to_track,
                start,
            } => Some(PlacedClip {
                clip,
                track: to_track,
                start,
            }),
            EditStep::Trim { .. } => None,
        })
        .collect()
}
