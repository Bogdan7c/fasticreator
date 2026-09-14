//! Машина жеста таймлайна: что отправить документу и когда жест заканчивается.
//!
//! Модуль не рисует и не читает ввод: панель сообщает, что случилось (нажатие, движение,
//! отпускание), а решения принимаются здесь. Так правила жеста — одна запись Undo, отмена при
//! конфликте, перескок на свободную дорожку — проверяются тестами без окна.
//!
//! Транзакция принадлежит владельцу документа: жест лишь отправляет [`EditorAction`].
//! Пока жест открыт, все команды входят в него, поэтому живой предпросмотр не создаёт записей
//! истории, а подтверждение даёт ровно одну.

// Импортируем действия интерфейса: панель отправляет их владельцу документа.
use crate::editor::{EditorAction, EditorCommand};
// Импортируем причину отказа команды: её объясняют словами при отпускании.
use crate::model::project::ClipOpError;
// Импортируем план размещения и его итог: по нему строится предпросмотр.
use crate::model::project::{PlannedClip, ShiftPlan};
// Импортируем клип, документ и сам проект.
use crate::model::project::Project;
// Импортируем устойчивый идентификатор клипа: жест адресует клипы значениями.
use crate::model::ids::ClipId;
// Импортируем точное время: границы жеста считаются в тиках.
use crate::model::time::Time;
// Импортируем состояние таймлайна: жест живёт в нём.
use crate::state::UiState;
// Импортируем тип активного жеста.
use crate::state::drag::{DragKind, Marquee, TimelineDrag};
// Импортируем разбор нажатия по плашке.
use crate::ui::timeline::grab::ClipGrab;

// Что панель должна сделать после расчёта предпросмотра.
#[derive(Debug, Clone, PartialEq)]
pub enum DragStep {
    // Ничего не изменилось: команду отправлять не нужно.
    Idle,
    // Нужно отправить команды: документ меняется живым предпросмотром.
    Commands(Vec<EditorAction>),
    // Место занято: команда не отправляется, а плашка показывает конфликт.
    Blocked,
}

// Решение о завершении жеста.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragEnd {
    // Подтвердить: значение, до которого довели, остаётся.
    Commit,
    // Отменить: документ вернётся к состоянию до начала жеста.
    Cancel,
}

// Начинаем перемещение клипа: собираем стартовые значения выделения.
//
// Если клип, за который потянули, не выделен, выделение заменяется им одним: так ведёт себя
// любой редактор — тянут то, что под курсором. Возвращаем признак, что жест действительно начался.
pub fn begin_move(
    // Состояние интерфейса: выделение и активный жест.
    state: &mut UiState,
    // Документ: по нему берутся дорожка и начало клипа.
    project: &Project,
    // Клип, за который потянули.
    primary: ClipId,
    // Какую часть плашки взял пользователь.
    grab: ClipGrab,
    // Время под курсором в момент нажатия.
    pointer_time: Time,
) -> bool {
    // Повторное начало поверх открытого жеста не описывает ввод.
    if state.timeline.drag().is_some() {
        // Жест уже идёт: второй не начинается.
        return false;
    }
    // Клип под курсором обязан быть в документе.
    let Some(clip) = project.clip(primary) else {
        // Клипа нет: жест не начинается.
        return false;
    };
    // Разбираем часть плашки: за край тянут обрезку, за тело — перемещение.
    match grab {
        // Тело плашки тянет клип или группу клипов.
        ClipGrab::Body => {
            // Клип под курсором становится выделением, если его там ещё нет.
            if !state.is_clip_selected(primary) {
                // Одиночное выделение: тянут ровно то, что под курсором.
                state.select_clip(primary);
            }
            // Собираем стартовые положения всех выделенных клипов.
            let anchors = anchors_for(state, project);
            // Без положений жест бессмысленен: выделение указывает на исчезнувшие клипы.
            if anchors.is_empty() {
                // Ничего не тянем.
                return false;
            }
            // Открываем жест перемещения: стартовые значения не меняются до конца жеста.
            state
                .timeline
                .begin_drag(TimelineDrag::begin_move(pointer_time, primary, anchors));
            // Жест начался.
            true
        }
        // Край плашки обрезает один клип.
        ClipGrab::Edge(edge) => {
            // Положение клипа нужно жесту: дорожка и начало на момент нажатия.
            let anchor = anchor_of(project, primary).unwrap_or(PlannedClip {
                // Клип, у которого тянут край.
                clip: primary,
                // Номер дорожки в списке отображения.
                track_index: 0,
                // Начало клипа на момент нажатия.
                start: clip.start(),
            });
            // Положение края на момент нажатия: у левого края это начало, у правого — конец.
            let edge_time = match edge {
                // Левый край стоит в начале клипа.
                crate::model::project::ClipEdge::Start => clip.start(),
                // Правый край стоит в конце клипа.
                crate::model::project::ClipEdge::End => clip.end(),
            };
            // Обрезка тянет только тот клип, за который потянули: связанные группы — шаг 11.
            state.timeline.begin_drag(TimelineDrag::begin_trim(
                pointer_time,
                primary,
                anchor,
                edge,
                edge_time,
            ));
            // Жест начался.
            true
        }
    }
}

// Считаем предпросмотр жеста и решаем, что отправить документу.
pub fn advance(
    // Состояние интерфейса: активный жест.
    state: &mut UiState,
    // Документ: по нему проверяется место.
    project: &Project,
    // Время под курсором в текущем кадре.
    pointer_time: Time,
    // Номер дорожки, над которой стоит курсор.
    target_track_index: Option<usize>,
) -> DragStep {
    // Без активного жеста расчёт не нужен.
    let Some(drag) = state.timeline.drag_mut() else {
        // Отправлять нечего.
        return DragStep::Idle;
    };
    // Разбираем вид жеста: перемещение двигает группу, обрезка — один край.
    match drag.kind() {
        // Перемещение: сдвиг по дорожкам считается от опорного клипа.
        DragKind::Move => {
            // Сдвиг не даёт группе уехать левее начала проекта: клип двигается целиком.
            let time_shift = drag.clamped_move_shift(pointer_time);
            // Номер дорожки опорного клипа на момент нажатия.
            let primary_row = drag
                .anchors()
                .iter()
                .find(|anchor| anchor.clip == drag.primary())
                .map(|anchor| anchor.track_index);
            // Сдвиг по дорожкам: курсор мог уйти на другую строку или за пределы списка.
            let track_delta = match (primary_row, target_track_index) {
                // Сдвиг считается как разница номеров дорожек.
                (Some(primary_row), Some(target)) => {
                    i64::try_from(target).unwrap_or(0) - i64::try_from(primary_row).unwrap_or(0)
                }
                // Курсор вне дорожек: вертикальный сдвиг не меняется.
                _ => drag.track_delta(),
            };
            // Планируем положение группы: план ищет свободное место и перескок по дорожкам.
            let plan = project.plan_shift(drag.anchors(), time_shift, track_delta);
            // Разбираем итог плана.
            match plan {
                // Клипы встают на места: предпросмотр можно рисовать, а команды отправлять.
                ShiftPlan::Placed(placed) => {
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
                                clip: placement.clip,
                                to_track: placement.track,
                                start: placement.start,
                            })
                        })
                        .collect();
                    // Отдаём команды панели: жест открыт, поэтому история получит одну запись.
                    DragStep::Commands(commands)
                }
                // На главной дорожке место занято: команда не отправляется, плашка краснеет.
                ShiftPlan::Conflict { by } => {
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
                ShiftPlan::NeedsTrack { above, .. } => {
                    // Предпросмотр пуст: место для клипа появится при подтверждении.
                    drag.set_preview(time_shift, track_delta, Vec::new(), None);
                    // Запоминаем, что под клип нужна новая дорожка.
                    drag.set_pending_track(Some(above));
                    // В документ во время движения не пишем ничего: дорожка появится на отпускании.
                    DragStep::Blocked
                }
                // Правка не описывает монтаж: объясняем причину при отпускании.
                ShiftPlan::Refused(error) => {
                    // Предпросмотра нет: правка невозможна.
                    drag.set_preview(time_shift, track_delta, Vec::new(), None);
                    // Новая дорожка отказ не лечит: причина в самой правке.
                    drag.set_pending_track(None);
                    // Запоминаем причину отказа: её покажет служебная полоса.
                    drag.set_refusal(Some(error));
                    // Команд не будет.
                    DragStep::Blocked
                }
            }
        }
        // Обрезка: сдвиг по дорожкам не участвует, тянется один край.
        DragKind::Trim { edge } => {
            // Сдвиг края не ограничен началом проекта: край может уехать левее клипа,
            // а отрицательное время отклоняет сам план обрезки, называя причину.
            let time_shift = drag.shift(pointer_time);
            // Новое положение края: от положения на момент нажатия плюс сдвиг.
            let at = drag.trim_target(time_shift);
            // Спрашиваем план: место свободно, занято или правка невозможна.
            let plan = project.plan_trim(drag.primary(), edge, at);
            // Разбираем вердикт плана.
            match plan.refusal() {
                // Правка не описывает монтаж: команда не пойдёт, причина объяснится.
                Some(error) => {
                    // Предпросмотра нет.
                    drag.set_preview(time_shift, 0, Vec::new(), None);
                    // Запоминаем причину отказа.
                    drag.set_refusal(Some(error));
                    // Команд не будет.
                    DragStep::Blocked
                }
                // Правка возможна: проверяем, не занято ли место.
                None => match plan {
                    // Сосед мешает: обрезка наружу задела бы его.
                    crate::model::project::Placement::Blocked { by } => {
                        // Показываем конфликт красным.
                        drag.set_preview(time_shift, 0, Vec::new(), Some(by));
                        // Отказ объяснять нечего: конфликт виден.
                        drag.set_refusal(None);
                        // Команд не будет.
                        DragStep::Blocked
                    }
                    // Место свободно: край можно двигать.
                    _ => {
                        // Предпросмотр края считает панель по сдвигу.
                        drag.set_preview(time_shift, 0, Vec::new(), None);
                        // Сбрасываем прошлый отказ.
                        drag.set_refusal(None);
                        // Повторная команда с тем же сдвигом не нужна.
                        if !drag.should_send() {
                            // Ничего не изменилось.
                            return DragStep::Idle;
                        }
                        // Отмечаем сдвиг отправленным.
                        drag.mark_sent();
                        // Отправляем обрезку: одна команда на кадр движения.
                        DragStep::Commands(vec![EditorAction::Command(EditorCommand::TrimClip {
                            clip: drag.primary(),
                            edge,
                            at,
                        })])
                    }
                },
            }
        }
    }
}

// Завершаем жест и отдаём действия владельцу документа.
//
// Отмена нужна, когда правка невозможна: конфликт размещения или отказ модели. Тогда документ
// возвращается к состоянию до жеста, а служебная полоса объясняет причину словами.
pub fn finish(
    // Состояние интерфейса: активный жест.
    state: &mut UiState,
    // Решение о завершении жеста.
    end: DragEnd,
) -> FinishedDrag {
    // Забираем жест у состояния: дальше он не нужен.
    let Some(drag) = state.timeline.end_drag() else {
        // Жеста не было: действий нет.
        return FinishedDrag::default();
    };
    // Режим добавления кнопок мыши не участвует: он снят в момент нажатия.
    match end {
        // Подтверждение: значение, до которого довели, остаётся.
        DragEnd::Commit => {
            // Собираем действия: создание дорожки идёт до подтверждения жеста.
            let mut actions = Vec::new();
            // Места на главной дорожке не нашлось: дорожка создаётся именно сейчас.
            if let Some(above) = drag.pending_track() {
                // Создание дорожки и переезд — одна команда, поэтому и запись истории одна.
                actions.push(EditorAction::Command(EditorCommand::MoveClipToNewTrack {
                    // Переезжает клип, за который потянули.
                    clip: drag.primary(),
                    // Начало считается от стартового положения и сдвига жеста.
                    start: shift_start(&drag, drag.time_shift()),
                    // Новая дорожка встанет над дорожкой, где клипы столкнулись.
                    above,
                }));
            }
            // Подтверждение заканчивает транзакцию: запись истории получает сделанное.
            actions.push(EditorAction::CommitGesture);
            // Возвращаем действия и снимаем прошлый отказ: правка прошла.
            FinishedDrag {
                // Действия жеста по порядку.
                actions,
                // Объяснять нечего.
                refusal: None,
                // Клип остаётся выделенным.
                keep_selection: true,
            }
        }
        // Отмена возвращает документ к состоянию до жеста.
        DragEnd::Cancel => FinishedDrag {
            // Единственное действие — отмена жеста.
            actions: vec![EditorAction::CancelGesture],
            // Причина отказа объясняет пользователю, почему правка не прошла.
            refusal: drag.refusal(),
            // Выделение сохраняется: пользователь ни при чём.
            keep_selection: true,
        },
    }
}

// Итог завершённого жеста: что отправить и что сказать пользователю.
#[derive(Debug, Clone, PartialEq)]
pub struct FinishedDrag {
    // Действия для владельца документа.
    pub actions: Vec<EditorAction>,
    // Причина отказа модели, если жест отменён из-за неё.
    pub refusal: Option<ClipOpError>,
    // Оставить ли выделение: отмена жеста его не трогает.
    pub keep_selection: bool,
}

// Реализация спокойного итога: жеста не было, объяснять нечего.
impl Default for FinishedDrag {
    // Возвращаем пустой итог.
    fn default() -> Self {
        // Ни действий, ни причины отказа, ни изменения выделения.
        Self {
            // Действий нет.
            actions: Vec::new(),
            // Объяснять нечего.
            refusal: None,
            // Выделение не трогаем.
            keep_selection: true,
        }
    }
}

// Проверяем внешние причины закончить жест: отпускание кнопки и потеря фокуса окна.
//
// Панель может не получить своего события: кнопку отпустили за пределами окна, или окно
// потеряло фокус. В обоих случаях жест таймлайна обязан закончиться — иначе следующий кадр
// отправил бы команды в уже закрытую транзакцию, и каждая стала бы отдельной записью истории.
//
// Случай «владелец документа закрыл жест сам» разбирается раньше, в начале кадра панели:
// там видно, что панель уже не владеет транзакцией, и свои стартовые значения нужно забыть.
pub fn guard(
    // Состояние интерфейса: активный жест и рамка.
    state: &mut UiState,
    // Опущена ли сейчас кнопка мыши.
    pointer_down: bool,
    // Есть ли у окна клавиатурный фокус.
    window_focused: bool,
) -> Vec<EditorAction> {
    // Рамка выделения заканчивается тем же событием отпускания.
    if !pointer_down {
        // Рамка ничего не подтверждает: выделение уже применено по кадру.
        state.timeline.end_marquee();
    }
    // Без активного жеста заканчивать нечего.
    if state.timeline.drag().is_none() {
        // Действий нет.
        return Vec::new();
    }
    // Разбираем внешние причины закончить жест.
    if !pointer_down || !window_focused {
        // Отпущенная кнопка и потерянный фокус подтверждают значение, до которого довели.
        let finished = finish(state, DragEnd::Commit);
        // Отдаём действия панели.
        return finished.actions;
    }
    // Жест продолжается: закрывать нечего.
    Vec::new()
}

// Собираем стартовые положения выделенных клипов в порядке выделения.
pub fn anchors_for(
    // Состояние интерфейса: выделение.
    state: &UiState,
    // Документ: по нему берутся дорожки клипов.
    project: &Project,
) -> Vec<PlannedClip> {
    // Перебираем выделенные клипы в порядке выделения.
    state
        .selection()
        .clips()
        .iter()
        // Клип, которого уже нет в документе, в жест не попадает.
        .filter_map(|clip| anchor_of(project, *clip))
        .collect()
}

// Собираем положение одного клипа на момент начала жеста.
fn anchor_of(
    // Документ: по нему ищется дорожка клипа.
    project: &Project,
    // Клип, положение которого нужно.
    clip: ClipId,
) -> Option<PlannedClip> {
    // Клип обязан существовать.
    let existing = project.clip(clip)?;
    // Номер дорожки клипа в списке отображения задаёт вертикальный сдвиг группы.
    let track_index = project
        .tracks()
        .iter()
        .position(|track| track.clip(clip).is_some())?;
    // Возвращаем положение клипа.
    Some(PlannedClip {
        // Клип, который переезжает.
        clip,
        // Номер дорожки в списке отображения.
        track_index,
        // Начало клипа на момент нажатия.
        start: existing.start(),
    })
}

// Считаем начало клипа для команды создания дорожки.
fn shift_start(
    // Активный жест: в нём лежат стартовые значения.
    drag: &TimelineDrag,
    // Сдвиг группы по времени.
    time_shift: Time,
) -> Time {
    // Берём начало опорного клипа: у одиночного жеста он единственный участник.
    let base = drag
        .anchors()
        .iter()
        .find(|anchor| anchor.clip == drag.primary())
        .map(|anchor| anchor.start)
        // Без опорного клипа сдвиг считается от начала проекта.
        .unwrap_or(Time::ZERO);
    // Новое начало считается в тиках с насыщением.
    Time::from_ticks(base.ticks().saturating_add(time_shift.ticks()))
}

// Применяем рамку выделения к клипам, которых она коснулась.
pub fn apply_marquee(
    // Состояние интерфейса: выделение и рамка.
    state: &mut UiState,
    // Клипы, которых коснулась рамка, в порядке дорожек и времени.
    hits: &[ClipId],
) {
    // Берём границы рамки у состояния: пока кнопка нажата, рамка живёт между кадрами.
    // Забирать её здесь нельзя: следующий кадр продолжил бы рисовать с пустого места.
    let Some((bounds, additive)) = state
        .timeline
        .marquee()
        .map(|marquee| (marquee.bounds(), marquee.additive()))
    else {
        // Рамки нет: применять нечего.
        return;
    };
    // Вырожденная рамка не меняет выделение: пока она меньше точки, выделять нечего.
    if !bounds.is_meaningful(MIN_MARQUEE_PX) {
        // Первый кадр растягивания: рамка ещё в точке, и выделение остаётся прежним.
        return;
    }
    // Рамка заменяет выделение или дополняет его: режим снят в момент нажатия.
    state.set_selection(hits, additive);
}

// Минимальный размер рамки, который считается настоящим выделением, а не кликом.
pub const MIN_MARQUEE_PX: f32 = 3.0;

// Начинаем рамку выделения в точке нажатия.
pub fn begin_marquee(
    // Состояние интерфейса: рамка живёт в таймлайне.
    state: &mut UiState,
    // Координата нажатия по горизонтали.
    x: f32,
    // Координата нажатия по вертикали.
    y: f32,
    // Добавляет ли рамка клипы к текущему выделению.
    additive: bool,
) {
    // Запоминаем точку нажатия: первый угол рамки не меняется до конца.
    state.timeline.begin_marquee(Marquee::begin(x, y, additive));
}

// Тесты машины жеста: одна запись истории, конфликт и отказ по причине модели.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля жеста.
    use super::*;
    // Импортируем устойчивый идентификатор дорожки: тестовый документ адресует дорожки значениями.
    use crate::model::ids::TrackId;
    // Импортируем описание клипа и скорость: тестовый документ собирается настоящими командами.
    use crate::model::media::MediaKind;
    use crate::model::project::{ClipSpec, Speed, TrackKind};
    use crate::model::settings::ProjectSettings;
    use crate::model::time::TimeRange;

    // Считаем время в секундах тем же способом, что и документ.
    fn secs(value: f64) -> Time {
        // Ошибка перевода означает ошибку теста.
        Time::try_from_secs_f64(value).expect("секунды теста заданы верно")
    }

    // Документ с двумя видеодорожками и одним клипом на главной.
    fn project_with_two_video_tracks() -> (Project, TrackId, TrackId, ClipId) {
        // Документ с настройками по умолчанию.
        let mut project = Project::new(ProjectSettings::default());
        // Верхняя дорожка будет оверлеем.
        let overlay = project.add_track(TrackKind::Video, "V1");
        // Нижняя дорожка — главная: на ней клипы не накладываются.
        let main = project.add_track(TrackKind::Video, "V2");
        // Источник длится столько, сколько занимает клип.
        let source = project
            .add_media_source("Shot", MediaKind::Video, secs(5.0))
            .expect("источник теста добавляется");
        // Описание клипа: материал берётся с начала источника.
        let spec = ClipSpec::media(
            "Shot",
            source,
            TimeRange::new(secs(0.0), secs(2.0)).expect("интервал клипа верен"),
            Time::ZERO,
            Speed::NORMAL,
        );
        // Клип встаёт на главную дорожку.
        let clip = project.add_clip(main, spec).expect("клип добавляется");
        // Возвращаем документ вместе с дорожками и клипом.
        (project, overlay, main, clip)
    }

    // Проверяем, что перетаскивание на занятое место главной дорожки находит свободную.
    #[test]
    fn overlap_on_the_main_track_moves_the_clip_to_a_free_track() {
        // Документ с двумя видеодорожками.
        let (mut project, overlay, main, clip) = project_with_two_video_tracks();
        // Второй клип занимает то же время на главной дорожке.
        let source = project
            .add_media_source("Second", MediaKind::Video, secs(5.0))
            .expect("источник теста добавляется");
        // Описание второго клипа совпадает по времени с первым.
        let spec = ClipSpec::media(
            "Second",
            source,
            TimeRange::new(secs(0.0), secs(2.0)).expect("интервал клипа верен"),
            Time::ZERO,
            Speed::NORMAL,
        );
        // Второй клип встаёт на главную дорожку поверх первого по времени.
        let blocker = project.add_clip(main, spec).expect("клип добавляется");
        // Переезд первого клипа на занятое место главной дорожки.
        let plan = project.plan_shift(
            &[PlannedClip {
                // Переезжает первый клип.
                clip,
                // Он лежит на главной дорожке: вторая по счёту.
                track_index: 1,
                // Новое время совпадает с занятым местом.
                start: secs(0.5),
            }],
            // Сдвиг времени внутри плана не нужен: он уже учтён в начале.
            Time::ZERO,
            // Пользователь ведёт клип по той же дорожке.
            0,
        );
        // Место занято, но выше есть свободная дорожка: клип перескакивает на неё.
        let placed = match plan {
            // Разбираем готовые места.
            ShiftPlan::Placed(placed) => placed,
            // Другой итог означает, что перескок не работает.
            other => panic!("ожидался перескок на свободную дорожку, получено {other:?}"),
        };
        // Клип встаёт на верхнюю дорожку — оверлей.
        assert_eq!(placed.len(), 1);
        assert_eq!(placed[0].track, overlay);
        assert_eq!(placed[0].start, secs(0.5));
        // Мешающий клип остался на месте: документ его не сдвигал.
        assert!(project.clip(blocker).is_some());
    }

    // Проверяем, что на оверлейной дорожке наложение разрешено.
    #[test]
    fn overlap_is_allowed_on_overlay_tracks() {
        // Документ с двумя видеодорожками.
        let (mut project, overlay, _main, clip) = project_with_two_video_tracks();
        // Второй клип занимает то же время на верхней дорожке.
        let source = project
            .add_media_source("Second", MediaKind::Video, secs(5.0))
            .expect("источник теста добавляется");
        // Описание второго клипа совпадает по времени с первым.
        let spec = ClipSpec::media(
            "Second",
            source,
            TimeRange::new(secs(0.0), secs(2.0)).expect("интервал клипа верен"),
            Time::ZERO,
            Speed::NORMAL,
        );
        // Второй клип встаёт на верхнюю дорожку — оверлей.
        project.add_clip(overlay, spec).expect("клип добавляется");
        // Переезд первого клипа на оверлей поверх соседа.
        let plan = project.plan_shift(
            &[PlannedClip {
                // Переезжает первый клип.
                clip,
                // Он лежит на главной дорожке.
                track_index: 1,
                // Время совпадает с занятым местом.
                start: secs(0.5),
            }],
            // Сдвиг времени уже учтён.
            Time::ZERO,
            // Пользователь ведёт клип на дорожку выше.
            -1,
        );
        // Наложение на оверлее — не конфликт: клипы слоями лежат друг на друге.
        let placed = match plan {
            // Разбираем готовые места.
            ShiftPlan::Placed(placed) => placed,
            // Другой итог означает, что наложение запретили зря.
            other => panic!("ожидалось наложение на оверлее, получено {other:?}"),
        };
        assert_eq!(placed[0].track, overlay);
    }

    // Проверяем, что обрезка наружу в соседа блокируется, а внутрь — проходит.
    #[test]
    fn trim_into_a_neighbour_is_blocked() {
        // Документ с двумя видеодорожками.
        let (mut project, _overlay, main, clip) = project_with_two_video_tracks();
        // Второй клип стоит вплотную справа от первого.
        let source = project
            .add_media_source("Second", MediaKind::Video, secs(5.0))
            .expect("источник теста добавляется");
        // Описание второго клипа: сразу после первого.
        let spec = ClipSpec::media(
            "Second",
            source,
            TimeRange::new(secs(2.0), secs(4.0)).expect("интервал клипа верен"),
            Time::ZERO,
            Speed::NORMAL,
        );
        // Второй клип встаёт на главную дорожку.
        project.add_clip(main, spec).expect("клип добавляется");
        // Растянуть правый край первого клипа в соседа нельзя.
        let blocked = project.plan_trim(clip, crate::model::project::ClipEdge::End, secs(3.0));
        assert!(matches!(
            blocked,
            crate::model::project::Placement::Blocked { .. }
        ));
        // Сжатие внутрь места не требует.
        let free = project.plan_trim(clip, crate::model::project::ClipEdge::End, secs(1.0));
        assert!(free.is_free());
    }

    // Проверяем, что новый переход края за пределы материала даёт отказ модели.
    #[test]
    fn trim_past_the_source_is_refused() {
        // Документ с двумя видеодорожками: источник клипа длится пять секунд.
        let (project, _overlay, _main, clip) = project_with_two_video_tracks();
        // Правый край первого клипа тянется за конец материала: шесть секунд больше пяти.
        let refused = project.plan_trim(clip, crate::model::project::ClipEdge::End, secs(6.0));
        // Модель отказывает той же причиной, что и команда.
        assert_eq!(
            refused.refusal(),
            Some(ClipOpError::SourceRangeExceedsMedia)
        );
        // Внутри материала край двигается свободно: четыре секунды меньше пяти.
        assert!(
            project
                .plan_trim(clip, crate::model::project::ClipEdge::End, secs(4.0))
                .is_free()
        );
    }
}
