//! Ответы о чужих клипах: где стоит тот, за кого держится этот.
//!
//! Место соседа нужно и ряду, и тому, кто на нём едет, и каждому из них — место следующего. Спрашивай каждый заново, цепочка из двух десятков клипов
//! считалась бы секундами. Поэтому чужой клип помнит свои последние ответы: он неизменен, и ответ на тот же вопрос будет тем же. Меняется один только расчёт
//! физики, который ещё идёт: кто от него зависит, тот помнит ответ, лишь пока отвечает на один вопрос.
//!
//! И считают их не вызовом в вызове, а по списку: цепочка из тысячи клипов не должна кончить стек. Понадобился ответ, которого ещё нет, — на его место ставят
//! заглушку, записывают вопрос и, когда он готов, считают заново.
use super::Stage;
use crate::model::{
    clip_style::ClipStyle,
    motion::{self, PosedLook},
    project::{LaidArea, standing},
    ruler,
    time::Time,
};
use projection::Projection;
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// О чём спрашивают.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum About {
    /// Вид на экране без появления и ухода.
    Style,
    /// Вид вместе со всеми движениями.
    Look,
    /// Поверхность, на которой он лежит.
    Laid,
    /// Место в ряду, пока его никто не несёт.
    InLine,
    /// Рамка того, что нарисовано, в его собственных точках.
    Drawn,
}

#[derive(Clone)]
enum Answer {
    Style(Box<ClipStyle>),
    Look(Box<PosedLook>),
    Laid(Projection),
    Area(Option<LaidArea>),
}

impl About {
    fn answer(self, stage: &Stage, at: Time) -> Answer {
        let (clip, sights) = (&stage.clip, &stage.sights);
        match self {
            Self::Style => Answer::Style(Box::new(clip.shown_style_at(at, sights))),
            Self::Look => Answer::Look(Box::new(clip.posed_look_at(at, sights))),
            Self::Laid => Answer::Laid(clip.laid_at(at, sights)),
            Self::InLine => Answer::Area(clip.area_in_line(at, sights)),
            Self::Drawn => Answer::Area(ruler::drawn_area(clip, at, sights)),
        }
    }

    /// Что ответить, пока ответа нет: с ним досчитают до конца, увидят, чего ещё не хватает, и посчитают заново.
    fn meanwhile(self) -> Answer {
        match self {
            Self::Style => Answer::Style(Box::default()),
            Self::Look => Answer::Look(Box::new(resting())),
            Self::Laid => Answer::Laid(Projection::STILL),
            Self::InLine | Self::Drawn => Answer::Area(None),
        }
    }
}

/// Сколько последних ответов помнит клип: видов ответа пять, а моментов рядом бывает несколько — кадр, края смаза, щелчок по прошлому кадру. Мало — посчитают
/// лишний раз, а на ответ это не влияет, поэтому не настройка.
const KEPT: usize = 24;

/// Последние ответы одного клипа, свежие в конце.
#[derive(Default)]
pub(super) struct Recent(Mutex<VecDeque<(Time, About, Answer)>>);

impl Recent {
    fn answers(&self) -> MutexGuard<'_, VecDeque<(Time, About, Answer)>> {
        // Сорвавшийся расчёт записать ничего не успевает, и список остаётся целым.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn get(&self, at: Time, about: About) -> Option<Answer> {
        let answers = self.answers();
        let known = answers
            .iter()
            .rev()
            .find(|(moment, kind, _)| *moment == at && *kind == about);
        known.map(|(_, _, answer)| answer.clone())
    }

    fn keep(&self, at: Time, about: About, answer: Answer) {
        let mut answers = self.answers();
        if answers.len() == KEPT {
            answers.pop_front();
        }
        answers.push_back((at, about, answer));
    }
}

/// Один вопрос: о ком, когда и что.
#[derive(Clone)]
struct Question {
    stage: Arc<Stage>,
    at: Time,
    about: About,
}

/// Клип узнают по месту в памяти: пока ищут ответ, он никуда не денется.
type Key = (*const Stage, Time, About);

impl Question {
    fn key(&self) -> Key {
        (Arc::as_ptr(&self.stage), self.at, self.about)
    }

    /// Ответ, который клип уже давал. Место, зависящее от незаконченного расчёта, завтра может быть другим.
    fn recent(&self) -> Option<Answer> {
        if self.stage.sights.leaning.is_some() {
            return None;
        }
        self.stage.recent.get(self.at, self.about)
    }

    fn answer(&self) -> Answer {
        // Кто ждёт снаружи, на ответ влиять не должен: он у всех один.
        standing::ask_apart(|| self.about.answer(&self.stage, self.at))
    }
}

/// Ответы, которых ждёт один вопрос.
#[derive(Default)]
struct Waiting {
    known: HashMap<Key, Answer>,
    /// Чего не хватило тому, кто считается сейчас.
    missing: Vec<Question>,
    is_open: bool,
    /// Сколько раз считали: по этому видно, что цепочка растёт ровно.
    #[cfg(test)]
    counted: usize,
}

thread_local! {
    static WAITING: RefCell<Waiting> = RefCell::new(Waiting::default());
}

/// Забывает ответы, даже если расчёт сорвался: потом на этом месте памяти будет уже другой клип.
struct Closing;

impl Drop for Closing {
    fn drop(&mut self) {
        WAITING.with_borrow_mut(|waiting| {
            waiting.known.clear();
            waiting.missing.clear();
            waiting.is_open = false;
        });
    }
}

fn ask(stage: &Arc<Stage>, at: Time, about: About) -> Answer {
    let first = Question {
        stage: Arc::clone(stage),
        at,
        about,
    };
    if let Some(known) = first.recent() {
        return known;
    }
    let is_open = WAITING.with_borrow_mut(|waiting| {
        if !waiting.is_open {
            waiting.is_open = true;
            return Err(());
        }
        let known = waiting.known.get(&first.key()).cloned();
        Ok(known.unwrap_or_else(|| {
            waiting.missing.push(first.clone());
            about.meanwhile()
        }))
    });
    is_open.unwrap_or_else(|()| {
        let _closing = Closing;
        find_out(first)
    })
}

/// Считает ответ и все, без которых его не сосчитать.
fn find_out(first: Question) -> Answer {
    let mut left = vec![first.clone()];
    while let Some(question) = left.last().cloned() {
        let key = question.key();
        // Того же ждали двое, и второму считать уже нечего.
        if WAITING.with_borrow(|waiting| waiting.known.contains_key(&key)) {
            left.pop();
            continue;
        }
        let answer = question.answer();
        let missing = WAITING.with_borrow_mut(|waiting| {
            #[cfg(test)]
            {
                waiting.counted += 1;
            }
            std::mem::take(&mut waiting.missing)
        });
        if !missing.is_empty() {
            left.extend(missing);
            continue;
        }
        left.pop();
        let recent = &question.stage.recent;
        recent.keep(question.at, question.about, answer.clone());
        WAITING.with_borrow_mut(|waiting| waiting.known.insert(key, answer));
    }
    let known = WAITING.with_borrow_mut(|waiting| waiting.known.remove(&first.key()));
    known.unwrap_or_else(|| first.about.meanwhile())
}

/// Вопросы о чужом клипе. О себе самом клип спрашивает без посредников.
impl Stage {
    pub(in crate::model) fn style_at(self: &Arc<Self>, at: Time) -> ClipStyle {
        match ask(self, at, About::Style) {
            Answer::Style(style) => *style,
            Answer::Look(_) | Answer::Laid(_) | Answer::Area(_) => ClipStyle::default(),
        }
    }

    pub(super) fn look_at(self: &Arc<Self>, at: Time) -> PosedLook {
        match ask(self, at, About::Look) {
            Answer::Look(look) => *look,
            Answer::Style(_) | Answer::Laid(_) | Answer::Area(_) => resting(),
        }
    }

    pub(super) fn laid_at(self: &Arc<Self>, at: Time) -> Projection {
        match ask(self, at, About::Laid) {
            Answer::Laid(laid) => laid,
            Answer::Style(_) | Answer::Look(_) | Answer::Area(_) => Projection::STILL,
        }
    }

    pub(in crate::model) fn in_line_at(self: &Arc<Self>, at: Time) -> Option<LaidArea> {
        ask(self, at, About::InLine).area()
    }

    pub(in crate::model) fn drawn_at(self: &Arc<Self>, at: Time) -> Option<LaidArea> {
        ask(self, at, About::Drawn).area()
    }
}

impl Answer {
    fn area(self) -> Option<LaidArea> {
        match self {
            Self::Area(area) => area,
            Self::Style(_) | Self::Look(_) | Self::Laid(_) => None,
        }
    }
}

/// Вид клипа, которого никто не двигал.
fn resting() -> PosedLook {
    PosedLook::new(ClipStyle::default(), motion::Pose::REST)
}

/// Сколько раз с прошлого вопроса считали место чужого клипа.
#[cfg(test)]
pub(crate) fn counted() -> usize {
    WAITING.with_borrow_mut(|waiting| std::mem::take(&mut waiting.counted))
}
