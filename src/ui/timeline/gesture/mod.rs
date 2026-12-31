//! Машина жеста таймлайна: что отправить документу и когда жест заканчивается.
//!
//! Модуль не рисует и не читает ввод: панель сообщает, что случилось (нажатие, движение,
//! отпускание), а решения принимаются здесь. Так правила жеста — одна запись Undo, отмена при
//! конфликте, перескок на свободную дорожку, прилипание и магнит — проверяются тестами без окна.
//!
//! Транзакция принадлежит владельцу документа: жест лишь отправляет [`EditorAction`].
//! Пока жест открыт, все команды входят в него, поэтому живой предпросмотр не создаёт записей
//! истории, а подтверждение даёт ровно одну.
//!
//! Расчёт каждого вида правки живёт в своём подмодуле: перемещение ([`move_step`]) и обрезка
//! ([`trim_step`]). Здесь остаётся общее: границы жеста, его завершение, группы выделения
//! и перевод шагов плана в команды документа.

use crate::ui::timeline::rows::RowUnderPointer;
// Импортируем действия интерфейса: панель отправляет их владельцу документа.
use crate::editor::{EditorAction, EditorCommand};
// Импортируем причину отказа команды: её объясняют словами при отпускании.
use crate::model::project::{ClipOpError, LinkPolicy, OccupiedSpot, PlacedClip, TakenSpot};
// Импортируем шаги плана правки: ими описывается магнит и связь клипов.
use crate::model::project::EditStep;
// Импортируем клип, документ и сам проект.
use crate::model::project::Project;
// Импортируем устойчивый идентификатор клипа: жест адресует клипы значениями.
use crate::model::ids::ClipId;
// Импортируем точное время: границы жеста считаются в тиках.
use crate::model::time::Time;
// Импортируем состояние таймлайна: жест живёт в нём.
use crate::state::UiState;
// Импортируем тип активного жеста и рамку выделения.
use crate::state::drag::{Marquee, TimelineDrag};
// Импортируем вид цели прилипания: направляющая линия живёт в состоянии таймлайна.
use crate::state::timeline::SnapGuide;
// Импортируем разбор нажатия по плашке.
use crate::ui::timeline::grab::ClipGrab;

// Подмодуль перемещения клипов: план размещения, прилипание и магнит.
mod fine_step;
mod move_step;
// Подмодуль обрезки края: геометрия края, прилипание и связанная пара.
mod trim_step;

pub use fine_step::{begin_fine_trim, moving_edges};
// Подмодуль тестов машины жеста: собирается только для cargo test.
#[cfg(test)]
mod tests;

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
    /// Клип отпустили там, где встать нельзя: документ уже показан таким, каким был до жеста.
    NothingToKeep,
}

// Режимы монтажа, которые влияют на расчёт предпросмотра.
//
// Панель собирает их из состояния таймлайна и текущего ввода: прилипание и магнит пользователь
// включает кнопками, а временное отключение прилипания приходит модификатором клавиатуры.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EditModes {
    // Действует ли прилипание в этом кадре (кнопка включена и модификатор не снял его).
    pub snapping: bool,
    // Действует ли магнит главной дорожки.
    pub magnet: bool,
    // Действует ли связь клипов: выделение, обрезка и удаление идут вместе с парой.
    pub linked: bool,
    // Порог прилипания в экранных точках: он про руку, а не про время.
    pub snap_threshold_px: f32,
    /// Что делать, когда клип ведут на занятое место.
    pub occupied: OccupiedSpot,
    /// Насколько можно заехать на соседа, чтобы клип просто встал к нему вплотную, в точках экрана.
    pub press_px: f32,
}

// Реализация спокойных режимов: прилипание и магнит выключены, порог нулевой.
impl Default for EditModes {
    // Возвращаем режимы без прилипания: так жест ведёт себя ровно как на шаге 10.
    fn default() -> Self {
        // Порог нулевой, потому что прилипание выключено.
        Self {
            // Прилипание выключено.
            snapping: false,
            // Магнит выключен.
            magnet: false,
            // Связь клипов выключена.
            linked: false,
            // Порог прилипания не участвует.
            snap_threshold_px: 0.0,
            occupied: OccupiedSpot::GoesAside,
            press_px: 0.0,
        }
    }
}

// Начинаем перемещение клипа: собираем стартовые значения выделения.
//
// Если клип, за который потянули, не выделен, выделение заменяется им одним: так ведёт себя
// любой редактор — тянут то, что под курсором. При включённой связи выделение расширяется
// всей связанной группой: пара видео и звука едет вместе, сохраняя взаимные смещения.
// Возвращаем признак, что жест действительно начался.
pub fn begin_move(
    // Состояние интерфейса: выделение и активный жест.
    state: &mut UiState,
    // Видимое окно времени: из него берётся масштаб, замороженный на время жеста.
    view: crate::timeline::view::TimelineView,
    // Документ: по нему берутся дорожка и начало клипа.
    project: &Project,
    // Клип, за который потянули.
    primary: ClipId,
    // Какую часть плашки взял пользователь.
    grab: ClipGrab,
    // Время под курсором в момент нажатия.
    pointer_time: Time,
    // Режимы монтажа кадра: связь клипов решает состав переезжающей группы.
    modes: EditModes,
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
            // Набор жеста собирается из текущего выделения: связь добавляет к нему партнёров
            // каждого выделенного клипа. Проверка идёт по выделению, а не по одному клипу под
            // курсором: иначе пара разошлась бы, если связь включили уже после выделения.
            let group = move_group(state, project, primary, modes.linked);
            // Набор жеста и выделение не должны расходиться: панель рисует выделение.
            state.set_selection(&group, false);
            // Собираем стартовые положения всех выделенных клипов.
            let anchors = anchors_for(state, project);
            // Без положений жест бессмысленен: выделение указывает на исчезнувшие клипы.
            if anchors.is_empty() {
                // Ничего не тянем.
                return false;
            }
            // Положения клипов снимаются на момент нажатия: магнит везёт хвост по снимку,
            // иначе сдвиг накапливался бы кадр за кадром вместе с живым предпросмотром.
            let snapshot = project.clip_snapshot();
            // Открываем жест перемещения: стартовые значения не меняются до конца жеста.
            // Масштаб вида замораживается тем же вызовом: перетаскивание меняет длительность
            // проекта, и без заморозки вид пересчитывался бы прямо во время правки.
            state.timeline.begin_drag(
                TimelineDrag::begin_move(pointer_time, primary, anchors, snapshot),
                view.pixels_per_second(),
            );
            // Жест начался.
            true
        }
        // Край плашки обрезает один клип.
        ClipGrab::Edge(edge) => {
            // Положение клипа нужно жесту: дорожка и начало на момент нажатия.
            let anchor =
                anchor_of(project, primary).unwrap_or(crate::model::project::PlannedClip {
                    // Клип, у которого тянут край.
                    clip: primary,
                    // Номер дорожки в списке отображения.
                    track_index: 0,
                    // Начало клипа на момент нажатия.
                    start: clip.start(),
                    duration: clip.duration(),
                });
            // Положение края на момент нажатия: у левого края это начало, у правого — конец.
            let edge_time = match edge {
                // Левый край стоит в начале клипа.
                crate::model::project::ClipEdge::Start => clip.start(),
                // Правый край стоит в конце клипа.
                crate::model::project::ClipEdge::End => clip.end(),
            };
            // Положения клипов снимаются на момент нажатия: магнит везёт хвост по снимку.
            let snapshot = project.clip_snapshot();
            // Открываем жест обрезки: связанная пара обрезается целиком на шаге плана.
            // Масштаб вида замораживается тем же вызовом: обрезка тоже меняет длительность.
            state.timeline.begin_drag(
                TimelineDrag::begin_trim(pointer_time, primary, anchor, edge, edge_time, snapshot),
                view.pixels_per_second(),
            );
            // Жест начался.
            true
        }
    }
}

// Собираем набор клипов жеста перемещения.
//
// В набор входят все выделенные клипы, а при включённой связи — ещё и связанные партнёры
// каждого из них. Клип, за который потянули, стоит последним: он и есть главный клип жеста,
// поэтому инспектор и последующие правки работают именно с ним.
fn move_group(
    // Состояние интерфейса: текущее выделение.
    state: &UiState,
    // Документ: по нему ищутся участники связи.
    project: &Project,
    // Клип, за который потянули.
    primary: ClipId,
    // Действует ли связь клипов.
    linked: bool,
) -> Vec<ClipId> {
    // Основой служит выделение, если клип под курсором в нём уже есть: тогда жест ведёт группу.
    // Иначе тянется ровно клип под курсором: так ведёт себя любой редактор, а чужие выделенные
    // клипы не должны уехать вместе с ним.
    let mut group: Vec<ClipId> = if state.is_clip_selected(primary) {
        // Клип уже выделен: жест ведёт всё выделение.
        state.selection().clips().to_vec()
    } else {
        // Клип не выделен: жест ведёт только его, прежнее выделение заменяется.
        vec![primary]
    };
    // Связь добавляет партнёров каждого участника основы жеста.
    if linked {
        // Основу перебираем снимком: набор растёт в том же цикле.
        let seeds = group.clone();
        // Перебираем участников основы жеста.
        for clip in &seeds {
            // Перебираем связанных партнёров этого клипа.
            for partner in project.linked_partners(*clip) {
                // Повтор в наборе ничего не добавляет.
                if !group.contains(&partner) {
                    // Запоминаем участника связи.
                    group.push(partner);
                }
            }
        }
    }
    // Группа едет вместе со всем, что внутри.
    let mut group = project.with_members(&group);
    // Клип под курсором обязан попасть в жест, даже если его не было в выделении.
    if !group.contains(&primary) {
        // Добавляем клип под курсором.
        group.push(primary);
    }
    // Клип под курсором становится главным: он идёт последним в наборе.
    group.retain(|clip| *clip != primary);
    group.push(primary);
    // Отдаём готовый набор жеста.
    group
}

// Расширяем выделение связанной группой клипа.
//
// Связь — это явная метка группы, а не соседство на таймлайне: выделяются только те клипы,
// которые действительно связаны с этим, и только когда переключатель связи включён.
pub fn select_with_links(
    // Состояние интерфейса: выделение меняется здесь.
    state: &mut UiState,
    // Документ: по нему ищутся участники связи.
    project: &Project,
    // Клип, за который взялся пользователь.
    clip: ClipId,
    // Действует ли связь клипов.
    linked: bool,
) {
    // Без связи выделяется ровно один клип.
    if !linked {
        // Одиночное выделение: тянут то, что под курсором.
        state.select_clip(clip);
        // Возвращаемся: расширять нечем.
        return;
    }
    // Собираем выделение группы: участники связи и сам клип последним.
    //
    // Порядок важен: последний выделенный клип становится главным, а главным должен остаться
    // тот, за который взялся пользователь, — иначе инспектор показал бы чужой клип.
    let mut clips = project.linked_partners(clip);
    // Сам клип встаёт в конец набора.
    clips.push(clip);
    // Ставим выделение целиком, без добавления к прежнему.
    state.set_selection(&clips, false);
}

/// Взялись за сам клип: за его линию или меню. Невыделенный выделяется, а у выделенных всё остаётся, но последним выбраны снова
/// они, а не ключ или карточка.
pub fn hold_clip(state: &mut UiState, project: &Project, clip: ClipId, linked: bool) {
    if state.is_clip_selected(clip) {
        state.return_to_clips();
    } else {
        select_with_links(state, project, clip, linked);
    }
}

/// Что щелчок делает с прежним выделением.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipChoice {
    /// Выделен только этот клип.
    Only,
    /// Клип добавляется к выделенным, а выделенный уходит из них.
    Toggle,
}

/// Выделяет клип щелчком — на дорожке или на картинке. При включённой связи он идёт вместе с парой.
pub fn choose_clip(
    state: &mut UiState,
    project: &Project,
    clip: ClipId,
    linked: bool,
    choice: ClipChoice,
) {
    if choice == ClipChoice::Only {
        return select_with_links(state, project, clip, linked);
    }
    if !linked || !project.has_link(clip) {
        return state.toggle_clip_selection(clip);
    }
    let mut clips = project.linked_partners(clip);
    // Клип под курсором встаёт последним: он становится главным.
    clips.push(clip);
    if state.is_clip_selected(clip) {
        state.deselect_clips(&clips);
    } else {
        state.set_selection(&clips, true);
    }
}

// Считаем предпросмотр жеста и решаем, что отправить документу.
pub fn advance(
    // Состояние интерфейса: активный жест.
    state: &mut UiState,
    // Документ: по нему проверяется место.
    project: &Project,
    // Видимое окно времени: через него экранный порог прилипания переводится во время.
    view: crate::timeline::view::TimelineView,
    // Время под курсором в текущем кадре.
    pointer_time: Time,
    // Номер дорожки, над которой стоит курсор.
    row: RowUnderPointer,
    // Режимы монтажа: прилипание и магнит.
    modes: EditModes,
) -> DragStep {
    // Без активного жеста расчёт не нужен.
    let Some(kind) = state.timeline.drag().map(|drag| drag.kind().clone()) else {
        // Отправлять нечего.
        return DragStep::Idle;
    };
    // Разбираем вид жеста: перемещение двигает группу, обрезка — один край.
    match kind {
        // Перемещение: сдвиг по дорожкам считается от опорного клипа.
        crate::state::drag::DragKind::Move => {
            move_step::advance(state, project, view, pointer_time, row, modes)
        }
        // Обрезка: сдвиг по дорожкам не участвует, тянется один край.
        crate::state::drag::DragKind::Trim { edge } => {
            trim_step::advance(state, project, view, pointer_time, edge, modes)
        }
        crate::state::drag::DragKind::Fine(_) => {
            fine_step::advance(state, project, view, pointer_time, modes)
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
    // Жест закрыт: направляющая линия прилипания больше не нужна.
    state.timeline.clear_snap_guide();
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
            if let Some(pending) = drag.pending_track() {
                // Переезд на новые дорожки и всё, что сдвигается следом.
                let rows = pending.rows.iter().cloned();
                let companions = pending.companions.iter().copied();
                let links = LinkPolicy::of(state.timeline.linked_tracks);
                let leaving = pending.rows.iter().flat_map(|row| &row.clips);
                let mut keep: Vec<ClipId> = leaving.map(|(clip, _)| *clip).collect();
                keep.extend(moved_clips(&pending.companions).iter().map(|it| it.clip));
                let cleared = clearing(pending.spots.iter().copied(), &keep, links);
                actions.extend(one_action(
                    cleared
                        .chain(rows.map(EditorCommand::MoveToNewTrack))
                        .chain(companions.map(command_for_step))
                        .collect(),
                ));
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
        // Клип остаётся на прежнем месте, а посторонние правки, сделанные за это время, живут.
        DragEnd::NothingToKeep => FinishedDrag {
            actions: vec![EditorAction::CommitGesture],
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
    // Состояние интерфейса: активный жест, рамка и перетаскивание маркера.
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
        // Перетаскивание маркера тоже заканчивается отпусканием кнопки.
        state.marker.end_drag();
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
) -> Vec<crate::model::project::PlannedClip> {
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
pub fn anchor_of(
    // Документ: по нему ищется дорожка клипа.
    project: &Project,
    // Клип, положение которого нужно.
    clip: ClipId,
) -> Option<crate::model::project::PlannedClip> {
    // Клип обязан существовать.
    let existing = project.clip(clip)?;
    // Номер дорожки клипа в списке отображения задаёт вертикальный сдвиг группы.
    let track_index = project
        .tracks()
        .iter()
        .position(|track| track.clip(clip).is_some())?;
    // Возвращаем положение клипа.
    Some(crate::model::project::PlannedClip {
        // Клип, который переезжает.
        clip,
        // Номер дорожки в списке отображения.
        track_index,
        // Начало клипа на момент нажатия.
        start: existing.start(),
        duration: existing.duration(),
    })
}

/// Сдвиг, с которым место `from` попадает на границу кадра.
///
/// Меньше половины кадра — это ещё не движение: клип, стоящий мимо сетки, от одного нажатия
/// не дёргается.
fn frame_shift(project: &Project, from: Time, shift: Time) -> Time {
    let rate = project.settings().frame_rate();
    if shift.ticks().saturating_abs().saturating_mul(2) < rate.frame_duration().ticks() {
        return Time::ZERO;
    }
    let wanted = Time::from_ticks(from.ticks().saturating_add(shift.ticks()));
    if wanted.is_negative() {
        // Начало монтажа ограничивает план правки: он же назовёт причину.
        return shift;
    }
    let at = rate.nearest_frame_start(wanted);
    Time::from_ticks(at.ticks().saturating_sub(from.ticks()))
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

/// Переводит шаги плана в действие документа.
///
/// Шаги идут одной командой: отказ любого отменяет все, и половина пары не уезжает одна.
pub fn actions_for_steps(steps: &[EditStep]) -> Vec<EditorAction> {
    one_action(steps.iter().copied().map(command_for_step).collect())
}

fn one_action(mut commands: Vec<EditorCommand>) -> Vec<EditorAction> {
    let command = match commands.len() {
        0 => return Vec::new(),
        1 => commands.remove(0),
        _ => EditorCommand::Group(commands),
    };
    vec![EditorAction::Preview(command)]
}

/// Сначала места расчищают, потом клипы переезжают: всё одной правкой.
fn replacing(steps: &[EditStep], spots: Vec<TakenSpot>, links: LinkPolicy) -> Vec<EditorCommand> {
    let keep: Vec<ClipId> = moved_clips(steps).iter().map(|it| it.clip).collect();
    clearing(spots.into_iter(), &keep, links)
        .chain(steps.iter().copied().map(command_for_step))
        .collect()
}

fn clearing(
    spots: impl Iterator<Item = TakenSpot>,
    keep: &[ClipId],
    links: LinkPolicy,
) -> impl Iterator<Item = EditorCommand> {
    spots.map(move |spot| EditorCommand::ClearSpot {
        spot,
        keep: keep.to_vec(),
        links,
    })
}

/// Куда встают клипы, если выполнить шаги.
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

// Переводим один шаг плана в команду документа.
//
// Перевод один для всех потребителей: и жест, и группа команд удаления пользуются им же,
// поэтому план и команда не могут разойтись.
pub fn command_for_step(
    // Шаг плана правки.
    step: EditStep,
) -> EditorCommand {
    // Разбираем шаг плана.
    match step {
        // Клип переезжает: дорожка и время названы планом.
        EditStep::Move {
            clip,
            to_track,
            start,
        } => EditorCommand::MoveClip {
            // Клип, который переезжает.
            clip,
            // Дорожка, на которую он встаёт.
            to_track,
            // Новое начало клипа на таймлайне.
            start,
        },
        // Край клипа обрезается.
        EditStep::Trim { clip, edge, at } => EditorCommand::TrimClip {
            // Клип, у которого двигают край.
            clip,
            // Какой край обрезают.
            edge,
            // Новая позиция края на таймлайне.
            at,
        },
    }
}

/// Выделяет клипы, которых рамка касается сейчас, вместе с их парами.
pub fn apply_marquee(state: &mut UiState, project: &Project, hits: &[ClipId], links: LinkPolicy) {
    // Забирать рамку у состояния нельзя: следующий кадр продолжит её рисовать.
    let Some(marquee) = state.timeline.marquee() else {
        return;
    };
    // Первый кадр растягивания: рамка ещё в точке, и выделение остаётся прежним.
    if !marquee.bounds().is_meaningful(MIN_MARQUEE_PX) {
        return;
    }
    // Рамка по одной дорожке не разрывает пару: звук выделяется вместе с картинкой.
    let touched = project.with_partners(hits, links);
    let selection = marquee.selection_with(&touched);
    state.set_selection(&selection, false);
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
    let kept = if additive {
        state.selection().clips().to_vec()
    } else {
        Vec::new()
    };
    state.timeline.begin_marquee(Marquee::begin(x, y, kept));
}

// Запоминаем направляющую линию прилипания в состоянии таймлайна.
//
// Линия живёт один кадр: расчёт каждой правки начинается с чистого состояния, поэтому
// правка либо притянулась к цели, либо нет — «залипшей» линии на экране не остаётся.
pub(super) fn set_snap_guide(state: &mut UiState, guide: Option<SnapGuide>) {
    // Записываем линию текущего кадра.
    state.timeline.set_snap_guide(guide);
}
