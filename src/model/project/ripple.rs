//! Магнит главной дорожки: «следующие клипы едут вместе с правкой».
//!
//! Смысл магнита — не оставлять дыр и не наезжать на соседей: клипы, стоящие после
//! редактируемого, сдвигаются на ту же величину, что и он сам. Это и есть то, что в редакторах
//! называют ripple: правка «протаскивает» за собой хвост дорожки.
//!
//! Магнит действует **только на главной видеодорожке** — базовом слое проекта. Оверлейные
//! дорожки и звук живут слоями: там наложение разрешено, и сдвигать соседей было бы самоволием.
//! Поэтому [`RipplePlan::NotApplicable`] — честный ответ для всего, что не на главной дорожке,
//! а не отказ: вызывающий код считает такую правку обычным порядком.
//!
//! Комбинации, которые магнит не поддерживает, отклоняются целиком и с причиной: переезд клипа
//! на другую дорожку, сдвиг хвоста за начало проекта, наезд хвоста на клип, который остался
//! на месте. Частично выполненная правка хуже отказа: пользователь не понял бы, что произошло.
//!
//! Модуль только считает план: он ничего не меняет в документе и не знает про egui.

// Импортируем клип, дорожку и сам документ: план читает их, но не меняет.
use super::{
    Clip, ClipEdge, ClipId, ClipOpError, EditPlan, EditStep, LinkedEdit, Placement, PlannedClip,
    Project, Track, TrackId,
};
// Импортируем точное время и полуоткрытые интервалы: сдвиг считается в тиках.
use crate::model::time::{Time, TimeRange};

// Политика связи для плана магнита: едут ли связанные партнёры вместе со сдвинутыми клипами.
//
// Магнит везёт хвост дорожки, и клип хвоста может быть связан с экземпляром на другой дорожке.
// Связь включается переключателем в интерфейсе, поэтому политика приходит явно: «беречь связь»
// или «связь выключена, партнёры остаются на месте». Булево значение здесь не подошло бы:
// у решения есть имя, и оно видно на месте вызова.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkPolicy {
    // Партнёры едут вместе со сдвинутыми клипами: пара не должна разъезжаться.
    PreserveLinks,
    // Партнёры остаются на месте: пользователь выключил связь.
    IgnoreLinks,
}

// Реализация чтения политики.
impl LinkPolicy {
    // Собираем политику по переключателю связи в интерфейсе.
    pub const fn of(
        // Включена ли связь клипов в этом кадре.
        linked: bool,
    ) -> Self {
        // Включённая связь означает, что пары едут вместе.
        if linked {
            Self::PreserveLinks
        } else {
            Self::IgnoreLinks
        }
    }

    // Проверяем, едут ли партнёры вместе с правкой.
    const fn keeps_partners(self) -> bool {
        // Беречь связь означает планировать переезд партнёров.
        matches!(self, Self::PreserveLinks)
    }
}

// Что пользователь делает на главной дорожке: на это намерение смотрит магнит.
//
// Список переезжающих клипов приходит срезом: план не владеет ими и ничего не копирует,
// поэтому расчёт предпросмотра на каждом кадре не создаёт нового набора мест.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RippleEdit<'a> {
    // Группа клипов едет по времени, оставаясь на своих дорожках.
    Move {
        // Положения переезжающих клипов на момент начала жеста.
        moving: &'a [PlannedClip],
        // Положения всех клипов документа на момент начала жеста.
        //
        // Снимок приходит снаружи, а не читается из документа: предпросмотр применяется к нему
        // каждый кадр, и «сдвиг от текущего места» накапливался бы кадр за кадром.
        snapshot: &'a [PlannedClip],
        // Сдвиг группы по времени.
        time_shift: Time,
    },
    // Край клипа двигают обрезкой.
    Trim {
        // Клип, у которого двигают край.
        clip: ClipId,
        // Какой край обрезают.
        edge: ClipEdge,
        // Новая позиция края на таймлайне.
        at: Time,
        // Положение этого края на момент начала жеста: от него считается сдвиг хвоста.
        edge_before: Time,
        // Положения всех клипов документа на момент начала жеста.
        snapshot: &'a [PlannedClip],
    },
    // Клип удаляют с дорожки.
    Delete {
        // Клип, который удаляют.
        clip: ClipId,
    },
}

// Ответ магнита на правку.
//
// Три исхода вместо двух нужны потому, что «магнит не про эту правку» и «так делать нельзя» —
// разные вещи: в первом случае правка проходит обычным порядком, во втором отклоняется.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RipplePlan {
    // Магнит к этой правке не относится: считайте её обычным порядком.
    NotApplicable,
    // Правка выполняется вместе со сдвигом хвоста: это шаги одного действия.
    Applied(EditPlan),
}

// Реализация плана магнита: единственный вход для move, trim и delete.
impl Project {
    // Планируем правку с учётом магнита главной дорожки.
    //
    // Порядок разбора: сначала выясняем, относится ли магнит к правке вообще. Только потом
    // считаются сдвиги: иначе отказ по «не той дорожке» перекрыл бы настоящую причину.
    pub fn ripple_plan(
        &self,
        edit: RippleEdit<'_>,
        // Политика связи: едут ли партнёры вместе с хвостом.
        links: LinkPolicy,
    ) -> RipplePlan {
        // Разбираем вид правки: у каждого свой состав участников и своя точка отсчёта хвоста.
        match edit {
            // Переезд группы: хвост едет за концом самой правой части группы.
            RippleEdit::Move {
                moving,
                snapshot,
                time_shift,
            } => self.ripple_move(moving, snapshot, time_shift, links),
            // Обрезка: хвост едет за правым краем клипа.
            RippleEdit::Trim {
                clip,
                edge,
                at,
                edge_before,
                snapshot,
            } => self.ripple_trim(clip, edge, at, edge_before, snapshot, links),
            // Удаление: хвост закрывает образовавшуюся дыру.
            RippleEdit::Delete { clip } => self.ripple_delete(clip, links),
        }
    }

    // Планируем переезд группы клипов по времени вместе с хвостом дорожки.
    //
    // Магнит — это и есть разрешение наехать на следующих: их место «отъезжает» вместе с правкой.
    // Поэтому столкновением считается только наезд на клип, который остаётся на месте, —
    // то есть на всё, что стоит до группы. Пустой сдвиг влево упирается именно в это правило.
    fn ripple_move(
        // Документ: по нему проверяются места и берутся длины клипов.
        &self,
        // Положения переезжающих клипов на момент начала жеста.
        moving: &[PlannedClip],
        // Положения всех клипов документа на момент начала жеста.
        snapshot: &[PlannedClip],
        // Сдвиг группы по времени.
        time_shift: Time,
        // Политика связи: едут ли партнёры вместе с хвостом.
        links: LinkPolicy,
    ) -> RipplePlan {
        // Магнит не про пустой жест: двигать нечего.
        if moving.is_empty() {
            // Правка проходит обычным порядком.
            return RipplePlan::NotApplicable;
        }
        // Собираем идентификаторы участников жеста: они хвостом не считаются.
        let group: Vec<ClipId> = moving.iter().map(|entry| entry.clip).collect();
        // Общая дорожка группы: магнит везёт хвост одной дорожки.
        let mut track: Option<&Track> = None;
        // Прежний конец самой правой части группы: с него начинается хвост.
        let mut tail_from = Time::ZERO;
        // Самое раннее прежнее начало группы: по нему считается новый диапазон.
        // Начало выбирается первым участником, дальше берётся минимум.
        let mut group_from: Option<Time> = None;
        // Перебираем клипы жеста.
        for entry in moving {
            // Клип обязан лежать на дорожке документа.
            let Some(clip_track) = self.track_of_clip(entry.clip) else {
                // Клипа нет: правка адресует несуществующий объект.
                return RipplePlan::Applied(EditPlan::Refused(ClipOpError::ClipNotFound));
            };
            // Магнит работает только на главной видеодорожке.
            if !self.is_main_track(clip_track.id()) {
                // Магнит не про эту правку: считайте её обычным порядком.
                return RipplePlan::NotApplicable;
            }
            // Группа едет одной дорожкой: хвост двух дорожек одним сдвигом не посчитать.
            match track {
                // Дорожки участников совпадают.
                Some(existing) if existing.id() == clip_track.id() => {}
                // Дорожка выбрана первым участником.
                Some(_) => {
                    // Магнит не про группу с разных дорожек.
                    return RipplePlan::NotApplicable;
                }
                // Первый участник задаёт дорожку группы.
                None => track = Some(clip_track),
            }
            // Заблокированную дорожку не двигают ни правкой, ни её хвостом.
            if clip_track.locked() {
                // Причина та же, что у команды перемещения на запертой дорожке.
                return RipplePlan::Applied(EditPlan::Refused(ClipOpError::TrackLocked));
            }
            // Клип нужен для его прежней длины.
            let Some(clip) = clip_track.clip(entry.clip) else {
                // Клип исчез между поиском дорожки и чтением.
                return RipplePlan::Applied(EditPlan::Refused(ClipOpError::ClipNotFound));
            };
            // Хвост начинается с самого правого конца группы.
            //
            // Конец считается от места на момент нажатия: у переезжающего клипа в документе уже
            // стоит сдвинутое место, и «живой» конец уползал бы вместе с предпросмотром —
            // клипы хвоста выпадали бы из него, а группа упиралась бы в них как в оставшихся.
            let end = Time::from_ticks(entry.start.ticks().saturating_add(clip.duration().ticks()));
            // Запоминаем самый правый прежний конец группы.
            tail_from = Time::from_ticks(tail_from.ticks().max(end.ticks()));
            // Новый диапазон группы начинается с самого левого её начала.
            group_from = Some(match group_from {
                // Минимум из уже найденного начала и начала этого клипа.
                Some(current) => Time::from_ticks(current.ticks().min(entry.start.ticks())),
                // Первый участник задаёт начало группы.
                None => entry.start,
            });
        }
        // Дорожка группы известна: её проверил перебор выше.
        let Some(track) = track else {
            // Пустой жест разобран раньше, сюда управление не доходит.
            return RipplePlan::NotApplicable;
        };
        // Начало группы найдено перебором участников.
        let Some(group_from) = group_from else {
            // Пустой жест разобран раньше, сюда управление не доходит.
            return RipplePlan::NotApplicable;
        };
        // Новое начало самой левой части группы.
        let new_start = Time::from_ticks(group_from.ticks().saturating_add(time_shift.ticks()));
        // Документ не знает отрицательного времени.
        if new_start.is_negative() {
            // Сдвиг выводит группу за начало проекта.
            return RipplePlan::Applied(EditPlan::Refused(ClipOpError::NegativeTimelineStart));
        }
        // Новый конец самой правой части группы.
        let new_end = Time::from_ticks(tail_from.ticks().saturating_add(time_shift.ticks()));
        // Место, на которое встанет группа.
        let target = TimeRange::assume(new_start, new_end);
        // Клипы, которые поедут вместе с правкой: группа и её хвост.
        let mut moved = group.clone();
        // Хвост — это клипы дорожки группы, стоящие не раньше её прежнего конца.
        let tail = self.tail_of_snapshot(snapshot, track.id(), tail_from, &moved);
        // Клипы хвоста тоже уезжают, поэтому местами не мешают.
        moved.extend(tail.iter().map(|anchor| anchor.clip));
        // Клип, который остался бы на месте и помешал бы группе встать.
        if let Some(blocker) = self.stay_put_blocker(track, &moved, target) {
            // Называем помеху точно: интерфейс покажет конфликт.
            return RipplePlan::Applied(EditPlan::Blocked { by: blocker });
        }
        // Собираем шаги: сначала едет группа, затем её хвост.
        let mut steps = Vec::with_capacity(moving.len() + tail.len());
        // Группа едет на общий сдвиг от своих прежних мест.
        // Участники связи каждого клипа группы едут с ним: без этого пары разошлись бы.
        for entry in moving {
            // Новое начало клипа считается от стартового положения и сдвига жеста.
            let start = Time::from_ticks(entry.start.ticks().saturating_add(time_shift.ticks()));
            // Дорожка участника не меняется: магнит везёт группу по времени.
            steps.push(EditStep::Move {
                // Клип, который переезжает.
                clip: entry.clip,
                // Дорожка группы остаётся прежней.
                to_track: track.id(),
                // Новое начало клипа на таймлайне.
                start,
            });
            // Участник связи жеста уже в наборе: `moved` собран до сборки шагов.
            if let Err(error) = self.push_linked_moves(
                &mut steps, &mut moved, entry.clip,
                // Участник связи едет на тот же сдвиг, что и клип группы.
                time_shift, snapshot, links,
            ) {
                // Пара не может поехать вместе: правка отклоняется целиком.
                return RipplePlan::Applied(EditPlan::Refused(error));
            }
        }
        // Хвост едет на тот же сдвиг от своих прежних мест.
        for anchor in tail {
            // Новое начало клипа хвоста.
            let start = Time::from_ticks(anchor.start.ticks().saturating_add(time_shift.ticks()));
            // Документ не знает отрицательного времени.
            if start.is_negative() {
                // Магнит отказывается уводить хвост за начало проекта.
                return RipplePlan::Applied(EditPlan::Refused(ClipOpError::NegativeTimelineStart));
            }
            // Клип хвоста нужен для длины: длину правка не меняет.
            let Some(clip) = self.clip(anchor.clip) else {
                // Клип исчез: правка адресует несуществующий объект.
                return RipplePlan::Applied(EditPlan::Refused(ClipOpError::ClipNotFound));
            };
            // Новый конец клипа хвоста.
            let end = Time::from_ticks(start.ticks().saturating_add(clip.duration().ticks()));
            // Сдвинутый хвост не должен наехать на клип, который остался на месте.
            if let Some(blocker) = tail_blocker(track, start, end, &moved) {
                // Называем помеху точно.
                return RipplePlan::Applied(EditPlan::Blocked { by: blocker });
            }
            // Запоминаем шаг сдвига: дорожка клипа не меняется.
            steps.push(EditStep::Move {
                // Клип, который едет вместе с правкой.
                clip: anchor.clip,
                // Дорожка остаётся прежней: хвост едет только по времени.
                to_track: track.id(),
                // Новое начало клипа.
                start,
            });
            // Участники связи клипа хвоста едут на тот же сдвиг: пара не должна разъехаться.
            if let Err(error) = self.push_linked_moves(
                &mut steps,
                &mut moved,
                anchor.clip,
                // Участник связи хвоста едет на тот же сдвиг, что и хвост.
                time_shift,
                snapshot,
                links,
            ) {
                // Пара не может поехать вместе: правка отклоняется целиком.
                return RipplePlan::Applied(EditPlan::Refused(error));
            }
        }
        // Отдаём готовый план.
        RipplePlan::Applied(EditPlan::Steps(steps))
    }

    // Ищем клип, который остаётся на месте и мешает группе встать на новое место.
    //
    // Клипы, стоящие не раньше точки хвоста, уедут вместе с правкой и потому не мешают:
    // именно в этом и состоит магнит. Их список приходит готовым: хвост считается по снимку
    // дорожки, а не по текущему документу.
    fn stay_put_blocker(
        // Документ: по нему читаются клипы дорожки.
        &self,
        // Дорожка, на которой проверяется место.
        track: &Track,
        // Клипы, которые меняют место: группа и её хвост.
        moved: &[ClipId],
        // Новое место группы на таймлайне.
        target: TimeRange,
    ) -> Option<ClipId> {
        // Перебираем клипы дорожки в порядке времени.
        track
            .clips()
            .iter()
            // Клипы, которые уезжают, места не занимают: они меняют его сами.
            .filter(|other| !moved.contains(&other.id()))
            // Пересечение полуоткрытых интервалов и есть наезд.
            .find(|other| other.timeline().intersects(target))
            // Отдаём идентификатор помехи.
            .map(Clip::id)
    }

    // Планируем обрезку края на главной дорожке вместе с хвостом.
    fn ripple_trim(
        // Документ: по нему проверяются места и берутся длины клипов.
        &self,
        // Клип, у которого двигают край.
        clip_id: ClipId,
        // Какой край обрезают.
        edge: ClipEdge,
        // Новая позиция края на таймлайне.
        at: Time,
        // Положение этого края на момент начала жеста.
        edge_before: Time,
        // Положения всех клипов документа на момент начала жеста.
        snapshot: &[PlannedClip],
        // Политика связи: едут ли партнёры вместе с хвостом.
        links: LinkPolicy,
    ) -> RipplePlan {
        // Правый край двигает конец клипа, поэтому только он ведёт за собой хвост.
        if edge != ClipEdge::End {
            // Левый край конец клипа не меняет: магнит не про эту правку.
            return RipplePlan::NotApplicable;
        }
        // Клип обязан лежать на дорожке документа.
        let Some(track) = self.track_of_clip(clip_id) else {
            // Клипа нет: правка адресует несуществующий объект.
            return RipplePlan::Applied(EditPlan::Refused(ClipOpError::ClipNotFound));
        };
        // Магнит работает только на главной видеодорожке.
        if !self.is_main_track(track.id()) {
            // Правка проходит обычным порядком.
            return RipplePlan::NotApplicable;
        }
        // Заблокированную дорожку не двигают ни правкой, ни её хвостом.
        if track.locked() {
            // Причина та же, что у команды обрезки на запертой дорожке.
            return RipplePlan::Applied(EditPlan::Refused(ClipOpError::TrackLocked));
        }
        // Хвост дорожки уедет вместе с краем, поэтому его клипы не считаются помехой:
        // иначе расширение правого края встык упиралось бы в соседа, который сам же и поедет.
        //
        // Хвост — это клипы дорожки клипа, стоящие не раньше прежнего положения его края.
        let tail = self.tail_of_snapshot(snapshot, track.id(), edge_before, &[clip_id]);
        // Идентификаторы хвоста нужны проверке края.
        let tail_ids: Vec<ClipId> = tail.iter().map(|anchor| anchor.clip).collect();
        // Край основного клипа проверяется первым: клип, за который взялся пользователь, важнее
        // последствий для пары — о его пределе и должен узнать пользователь. Проверка идёт теми же
        // правилами, что и команда обрезки, но без участников хвоста.
        match self.plan_trim(clip_id, edge, at, &tail_ids) {
            // Сосед мешает: обрезка наружу задела бы следующего клипа.
            Placement::Blocked { by } => {
                return RipplePlan::Applied(EditPlan::Blocked { by });
            }
            // Правка невозможна: причина та же, что у команды.
            Placement::Refused(error) => {
                return RipplePlan::Applied(EditPlan::Refused(error));
            }
            // Край сдвигается свободно: считаем, что делать хвосту.
            Placement::Free => {}
        }
        // Шаги обрезки участников связи самого клипа: их считает связь, а не вызывающий код.
        let mut partner_steps_holder: Vec<EditStep> = Vec::new();
        // Пара обрезается вместе с клипом: её участники живут на других дорожках, где край
        // свободен, поэтому хвост главной дорожки им не помеха.
        if links.keeps_partners() {
            // Спрашиваем план пары.
            match self.plan_partner_edits(LinkedEdit::Trim {
                // Клип, у которого двигают край.
                clip: clip_id,
                // Край тот, за который потянули.
                edge,
                // Позиция края на таймлайне.
                at,
            }) {
                // Участник связи не может поехать: правка отклоняется целиком.
                EditPlan::Blocked { by } => {
                    return RipplePlan::Applied(EditPlan::Blocked { by });
                }
                // Участник отказал по причине модели: причина та же, что у команды.
                EditPlan::Refused(error) => {
                    return RipplePlan::Applied(EditPlan::Refused(error));
                }
                // Шаги участников идут вместе с шагами магнита.
                EditPlan::Steps(partner_steps) => {
                    // Запоминаем шаги пары до сборки общего плана.
                    partner_steps_holder = partner_steps;
                }
            }
        }
        // Сдвиг хвоста равен сдвигу правого края от его прежнего положения.
        let delta = Time::from_ticks(at.ticks().saturating_sub(edge_before.ticks()));
        // Собираем идентификаторы клипов, которые меняют место: правка и её хвост.
        let mut moved = vec![clip_id];
        // Клипы хвоста тоже уезжают, поэтому местами не мешают.
        moved.extend(tail.iter().map(|anchor| anchor.clip));
        // Собираем шаги: сначала идёт сама обрезка, затем её пара и хвост.
        let mut steps = Vec::with_capacity(tail.len() + partner_steps_holder.len() + 1);
        // Обрезка края идёт первой: по ней считается прежнее место хвоста.
        steps.push(EditStep::Trim {
            // Клип, у которого двигают край.
            clip: clip_id,
            // Край тот, за который потянули.
            edge,
            // Позиция края на таймлайне.
            at,
        });
        // Обрезка участников связи идёт сразу за правкой самого клипа.
        steps.extend(partner_steps_holder);
        // Хвост едет на тот же сдвиг от своих прежних мест.
        for anchor in tail {
            // Новое начало клипа хвоста.
            let start = Time::from_ticks(anchor.start.ticks().saturating_add(delta.ticks()));
            // Документ не знает отрицательного времени.
            if start.is_negative() {
                // Магнит отказывается уводить хвост за начало проекта.
                return RipplePlan::Applied(EditPlan::Refused(ClipOpError::NegativeTimelineStart));
            }
            // Клип хвоста нужен для длины: длину правка не меняет.
            let Some(clip) = self.clip(anchor.clip) else {
                // Клип исчез: правка адресует несуществующий объект.
                return RipplePlan::Applied(EditPlan::Refused(ClipOpError::ClipNotFound));
            };
            // Новый конец клипа хвоста.
            let end = Time::from_ticks(start.ticks().saturating_add(clip.duration().ticks()));
            // Сдвинутый хвост не должен наехать на клип, который остался на месте.
            if let Some(blocker) = tail_blocker(track, start, end, &moved) {
                // Называем помеху точно.
                return RipplePlan::Applied(EditPlan::Blocked { by: blocker });
            }
            // Запоминаем шаг сдвига.
            steps.push(EditStep::Move {
                // Клип, который едет вместе с правкой.
                clip: anchor.clip,
                // Дорожка остаётся прежней.
                to_track: track.id(),
                // Новое начало клипа.
                start,
            });
            // Участники связи клипа хвоста едут на тот же сдвиг: пара не должна разъехаться.
            if let Err(error) = self.push_linked_moves(
                &mut steps,
                &mut moved,
                anchor.clip,
                // Участник связи хвоста едет на тот же сдвиг, что и хвост.
                delta,
                snapshot,
                links,
            ) {
                // Пара не может поехать вместе: правка отклоняется целиком.
                return RipplePlan::Applied(EditPlan::Refused(error));
            }
        }
        // Отдаём готовый план.
        RipplePlan::Applied(EditPlan::Steps(steps))
    }

    // Отдаём клипов снимка, которые стоят на дорожке после заданной точки.
    //
    // Хвост выбирается по снимку, а не по документу: предпросмотр применяется к документу каждый
    // кадр, поэтому клипы, которые правка уже сдвинула, стояли бы «на новом месте» и попадали бы
    // в хвост повторно. Клипы, которые двигает сам жест, хвостом не считаются.
    fn tail_of_snapshot<'a>(
        // Документ: по номеру дорожки находится её идентификатор.
        &self,
        // Положения клипов документа на момент начала жеста.
        snapshot: &'a [PlannedClip],
        // Дорожка, по которой считается хвост.
        track: TrackId,
        // Точка, начиная с которой клипы уезжают вместе с правкой.
        from: Time,
        // Клипы, которые меняет сам жест: хвостом они не считаются.
        excluded: &[ClipId],
    ) -> Vec<&'a PlannedClip> {
        // Номер дорожки в списке отображения: снимок хранит именно его.
        let Some(track_index) = self
            .tracks()
            .iter()
            .position(|existing| existing.id() == track)
        else {
            // Дорожки нет: хвоста у правки тоже нет.
            return Vec::new();
        };
        // Перебираем снимок и оставляем клипы дорожки, стоящие не раньше точки отсчёта.
        snapshot
            .iter()
            // Клипы других дорожек хвостом не являются.
            .filter(|anchor| anchor.track_index == track_index)
            // Хвост начинается с точки отсчёта правки.
            .filter(|anchor| anchor.start >= from)
            // Клипы самого жеста в хвост не попадают.
            .filter(|anchor| !excluded.contains(&anchor.clip))
            .collect()
    }

    // Планируем удаление клипа на главной дорожке вместе с закрытием дыры.
    //
    // Удаление выполняется одной командой в момент подтверждения, а не живым предпросмотром,
    // поэтому снимок берётся прямо здесь: он описывает документ в момент расчёта.
    fn ripple_delete(
        // Документ: по нему считаются хвост и участники связи.
        &self,
        // Клип, который удаляют.
        clip_id: ClipId,
        // Политика связи: едут ли партнёры вместе с хвостом.
        links: LinkPolicy,
    ) -> RipplePlan {
        // Клип обязан лежать на дорожке документа.
        let Some(track) = self.track_of_clip(clip_id) else {
            // Клипа нет: правка адресует несуществующий объект.
            return RipplePlan::Applied(EditPlan::Refused(ClipOpError::ClipNotFound));
        };
        // Магнит работает только на главной видеодорожке.
        if !self.is_main_track(track.id()) {
            // Правка проходит обычным порядком.
            return RipplePlan::NotApplicable;
        }
        // Заблокированную дорожку не двигают ни правкой, ни её хвостом.
        if track.locked() {
            // Причина та же, что у команды удаления на запертой дорожке.
            return RipplePlan::Applied(EditPlan::Refused(ClipOpError::TrackLocked));
        }
        // Клип нужен для его длины и конца.
        let Some(clip) = track.clip(clip_id) else {
            // Клип исчез между поиском дорожки и чтением.
            return RipplePlan::Applied(EditPlan::Refused(ClipOpError::ClipNotFound));
        };
        // Хвост закрывает дыру: он едет назад на длину удалённого клипа.
        let delta = Time::from_ticks(clip.duration().ticks().saturating_neg());
        // Положения клипов в момент расчёта: по ним считаются места хвоста и участников связи.
        let snapshot = self.clip_snapshot();
        // Хвост — это клипы дорожки, стоящие не раньше конца удаляемого клипа.
        let tail = self.tail_of_snapshot(&snapshot, track.id(), clip.end(), &[clip_id]);
        // Собираем идентификаторы клипов, которые меняют место: удаляемый клип и хвост.
        let mut moved = vec![clip_id];
        // Клипы хвоста тоже уезжают, поэтому местами не мешают.
        moved.extend(tail.iter().map(|anchor| anchor.clip));
        // Собираем шаги: сначала удаление, затем сдвиг хвоста на освободившееся место.
        let mut steps = Vec::with_capacity(tail.len() + 1);
        // Удаление идёт первым: документ не должен держать клип и хвост одновременно.
        steps.push(EditStep::Delete { clip: clip_id });
        // Хвост едет на освободившееся место.
        for anchor in tail {
            // Новое начало клипа хвоста.
            let start = Time::from_ticks(anchor.start.ticks().saturating_add(delta.ticks()));
            // Документ не знает отрицательного времени.
            if start.is_negative() {
                // Магнит отказывается уводить хвост за начало проекта.
                return RipplePlan::Applied(EditPlan::Refused(ClipOpError::NegativeTimelineStart));
            }
            // Клип хвоста нужен для длины: длину правка не меняет.
            let Some(neighbour) = self.clip(anchor.clip) else {
                // Клип исчез между поиском дорожки и чтением.
                return RipplePlan::Applied(EditPlan::Refused(ClipOpError::ClipNotFound));
            };
            // Новый конец клипа хвоста.
            let end = Time::from_ticks(start.ticks().saturating_add(neighbour.duration().ticks()));
            // Сдвинутый хвост не должен наехать на клип, который остался на месте.
            if let Some(blocker) = tail_blocker(track, start, end, &moved) {
                // Называем помеху точно.
                return RipplePlan::Applied(EditPlan::Blocked { by: blocker });
            }
            // Запоминаем шаг сдвига.
            steps.push(EditStep::Move {
                // Клип, который едет вместе с правкой.
                clip: anchor.clip,
                // Дорожка остаётся прежней.
                to_track: track.id(),
                // Новое начало клипа.
                start,
            });
            // Участники связи клипа хвоста едут на тот же сдвиг: пара не должна разъехаться.
            if let Err(error) = self.push_linked_moves(
                &mut steps,
                &mut moved,
                anchor.clip,
                // Хвост удаляемого клипа едет назад на его длину: это и есть сдвиг пары.
                delta,
                &snapshot,
                links,
            ) {
                // Пара не может поехать вместе: правка отклоняется целиком.
                return RipplePlan::Applied(EditPlan::Refused(error));
            }
        }
        // Отдаём готовый план.
        RipplePlan::Applied(EditPlan::Steps(steps))
    }
}

// Реализация правки связанных участников: они едут вместе с каждым сдвинутым клипом.
impl Project {
    // Дописываем переезд участников связи для одного сдвинутого клипа.
    //
    // Магнит везёт хвост дорожки, но клип хвоста может быть связан с экземпляром на другой
    // дорожке: без этого шага пара разъехалась бы — один уехал бы, второй остался. Участник
    // едет на ту же величину времени и остаётся на своей дорожке; запертая дорожка участника
    // и уход за начало проекта отклоняют правку целиком.
    fn push_linked_moves(
        // Документ: по нему ищутся участники связи.
        &self,
        // Шаги плана, которые дописываются на месте.
        steps: &mut Vec<EditStep>,
        // Клипы, которые уже меняют место: второй раз их двигать нельзя.
        moved: &mut Vec<ClipId>,
        // Клип, который уже сдвинулся этим планом.
        clip: ClipId,
        // На сколько этот клип сдвинулся по времени.
        shift: Time,
        // Положения клипов на момент начала жеста: от них считается место участника.
        //
        // Место участника нельзя брать из документа: предпросмотр применяется к нему каждый кадр,
        // и сдвиг «от текущего места» накапливался бы — пара уезжала бы всё дальше от курсора.
        snapshot: &[PlannedClip],
        // Политика связи: при выключенной связи партнёры остаются на месте.
        links: LinkPolicy,
    ) -> Result<(), ClipOpError> {
        // Связь выключена: партнёры этой правкой не двигаются.
        if !links.keeps_partners() {
            // Правка считается без последствий для пар: так работает выключенный переключатель.
            return Ok(());
        }
        // Перебираем связанных партнёров этого клипа.
        for partner in self.linked_partners(clip) {
            // Участник, который уже едет тем же действием, получил своё место.
            if moved.contains(&partner) {
                // Второй раз его двигать нельзя.
                continue;
            }
            // Участник обязан лежать на дорожке документа.
            let Some(track) = self.track_of_clip(partner) else {
                // Клипа нет: правка адресует несуществующий объект.
                return Err(ClipOpError::ClipNotFound);
            };
            // Запертая дорожка участника запрещает правку: пара разъехалась бы молча.
            if track.locked() {
                // Причина отказа называет именно связь.
                return Err(ClipOpError::LinkedTrackLocked);
            }
            // Участник обязан быть в снимке: иначе он появился уже после начала жеста.
            let Some(anchor) = snapshot.iter().find(|anchor| anchor.clip == partner) else {
                // Клипа нет в снимке: правка адресует объект, которого жест не застал.
                return Err(ClipOpError::ClipNotFound);
            };
            // Новое начало участника: тот же сдвиг от его места на момент начала жеста.
            let start = Time::from_ticks(anchor.start.ticks().saturating_add(shift.ticks()));
            // Документ не знает отрицательного времени.
            if start.is_negative() {
                // Сдвиг выводит участника за начало проекта.
                return Err(ClipOpError::NegativeTimelineStart);
            }
            // Запоминаем шаг переезда участника: дорожка остаётся его собственной.
            steps.push(EditStep::Move {
                // Клип, который едет вместе с парой.
                clip: partner,
                // Дорожка участника не меняется.
                to_track: track.id(),
                // Новое начало клипа участника.
                start,
            });
            // Второй раз этого участника не планируем.
            moved.push(partner);
        }
        // Участники связи запланированы.
        Ok(())
    }
}

// Ищем клип, на который наехал бы сдвинутый хвост.
//
// Мешают только те клипы, которые остаются на месте: сама правка и весь хвост едут вместе
// с проверяемым клипом, поэтому их прежние интервалы ничего не значат.
fn tail_blocker(
    // Дорожка, на которой проверяется место.
    track: &Track,
    // Новое начало клипа хвоста.
    start: Time,
    // Новый конец клипа хвоста.
    end: Time,
    // Клипы, которые меняют место: и правка, и весь хвост дорожки.
    moved: &[ClipId],
) -> Option<ClipId> {
    // Строим будущий интервал проверяемого клипа.
    let target = TimeRange::assume(start, end);
    // Ищем клип, который остаётся на месте и пересекается с этим интервалом.
    track
        .clips()
        .iter()
        // Клипы, которые уже уезжают, местами не мешают.
        .filter(|other| !moved.contains(&other.id()))
        // Пересечение полуоткрытых интервалов и есть наезд.
        .find(|other| other.timeline().intersects(target))
        // Отдаём идентификатор помехи.
        .map(Clip::id)
}

// Тесты магнита главной дорожки: сдвиг хвоста, отказы и границы применимости.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля магнита.
    use super::*;
    // Импортируем описание клипа и скорость: документ теста собирается настоящими командами.
    use crate::model::media::MediaKind;
    use crate::model::project::{ClipSpec, Speed, TrackKind};
    use crate::model::settings::ProjectSettings;

    // Секунды теста в точное время документа.
    fn secs(value: f64) -> Time {
        // Ошибка перевода означает ошибку теста.
        Time::try_from_secs_f64(value).expect("секунды теста заданы верно")
    }

    // Документ с видеодорожкой и тремя клипами по две секунды.
    fn project_with_three_clips() -> (Project, Vec<ClipId>) {
        // Документ с настройками по умолчанию.
        let mut project = Project::new(ProjectSettings::default());
        // Видеодорожка несёт клипы.
        let track = project.add_track(TrackKind::Video, "V1");
        // Источник длится столько, сколько занимают все клипы.
        let source = project
            .add_media_source("Shot.mp4", MediaKind::Video, secs(30.0))
            .expect("источник теста добавляется");
        // Собираем три клипа друг за другом.
        let mut clips = Vec::new();
        for index in 0..3 {
            // Начало и конец клипа по его номеру.
            let start = index as f64 * 2.0;
            // Клип занимает свои две секунды.
            let clip = project
                .add_clip(
                    track,
                    ClipSpec::media(
                        "Shot.mp4",
                        source,
                        crate::model::time::TimeRange::new(secs(start), secs(start + 2.0))
                            .expect("интервал верен"),
                        Time::ZERO,
                        Speed::NORMAL,
                    ),
                )
                .expect("клип теста добавляется");
            // Запоминаем идентификатор клипа.
            clips.push(clip);
        }
        // Возвращаем документ и клипы по порядку.
        (project, clips)
    }

    // Положение клипа на момент начала жеста: вход плана магнита.
    fn planned(clip: ClipId, track_index: usize, start: Time) -> PlannedClip {
        // Собираем описание положения.
        PlannedClip {
            // Клип, который переезжает.
            clip,
            // Номер дорожки в списке отображения.
            track_index,
            // Начало клипа на момент нажатия.
            start,
        }
    }

    // Проверяем приёмку: переезд клипа вправо везёт хвост дорожки.
    #[test]
    fn move_pushes_the_following_clips() {
        // Документ с тремя клипами.
        let (project, clips) = project_with_three_clips();
        // Тянем первый клип на секунду вправо.
        let plan = project.ripple_plan(
            RippleEdit::Move {
                // Переезжает первый клип со своего места.
                moving: &[planned(clips[0], 0, secs(0.0))],
                // Хвост дорожки: клипы, стоящие после первого.
                snapshot: &[
                    planned(clips[1], 0, secs(2.0)),
                    planned(clips[2], 0, secs(4.0)),
                ],
                // Сдвиг жеста — одна секунда.
                time_shift: secs(1.0),
            },
            LinkPolicy::PreserveLinks,
        );
        // Разбираем план: клип едет, хвост дорожки едет вместе с ним.
        let steps = match plan {
            RipplePlan::Applied(EditPlan::Steps(steps)) => steps,
            other => panic!("ожидался план магнита, получено {other:?}"),
        };
        assert_eq!(
            steps,
            vec![
                EditStep::Move {
                    clip: clips[0],
                    to_track: project
                        .track_of_clip(clips[0])
                        .expect("дорожка клипа есть")
                        .id(),
                    start: secs(1.0),
                },
                EditStep::Move {
                    clip: clips[1],
                    to_track: project
                        .track_of_clip(clips[1])
                        .expect("дорожка клипа есть")
                        .id(),
                    start: secs(3.0),
                },
                EditStep::Move {
                    clip: clips[2],
                    to_track: project
                        .track_of_clip(clips[2])
                        .expect("дорожка клипа есть")
                        .id(),
                    start: secs(5.0),
                },
            ]
        );
    }

    // Проверяем отказ: сдвиг влево наезжает на клип, который остаётся на месте.
    #[test]
    fn move_left_into_the_previous_clip_is_blocked() {
        // Документ с тремя клипами.
        let (project, clips) = project_with_three_clips();
        // Тянем третий клип на две секунды влево: он встаёт ровно на место второго.
        let plan = project.ripple_plan(
            RippleEdit::Move {
                // Переезжает третий клип.
                moving: &[planned(clips[2], 0, secs(4.0))],
                // Хвоста за третьим клипом нет: он последний.
                snapshot: &[],
                // Сдвиг жеста — две секунды влево.
                time_shift: secs(-2.0),
            },
            LinkPolicy::PreserveLinks,
        );
        // Место занято: магнит называет помеху, а не двигает документ частично.
        match plan {
            RipplePlan::Applied(EditPlan::Blocked { by }) => assert_eq!(by, clips[1]),
            other => panic!("ожидался конфликт места, получено {other:?}"),
        }
    }

    // Проверяем обрезку правого края: хвост дорожки закрывает разницу.
    #[test]
    fn trim_end_carries_the_tail() {
        // Документ с тремя клипами.
        let (project, clips) = project_with_three_clips();
        // Обрезаем первый клип до одной секунды: хвост едет назад на секунду.
        let plan = project.ripple_plan(
            RippleEdit::Trim {
                // Клип, у которого двигают край.
                clip: clips[0],
                // Двигают правый край.
                edge: ClipEdge::End,
                // Новый край на первой секунде.
                at: secs(1.0),
                // Прежнее положение края: конец первого клипа.
                edge_before: secs(2.0),
                // Хвост дорожки: клипы, стоящие после первого.
                snapshot: &[
                    planned(clips[1], 0, secs(2.0)),
                    planned(clips[2], 0, secs(4.0)),
                ],
            },
            LinkPolicy::PreserveLinks,
        );
        // Разбираем план: обрезка идёт первой, затем хвост.
        let steps = match plan {
            RipplePlan::Applied(EditPlan::Steps(steps)) => steps,
            other => panic!("ожидался план магнита, получено {other:?}"),
        };
        assert_eq!(
            steps.first(),
            Some(&EditStep::Trim {
                clip: clips[0],
                edge: ClipEdge::End,
                at: secs(1.0),
            })
        );
        // Хвост дорожки сдвинулся на секунду назад.
        assert_eq!(steps.len(), 3);
        match steps[1] {
            EditStep::Move { clip, start, .. } => {
                assert_eq!(clip, clips[1]);
                assert_eq!(start, secs(1.0));
            }
            ref other => panic!("ожидался переезд хвоста, получено {other:?}"),
        }
    }

    // Проверяем удаление: хвост закрывает образовавшуюся дыру.
    #[test]
    fn delete_closes_the_gap() {
        // Документ с тремя клипами.
        let (project, clips) = project_with_three_clips();
        // Удаляем первый клип: хвост едет назад на его длину.
        let plan = project.ripple_plan(
            // Магнит закрывает дыру от удалённого клипа.
            RippleEdit::Delete { clip: clips[0] },
            // Связь включена: партнёры едут вместе с хвостом.
            LinkPolicy::PreserveLinks,
        );
        // Разбираем план.
        let steps = match plan {
            RipplePlan::Applied(EditPlan::Steps(steps)) => steps,
            other => panic!("ожидался план магнита, получено {other:?}"),
        };
        assert_eq!(steps.first(), Some(&EditStep::Delete { clip: clips[0] }));
        match steps[1] {
            EditStep::Move { clip, start, .. } => {
                assert_eq!(clip, clips[1]);
                assert_eq!(start, secs(0.0));
            }
            ref other => panic!("ожидался переезд хвоста, получено {other:?}"),
        }
    }

    // Документ с двумя связанными парами: ролики на главной дорожке, голоса на звуковой.
    //
    // Такая раскладка и есть источник риска: хвост едет по главной дорожке, а партнёры живут
    // на другой. Если везти только хвост, пары разъедутся по времени.
    fn project_with_two_linked_pairs() -> (Project, Vec<ClipId>, Vec<ClipId>) {
        // Документ с настройками по умолчанию.
        let mut project = Project::new(ProjectSettings::default());
        // Видеодорожка несёт оба ролика.
        let video = project.add_track(TrackKind::Video, "V1");
        // Звуковая дорожка несёт оба голоса.
        let audio = project.add_track(TrackKind::Audio, "A1");
        // Видеоматериал длится дольше проекта.
        let video_source = project
            .add_media_source("Shot.mp4", MediaKind::Video, secs(30.0))
            .expect("источник теста добавляется");
        // Звуковой материал длится столько же.
        let audio_source = project
            .add_media_source("Voice.wav", MediaKind::Audio, secs(30.0))
            .expect("источник теста добавляется");
        // Ролики стоят друг за другом на главной дорожке.
        let mut videos = Vec::new();
        // Голоса стоят ровно под ними.
        let mut voices = Vec::new();
        // Собираем две пары по две секунды.
        for index in 0..2 {
            // Начало пары на таймлайне.
            let start = index as f64 * 2.0;
            // Ролик занимает свои две секунды.
            videos.push(
                project
                    .add_clip(
                        video,
                        ClipSpec::media(
                            "Shot.mp4",
                            video_source,
                            crate::model::time::TimeRange::new(secs(start), secs(start + 2.0))
                                .expect("интервал верен"),
                            Time::ZERO,
                            Speed::NORMAL,
                        ),
                    )
                    .expect("клип теста добавляется"),
            );
            // Голос занимает те же секунды.
            voices.push(
                project
                    .add_clip(
                        audio,
                        ClipSpec::media(
                            "Voice.wav",
                            audio_source,
                            crate::model::time::TimeRange::new(secs(start), secs(start + 2.0))
                                .expect("интервал верен"),
                            Time::ZERO,
                            Speed::NORMAL,
                        )
                        .with_stream(MediaKind::Audio),
                    )
                    .expect("клип теста добавляется"),
            );
            // Связываем ролик с его голосом: пара едет вместе.
            project
                .link_clips(&[videos[index], voices[index]])
                .expect("пара связывается");
        }
        // Возвращаем документ и обе пары.
        (project, videos, voices)
    }

    // Проверяем, что переезд хвоста везёт и участников связи: пары не разъезжаются.
    #[test]
    fn tail_move_carries_linked_partners() {
        // Документ с двумя связанными парами.
        let (project, videos, voices) = project_with_two_linked_pairs();
        // Тянем первый ролик на секунду вправо: второй ролик поедет за ним.
        let plan = project.ripple_plan(
            RippleEdit::Move {
                // Переезжает первый ролик.
                moving: &[planned(videos[0], 0, secs(0.0))],
                // Снимок документа: оба ролика и оба голоса на момент нажатия.
                snapshot: &[
                    // Второй ролик — хвост дорожки.
                    planned(videos[1], 0, secs(2.0)),
                    // Голоса стоят на дорожке набора под роликами.
                    planned(voices[0], 1, secs(0.0)),
                    planned(voices[1], 1, secs(2.0)),
                ],
                // Сдвиг жеста — одна секунда.
                time_shift: secs(1.0),
            },
            LinkPolicy::PreserveLinks,
        );
        // Разбираем шаги плана.
        let steps = match plan {
            RipplePlan::Applied(EditPlan::Steps(steps)) => steps,
            other => panic!("ожидался план магнита, получено {other:?}"),
        };
        // Второй голос едет вместе со вторым роликом: та же величина времени.
        assert!(
            steps.iter().any(|step| matches!(
                step,
                EditStep::Move { clip, start, .. }
                    if *clip == voices[1] && *start == secs(3.0)
            )),
            "голос хвоста не поехал вместе с роликом: {steps:?}"
        );
        // Первый голос тоже едет со своим роликом.
        assert!(
            steps.iter().any(|step| matches!(
                step,
                EditStep::Move { clip, start, .. }
                    if *clip == voices[0] && *start == secs(1.0)
            )),
            "голос группы не поехал вместе с роликом: {steps:?}"
        );
        // Выключенная связь: партнёры остаются на месте, хвост дорожки всё равно едет.
        let plan = project.ripple_plan(
            RippleEdit::Move {
                moving: &[planned(videos[0], 0, secs(0.0))],
                snapshot: &[
                    planned(videos[1], 0, secs(2.0)),
                    planned(voices[0], 1, secs(0.0)),
                    planned(voices[1], 1, secs(2.0)),
                ],
                time_shift: secs(1.0),
            },
            LinkPolicy::IgnoreLinks,
        );
        // Разбираем шаги плана без связи.
        let steps = match plan {
            RipplePlan::Applied(EditPlan::Steps(steps)) => steps,
            other => panic!("ожидался план магнита, получено {other:?}"),
        };
        // Хвост дорожки поехал: магнит работает и при выключенной связи.
        assert!(
            steps.iter().any(|step| matches!(
                step,
                EditStep::Move { clip, .. } if *clip == videos[1]
            )),
            "при выключенной связи перестал ехать хвост дорожки: {steps:?}"
        );
        // Но ни один голос не двинулся: связь выключена пользователем.
        assert!(
            !steps.iter().any(|step| matches!(
                step,
                EditStep::Move { clip, .. } if *clip == voices[0] || *clip == voices[1]
            )),
            "выключенная связь всё равно повезла партнёров: {steps:?}"
        );
    }

    // Проверяем, что обрезка правого края везёт участников связи хвоста.
    #[test]
    fn trim_carries_linked_partners_of_the_tail() {
        // Документ с двумя связанными парами.
        let (project, videos, voices) = project_with_two_linked_pairs();
        // Обрезаем первый ролик до одной секунды: хвост едет назад на секунду.
        let plan = project.ripple_plan(
            RippleEdit::Trim {
                // Клип, у которого двигают край.
                clip: videos[0],
                // Двигают правый край.
                edge: ClipEdge::End,
                // Новый край на первой секунде.
                at: secs(1.0),
                // Прежнее положение края.
                edge_before: secs(2.0),
                // Снимок документа: хвост и связанные пары на момент нажатия.
                snapshot: &[
                    planned(videos[1], 0, secs(2.0)),
                    planned(voices[0], 1, secs(0.0)),
                    planned(voices[1], 1, secs(2.0)),
                ],
            },
            LinkPolicy::PreserveLinks,
        );
        // Разбираем шаги плана.
        let steps = match plan {
            RipplePlan::Applied(EditPlan::Steps(steps)) => steps,
            other => panic!("ожидался план магнита, получено {other:?}"),
        };
        // Второй голос едет вместе со вторым роликом на ту же секунду назад.
        assert!(
            steps.iter().any(|step| matches!(
                step,
                EditStep::Move { clip, start, .. }
                    if *clip == voices[1] && *start == secs(1.0)
            )),
            "голос хвоста не поехал вместе с роликом: {steps:?}"
        );
        // Выключенная связь: хвост едет, партнёр остаётся.
        let plan = project.ripple_plan(
            RippleEdit::Trim {
                clip: videos[0],
                edge: ClipEdge::End,
                at: secs(1.0),
                edge_before: secs(2.0),
                snapshot: &[
                    planned(videos[1], 0, secs(2.0)),
                    planned(voices[0], 1, secs(0.0)),
                    planned(voices[1], 1, secs(2.0)),
                ],
            },
            LinkPolicy::IgnoreLinks,
        );
        // Разбираем шаги плана без связи.
        let steps = match plan {
            RipplePlan::Applied(EditPlan::Steps(steps)) => steps,
            other => panic!("ожидался план магнита, получено {other:?}"),
        };
        // Хвост поехал, а голос хвоста остался на месте.
        assert!(
            steps.iter().any(|step| matches!(
                step,
                EditStep::Move { clip, .. } if *clip == videos[1]
            )),
            "при выключенной связи перестал ехать хвост дорожки: {steps:?}"
        );
        assert!(
            !steps.iter().any(|step| matches!(
                step,
                EditStep::Move { clip, .. } if *clip == voices[1]
            )),
            "выключенная связь всё равно повела партнёра хвоста: {steps:?}"
        );
    }

    // Проверяем, что удаление везёт участников связи хвоста.
    #[test]
    fn delete_carries_linked_partners_of_the_tail() {
        // Документ с двумя связанными парами.
        let (project, videos, voices) = project_with_two_linked_pairs();
        // Удаляем первый ролик: хвост закрывает дыру, а его голос едет вместе с ним.
        let plan = project.ripple_plan(
            // Магнит закрывает дыру от удалённого клипа.
            RippleEdit::Delete { clip: videos[0] },
            // Связь включена: партнёры едут вместе с хвостом.
            LinkPolicy::PreserveLinks,
        );
        // Разбираем шаги плана.
        let steps = match plan {
            RipplePlan::Applied(EditPlan::Steps(steps)) => steps,
            other => panic!("ожидался план магнита, получено {other:?}"),
        };
        // Второй голос поехал на освободившееся место вместе со своим роликом.
        assert!(
            steps.iter().any(|step| matches!(
                step,
                EditStep::Move { clip, start, .. }
                    if *clip == voices[1] && *start == secs(0.0)
            )),
            "голос хвоста остался на месте после удаления: {steps:?}"
        );
        // Выключенная связь: хвост закрывает дыру, партнёр хвоста остаётся.
        let plan = project.ripple_plan(
            RippleEdit::Delete { clip: videos[0] },
            LinkPolicy::IgnoreLinks,
        );
        // Разбираем шаги плана без связи.
        let steps = match plan {
            RipplePlan::Applied(EditPlan::Steps(steps)) => steps,
            other => panic!("ожидался план магнита, получено {other:?}"),
        };
        assert!(
            steps.iter().any(|step| matches!(
                step,
                EditStep::Move { clip, .. } if *clip == videos[1]
            )),
            "при выключенной связи перестал ехать хвост дорожки: {steps:?}"
        );
        assert!(
            !steps.iter().any(|step| matches!(
                step,
                EditStep::Move { clip, .. } if *clip == voices[1]
            )),
            "выключенная связь всё равно повела партнёра хвоста: {steps:?}"
        );
    }

    // Проверяем расширение правого края встык: сосед не помеха, он сам уедет.
    //
    // Сосед стоит вплотную, и обычная проверка края называла бы его помехой. Магнит обязан
    // считать его участником хвоста: тогда правка проходит целиком, а не отклоняется.
    #[test]
    fn trim_can_extend_into_the_tail() {
        // Документ с тремя клипами встык.
        let (project, clips) = project_with_three_clips();
        // Растягиваем первый клип до трёх секунд: он заходит на место второго.
        let plan = project.ripple_plan(
            RippleEdit::Trim {
                // Клип, у которого двигают край.
                clip: clips[0],
                // Двигают правый край.
                edge: ClipEdge::End,
                // Новый край — три секунды.
                at: secs(3.0),
                // Прежнее положение края.
                edge_before: secs(2.0),
                // Хвост дорожки снят на момент нажатия.
                snapshot: &[
                    planned(clips[1], 0, secs(2.0)),
                    planned(clips[2], 0, secs(4.0)),
                ],
            },
            // Связь включена: партнёры едут вместе с хвостом.
            LinkPolicy::PreserveLinks,
        );
        // Разбираем шаги плана: сосед не помеха, он поедет вперёд на ту же секунду.
        let steps = match plan {
            RipplePlan::Applied(EditPlan::Steps(steps)) => steps,
            other => panic!("ожидался план магнита, получено {other:?}"),
        };
        // Обрезка идёт первой.
        assert_eq!(
            steps.first(),
            Some(&EditStep::Trim {
                clip: clips[0],
                edge: ClipEdge::End,
                at: secs(3.0),
            })
        );
        // Оба клипа хвоста сдвинулись на секунду вперёд: дыры и наезда не осталось.
        assert!(
            steps.iter().any(|step| matches!(
                step,
                EditStep::Move { clip, start, .. } if *clip == clips[1] && *start == secs(3.0)
            )),
            "сосед не поехал за краем: {steps:?}"
        );
        assert!(
            steps.iter().any(|step| matches!(
                step,
                EditStep::Move { clip, start, .. } if *clip == clips[2] && *start == secs(5.0)
            )),
            "дальний сосед не поехал за краем: {steps:?}"
        );
    }

    // Проверяем расширение правого края связанной пары: обе пары едут вместе.
    //
    // Сосед на дорожке участника связи (звук следующей пары) уезжает вместе с хвостом, поэтому
    // он не помеха: без этого правка пары отклонялась бы, хотя магнит её целиком везёт.
    #[test]
    fn trim_can_extend_into_the_tail_with_links() {
        // Документ с двумя связанными парами: ролики встык, голоса под ними.
        let (project, videos, voices) = project_with_two_linked_pairs();
        // Растягиваем первый ролик до трёх секунд: он заходит на место второго.
        let plan = project.ripple_plan(
            RippleEdit::Trim {
                // Клип, у которого двигают край.
                clip: videos[0],
                // Двигают правый край.
                edge: ClipEdge::End,
                // Новый край — три секунды.
                at: secs(3.0),
                // Прежнее положение края.
                edge_before: secs(2.0),
                // Снимок документа: хвост и участники связи на момент нажатия.
                snapshot: &[
                    // Второй ролик — хвост дорожки.
                    planned(videos[1], 0, secs(2.0)),
                    // Голоса стоят на дорожке набора под роликами.
                    planned(voices[0], 1, secs(0.0)),
                    planned(voices[1], 1, secs(2.0)),
                ],
            },
            // Связь включена: пары едут вместе.
            LinkPolicy::PreserveLinks,
        );
        // Разбираем шаги плана.
        let steps = match plan {
            RipplePlan::Applied(EditPlan::Steps(steps)) => steps,
            other => panic!("ожидался план магнита, получено {other:?}"),
        };
        // Оба ролика пары выросли до трёх секунд: видеодорожка и её голос.
        for clip in [videos[0], voices[0]] {
            assert!(
                steps.iter().any(|step| matches!(
                    step,
                    EditStep::Trim { clip: trimmed, at, .. }
                        if *trimmed == clip && *at == secs(3.0)
                )),
                "клип пары не обрезан вместе с роликом: {steps:?}"
            );
        }
        // Оба клипа второй пары уехали на секунду вперёд: ролик и его голос.
        for clip in [videos[1], voices[1]] {
            assert!(
                steps.iter().any(|step| matches!(
                    step,
                    EditStep::Move { clip: moved, start, .. }
                        if *moved == clip && *start == secs(3.0)
                )),
                "клип хвоста не поехал за краем: {steps:?}"
            );
        }
    }

    // Проверяем отказ: запертая дорожка участника останавливает правку целиком.
    #[test]
    fn locked_partner_track_refuses_the_magnet_plan() {
        // Документ с двумя связанными парами.
        let (mut project, videos, _voices) = project_with_two_linked_pairs();
        // Запираем звуковую дорожку: её клипы не могут ехать.
        let audio_track = project
            .tracks()
            .iter()
            .find(|track| track.kind() == TrackKind::Audio)
            .map(|track| track.id())
            .expect("звуковая дорожка есть");
        // Меняем состояние дорожки командой владельца.
        project
            .set_track_state(audio_track, crate::model::project::TrackState::Lock(true))
            .expect("состояние дорожки меняется");
        // Переезд первого ролика: его голос поехать не сможет.
        let plan = project.ripple_plan(
            RippleEdit::Move {
                // Переезжает первый ролик.
                moving: &[planned(videos[0], 0, secs(0.0))],
                // Хвост: второй ролик.
                snapshot: &[planned(videos[1], 0, secs(2.0))],
                // Сдвиг жеста — одна секунда.
                time_shift: secs(1.0),
            },
            LinkPolicy::PreserveLinks,
        );
        // Правка отклоняется целиком, причина называет связь.
        assert_eq!(
            plan,
            RipplePlan::Applied(EditPlan::Refused(ClipOpError::LinkedTrackLocked))
        );
    }

    // Проверяем границу применимости: оверлейная дорожка магнитом не ведётся.
    #[test]
    fn overlay_tracks_are_not_rippled() {
        // Документ с видеодорожкой и тремя клипами.
        let (mut project, clips) = project_with_three_clips();
        // Вторая видеодорожка становится главной: клипы первой — оверлей.
        project.add_track(TrackKind::Video, "V2");
        // Магнит не про эту правку: правка проходит обычным порядком.
        assert_eq!(
            project.ripple_plan(
                RippleEdit::Move {
                    moving: &[planned(clips[0], 0, secs(0.0))],
                    snapshot: &[
                        planned(clips[1], 0, secs(2.0)),
                        planned(clips[2], 0, secs(4.0))
                    ],
                    time_shift: secs(1.0),
                },
                LinkPolicy::PreserveLinks,
            ),
            RipplePlan::NotApplicable
        );
    }
}
