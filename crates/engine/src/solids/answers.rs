//! Ответы процессору о названных клипах: рамка выделения, щелчок, путь, ключи из падения.
//!
//! Места тел лежат в видеопамяти, поэтому окно не читает их, а спрашивает. Вопрос уходит потоку расчёта, ответ приходит
//! к одному из следующих кадров, а до тех пор окно видит прошлый. Размер ответа ограничен, сколько бы тел ни было.
use super::{
    actor::step_at,
    rig::Owner,
    stage::Bring,
    track::{Course, Progress},
};
use crate::model::{
    ids::ClipId,
    knowledge::Told,
    mask::MaskVector,
    physics::{Ride, Rings},
    time::Time,
};
use media_engine::{Gpu, error::EngineError, render::Glance, timeline::Bearer};
use physics::{PhysicsError, Pick, Reel, pick};
use std::{
    collections::HashMap,
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// О чём спрашивают.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Topic {
    /// Куда уехало тело клипа.
    Ride,
    /// То же за всё падение: из него делают ключи. Длиннее остальных ответов, но это по-прежнему одно тело по просьбе человека, а не состояние мира.
    Track,
    /// Края всех частей клипа.
    Rings,
    /// Где то, за что держатся концы линии.
    Ends,
    /// Где в каждый из моментов были середины частей.
    Way,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Question {
    pub(super) clip: ClipId,
    pub(super) topic: Topic,
    pub(super) moments: Vec<Time>,
}

#[derive(Debug, Clone)]
pub(super) enum Answer {
    /// По одному на момент.
    Rides(Vec<Option<Ride>>),
    Rings(Rings),
    Ends([Option<MaskVector>; 2]),
    /// По списку мест на часть.
    Way(Vec<Vec<MaskVector>>),
    /// Клип в этом мире не участвует.
    Nothing,
}

struct Known {
    question: Question,
    answer: Answer,
    /// Расчёт уже дошёл до всех моментов: другого ответа не будет.
    is_final: bool,
}

#[derive(Default)]
struct Desk {
    /// О котором расчёте мира здесь отвечают. Начали его заново — прежние ответы стирают вместе с лентой: они о другом падении.
    round: u64,
    known: HashMap<(ClipId, Topic), Known>,
    asked: Vec<Question>,
    /// Их взял поток расчёта и сейчас на них отвечает. Для окна это всё ещё заданные вопросы.
    in_work: Vec<Question>,
}

/// Вопросы к одному миру и ответы на них.
#[derive(Default)]
pub(super) struct Answers {
    desk: Mutex<Desk>,
    answered: Condvar,
}

/// Частей в ответе о пути самое большее: точки сотни букв слились бы в кашу.
const MOST_PARTS: usize = 24;

#[derive(Debug, thiserror::Error)]
pub(super) enum AnswerError {
    #[error(transparent)]
    Physics(#[from] PhysicsError),
    #[error(transparent)]
    Engine(#[from] EngineError),
}

impl Answers {
    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Последний ответ и надо ли спросить ещё раз. Тот же вопрос второй раз не задают, а ответ на другой не выдают за
    /// ответ на этот.
    pub(super) fn ask(&self, question: Question) -> (Told<Answer>, bool) {
        let mut desk = self.desk();
        let key = (question.clip, question.topic);
        let known = desk.known.get(&key);
        let is_settled = known.is_some_and(|known| known.is_final && known.question == question);
        let answer = known.map(|known| known.answer.clone());
        if is_settled {
            return (Told::Exact(answer), false);
        }
        let answer = answer.map_or(Told::NotReady, Told::Rough);
        desk.asked
            .retain(|other| (other.clip, other.topic) != key || *other == question);
        let is_new = !desk.asked.contains(&question) && !desk.in_work.contains(&question);
        if is_new {
            desk.asked.push(question);
        }
        (answer, is_new)
    }

    /// Ждёт ответа именно на этот вопрос. `NotReady` — расчёт молчит слишком долго.
    pub(super) fn wait(&self, question: &Question) -> Told<Answer> {
        /// Дольше щелчок по кнопке ждать не заставляют.
        const PATIENCE: Duration = Duration::from_secs(2);
        let started = Instant::now();
        let key = (question.clip, question.topic);
        let mut desk = self.desk();
        loop {
            let known = desk.known.get(&key);
            if let Some(known) = known.filter(|known| known.question == *question) {
                let answer = known.answer.clone();
                return if known.is_final {
                    Told::Exact(Some(answer))
                } else {
                    Told::Rough(answer)
                };
            }
            let Some(left) = PATIENCE.checked_sub(started.elapsed()) else {
                return Told::NotReady;
            };
            let woken = self.answered.wait_timeout(desk, left);
            desk = woken.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    /// Моменты, о которых спросили и ещё не услышали ответа.
    pub(super) fn asked_moments(&self) -> Vec<Time> {
        let desk = self.desk();
        let asked = desk.asked.iter();
        asked
            .flat_map(|question| question.moments.clone())
            .collect()
    }

    fn take_asked(&self) -> Vec<Question> {
        let mut desk = self.desk();
        desk.in_work = std::mem::take(&mut desk.asked);
        desk.in_work.clone()
    }

    /// Поток расчёта закончил с тем, что взял, пусть и ошибкой: о том же можно спросить снова.
    fn finish_work(&self) {
        self.desk().in_work.clear();
    }

    /// Возвращает вопросы, на которые ещё нечем ответить. Если о том же успели спросить иначе, прежний вопрос не нужен.
    fn put_back(&self, questions: Vec<Question>) {
        let mut desk = self.desk();
        for question in questions {
            let is_known =
                |other: &Question| (other.clip, other.topic) == (question.clip, question.topic);
            if !desk.asked.iter().any(is_known) {
                desk.asked.push(question);
            }
        }
    }

    /// Мир считают заново, и вот в который раз.
    pub(super) fn starts_again(&self, round: u64) {
        let mut desk = self.desk();
        desk.round = round;
        desk.known.clear();
    }

    /// `round` — по какому расчёту отвечали. Пока отвечали, его могли начать заново: такой ответ не нужен никому, а вопрос ждёт дальше. `false` — так и вышло.
    fn put(&self, question: Question, (answer, round): (Answer, u64), is_final: bool) -> bool {
        let known = Known {
            question,
            answer,
            is_final,
        };
        let key = (known.question.clip, known.question.topic);
        let mut desk = self.desk();
        if desk.round != round {
            drop(desk);
            self.put_back(vec![known.question]);
            return false;
        }
        // Неокончательный ответ окно вправе уточнить уже следующим кадром.
        desk.in_work.retain(|other| *other != known.question);
        desk.known.insert(key, known);
        drop(desk);
        self.answered.notify_all();
        true
    }
}

/// Отвечает на всё, что о мире успели спросить, и говорит, сказал ли что-нибудь. Зовёт поток расчёта.
pub(super) fn answer_all(
    course: &Course,
    gpu: &Gpu,
    glance: &mut Option<Glance>,
) -> Result<bool, AnswerError> {
    let has_told = answer_asked(course, gpu, glance);
    course.answers.finish_work();
    has_told
}

fn answer_asked(
    course: &Course,
    gpu: &Gpu,
    glance: &mut Option<Glance>,
) -> Result<bool, AnswerError> {
    let mut has_told = false;
    let mut waiting = Vec::new();
    for question in course.answers.take_asked() {
        let (is_final, round) = {
            let progress = course.progress();
            let is_torn = question
                .moments
                .iter()
                .any(|at| progress.missing(*at).next().is_some());
            // Пока нет ни одного шага или нужного куска ленты, отвечать нечем: вопрос подождёт, пока расчёт двинется.
            if !progress.is_over() && progress.steps().is_empty()
                || is_torn && !progress.is_broken()
            {
                waiting.push(question);
                continue;
            }
            let is_final = question.moments.iter().all(|at| progress.covers(*at));
            (is_final, progress.round())
        };
        let answer = answered(course, gpu, glance, &question)?;
        let answer = answer.unwrap_or(Answer::Nothing);
        has_told |= course.answers.put(question, (answer, round), is_final);
    }
    course.answers.put_back(waiting);
    Ok(has_told)
}

/// `None` — клип в этом мире не участвует или ни одного шага ещё нет.
fn answered(
    course: &Course,
    gpu: &Gpu,
    glance: &mut Option<Glance>,
    question: &Question,
) -> Result<Option<Answer>, AnswerError> {
    let layout = course.progress().layout().cloned();
    let Some(layout) = layout else {
        return Ok(None);
    };
    let Some(owner) = layout.owners.get(&question.clip) else {
        return Ok(None);
    };
    let units = layout.units;
    let answer = match question.topic {
        Topic::Ride | Topic::Track => {
            let Some(bearer) = owner.parts.first().copied().flatten() else {
                return Ok(None);
            };
            let asked = question.moments.iter().map(|at| (bearer, *at));
            let poses = poses_of(course, gpu, &asked.collect::<Vec<_>>(), Memory::Rest)?;
            let [x, y, turn] = bearer.rest;
            let rides = poses.into_iter().map(|pose| {
                let [now_x, now_y, now_turn] = pose?;
                Some(Ride {
                    start: units.on_frame([x, y]),
                    place: units.on_frame([now_x, now_y]),
                    turn: (now_turn - turn).to_degrees(),
                })
            });
            Answer::Rides(rides.collect())
        }
        Topic::Way => {
            let parts: Vec<Bearer> = owner
                .parts
                .iter()
                .flatten()
                .take(MOST_PARTS)
                .copied()
                .collect();
            let asked = parts
                .iter()
                .flat_map(|bearer| question.moments.iter().map(|at| (*bearer, *at)));
            let poses = poses_of(course, gpu, &asked.collect::<Vec<_>>(), Memory::Rest)?;
            let places = poses.chunks(question.moments.len().max(1)).map(|own| {
                let own = own.iter().flatten();
                own.map(|[x, y, _]| units.on_frame([*x, *y])).collect()
            });
            Answer::Way(places.collect())
        }
        Topic::Ends => Answer::Ends(ends_of(course, gpu, owner, question)?),
        Topic::Rings => {
            let Some(at) = question.moments.first() else {
                return Ok(None);
            };
            let posture = course.progress().posture(owner, *at, None, Bring::Ready);
            let Some((posture, _)) = posture else {
                return Ok(None);
            };
            let glance = match glance {
                Some(ready) => ready,
                None => glance.insert(Glance::build(gpu)?),
            };
            let rings = glance.rings(gpu, &posture)?.into_iter();
            let rings = rings.map(|ring| {
                let ring = ring.into_iter();
                ring.map(|[x, y]| MaskVector::new(x, y)).collect()
            });
            Answer::Rings(rings.collect())
        }
    };
    Ok(Some(answer))
}

fn ends_of(
    course: &Course,
    gpu: &Gpu,
    owner: &Owner,
    question: &Question,
) -> Result<[Option<MaskVector>; 2], AnswerError> {
    let mut ends = [None; 2];
    let layout = course.progress().layout().cloned();
    let (Some(layout), Some(at)) = (layout, question.moments.first()) else {
        return Ok(ends);
    };
    let (step, _) = step_at(*at);
    for (end, held) in ends.iter_mut().zip(&owner.ends) {
        // До отпускания место знает сам клип.
        let Some((bearer, arm)) =
            held.filter(|(bearer, _)| step - layout.first >= i64::from(bearer.released))
        else {
            continue;
        };
        let poses = poses_of(course, gpu, &[(bearer, *at)], Memory::Nothing)?;
        let Some([x, y, turn]) = poses.into_iter().next().flatten() else {
            continue;
        };
        let [across, down] = if arm == [0.0; 2] {
            arm
        } else {
            super::fasten::turned(arm, turn)
        };
        *end = Some(layout.units.on_frame([x + across, y + down]));
    }
    Ok(ends)
}

/// Что стоит вместо записи до отпускания тела.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Memory {
    /// Место, с которого его отпустили.
    Rest,
    /// Ничего: берут первую запись после отпускания.
    Nothing,
}

type Pose = [f32; 3];

/// Где тела стояли в названные моменты. `None` — ни одного шага ещё нет.
fn poses_of(
    course: &Course,
    gpu: &Gpu,
    asked: &[(Bearer, Time)],
    memory: Memory,
) -> Result<Vec<Option<Pose>>, AnswerError> {
    /// Одна сторона шага: запись на ленте или место до отпускания.
    enum Side {
        Told(usize),
        Rest(Pose),
    }
    let mut reels: Vec<(Reel, usize, usize)> = Vec::new();
    let mut sides = Vec::with_capacity(asked.len());
    {
        let progress = course.progress();
        let mut side = |progress: &Progress, bearer: &Bearer, step: i64| {
            let first = progress.layout()?.first;
            if step - first < i64::from(bearer.released) {
                match memory {
                    Memory::Rest => return Some(Side::Rest(bearer.rest)),
                    Memory::Nothing => {
                        let (reel, place) = progress.place_after(step + 1)?;
                        reels.push((reel, place, bearer.body));
                        return Some(Side::Told(reels.len() - 1));
                    }
                }
            }
            let (reel, place) = progress.place_after(step)?;
            reels.push((reel, place, bearer.body));
            Some(Side::Told(reels.len() - 1))
        };
        for (bearer, at) in asked {
            let (step, part) = step_at(*at);
            let before = side(&progress, bearer, step - 1);
            let after = side(&progress, bearer, step);
            sides.push(before.zip(after).map(|sides| (sides, part)));
        }
    }
    let picks: Vec<Pick<'_>> = reels
        .iter()
        .map(|(reel, step, body)| Pick {
            reel,
            step: *step,
            body: *body,
        })
        .collect();
    let told = pick(gpu, &picks)?;
    let place = |side: Side| match side {
        Side::Rest(pose) => pose,
        Side::Told(number) => {
            let [x, y, turn, _] = told[number];
            [x, y, turn]
        }
    };
    let poses = sides.into_iter().map(|sides| {
        let ((before, after), part) = sides?;
        let (before, after) = (place(before), place(after));
        Some(std::array::from_fn(|axis| {
            before[axis] + (after[axis] - before[axis]) * part
        }))
    });
    Ok(poses.collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::project::{ClipSpec, Project, TrackKind};
    use crate::test_support::DirectEdits;

    fn question(at: Time) -> Question {
        let mut project = Project::new(Default::default());
        let track = project.add_track(TrackKind::Text, "T");
        let range = crate::model::time::TimeRange::new(Time::ZERO, Time::from_ticks(1000)).unwrap();
        let clip = project
            .add_clip(track, ClipSpec::text("T", "o", range))
            .unwrap();
        Question {
            clip,
            topic: Topic::Way,
            moments: vec![at],
        }
    }

    /// Пока на вопрос отвечают, он не новый: иначе окно, спрашивающее каждый кадр, заказало бы ту же работу дважды.
    #[test]
    fn a_question_in_work_is_not_asked_again() {
        let answers = Answers::default();
        let [own, other] = [0, 5].map(|at| question(Time::from_ticks(at)));
        let is_new = |question: &Question| answers.ask(question.clone()).1;
        assert!(is_new(&own) && !is_new(&own));
        assert_eq!(answers.take_asked(), std::slice::from_ref(&own));
        assert!(!is_new(&own), "на него уже отвечают");
        assert!(is_new(&other), "а о другом моменте спросить можно");

        // Окончательный ответ вопрос закрывает, неокончательный разрешает уточнить.
        answers.put(own.clone(), (Answer::Nothing, 0), false);
        assert!(is_new(&own));
        answers.take_asked();
        answers.put(own.clone(), (Answer::Nothing, 0), true);
        assert!(!is_new(&own));
    }

    /// Точным назван только окончательный ответ на этот самый вопрос: ответ о прошлом кадре и ответ недосчитанного мира
    /// годятся лишь показать.
    #[test]
    fn an_answer_about_another_moment_is_only_rough() {
        let answers = Answers::default();
        let [own, next] = [0, 5].map(|at| question(Time::from_ticks(at)));
        let told = |question: &Question| match answers.ask(question.clone()).0 {
            Told::Exact(_) => "exact",
            Told::Rough(_) => "rough",
            Told::NotReady => "not ready",
        };
        assert_eq!(told(&own), "not ready");
        answers.put(own.clone(), (Answer::Nothing, 0), false);
        assert_eq!(told(&own), "rough", "мир ещё не досчитан");
        answers.put(own.clone(), (Answer::Nothing, 0), true);
        assert_eq!(told(&own), "exact");
        assert_eq!(told(&next), "rough", "спросили уже о другом кадре");
    }

    /// Ошибка вопрос не теряет: его зададут снова.
    #[test]
    fn a_failed_question_can_be_asked_again() {
        let answers = Answers::default();
        let own = question(Time::ZERO);
        answers.ask(own.clone());
        answers.take_asked();
        answers.finish_work();
        assert!(answers.ask(own).1);
    }
    /// Падение начали считать заново: прежнего ответа больше нет, и опоздавший ответ о прежнем его места не занимает. Вопрос при этом не потерян.
    #[test]
    fn a_former_count_answers_nothing() {
        let answers = Answers::default();
        let own = question(Time::ZERO);
        answers.put(own.clone(), (Answer::Nothing, 0), true);
        answers.starts_again(1);
        assert!(matches!(answers.ask(own.clone()).0, Told::NotReady));
        assert_eq!(answers.take_asked(), std::slice::from_ref(&own));
        answers.starts_again(2);
        assert!(!answers.put(own.clone(), (Answer::Nothing, 1), true));
        answers.finish_work();
        let (answer, is_new) = answers.ask(own.clone());
        assert!(matches!(answer, Told::NotReady) && !is_new, "вопрос ждёт");
        assert!(answers.put(own.clone(), (Answer::Nothing, 2), true));
        assert!(matches!(answers.ask(own).0, Told::Exact(_)));
    }
}
