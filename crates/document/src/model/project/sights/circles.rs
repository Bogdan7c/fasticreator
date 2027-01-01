//! Кто чьё место ждёт: вопросы клипов друг к другу и круги, которые из них выходят.
//!
//! Круг рвут один раз на весь монтаж и для всех одинаково: в каком бы порядке ни спрашивали, клип стоит в одном месте. Отпускают по очереди, пока круг не
//! исчезнет. Сначала ряды: верёвка, которая держит плашку, держит её и дальше, а плашка, вставшая рядом с верёвкой, остаётся, где её поставили. Потом
//! родителей: титр едет за предметом на съёмке, а съёмка, которую отдали этому же титру, стоит. Не помогло — отпускают всё, чем держится круг.
use super::needs::{Around, Need, Question, Tie};
use crate::model::{
    ids::ClipId,
    project::{knots::Knots, leaning::Aspect},
};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque, hash_map::Entry};

/// Чем клип поступается, чтобы круга не стало, по порядку.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Release {
    /// Местом в ряду: он стоит, как его поставили.
    Row,
    /// Родителем: тот его больше не везёт.
    Parent,
}

impl Release {
    const IN_ORDER: [Self; 2] = [Self::Row, Self::Parent];

    const fn suits(self, question: Question) -> bool {
        matches!(
            (self, question.aspect),
            (Self::Row, Aspect::Place) | (Self::Parent, Aspect::Ride)
        )
    }

    const fn frees_from(self, need: &Need) -> bool {
        match self {
            Self::Row => true,
            Self::Parent => matches!(need, Need::Others(Tie::Parent, _)),
        }
    }
}

/// Вопросы, без которых клипы не поставить на место, и то, какие из них остаются без ответа.
#[derive(Default)]
pub(super) struct Questions {
    needs: HashMap<Question, Vec<Need>>,
    /// Чем поступились ради того, чтобы круга не стало.
    released: HashMap<Question, Release>,
    /// Вопросы, которые и после этого ждут друг друга.
    knots: Knots<Question>,
    /// Круги, какими они были, пока их не разорвали.
    found: Knots<Question>,
}

impl Questions {
    /// Узнаёт всё, без чего не ответить на `asked`. Ответ о круге не зависит от того, с какого клипа начали: круг виден весь, стоит задеть любой его
    /// вопрос.
    pub(super) fn learn(&mut self, around: &Around<'_>, asked: impl Iterator<Item = Question>) {
        let mut waiting: Vec<Question> = asked.collect();
        let mut new: Vec<Question> = Vec::new();
        while let Some(question) = waiting.pop() {
            if let Entry::Vacant(place) = self.needs.entry(question) {
                let own = around.needs_of(question);
                waiting.extend(own.iter().flat_map(|need| need.questions(question)));
                place.insert(own);
                new.push(question);
            }
        }
        // Вопросы, известные раньше, ведут только к известным же, и новый круг целиком лежит среди новых.
        let is_new: HashSet<Question> = new.iter().copied().collect();
        let next = |all: &Self, own| all.next(own).filter(|own| is_new.contains(own)).collect();
        let found = Knots::from(new, |own| next(self, own));
        let mut knots = found.clone();
        for release in Release::IN_ORDER {
            let given_up = knots.questions().filter(|own| release.suits(*own));
            self.released.extend(given_up.map(|own| (own, release)));
            knots = Knots::from(knots.questions(), |own| next(self, own));
        }
        self.knots.join(knots);
        self.found.join(found);
    }

    /// Что нужно знать, чтобы ответить. Без того, чем поступились.
    pub(super) fn needs(&self, question: Question) -> impl Iterator<Item = &Need> {
        let released = self.released.get(&question);
        let needs = self.needs.get(&question).into_iter().flatten();
        needs.filter(move |need| !released.is_some_and(|own| own.frees_from(need)))
    }

    /// Останется ли вопрос `next`, который задаёт `question`, без ответа.
    pub(super) fn is_cut(&self, question: Question, next: Question) -> bool {
        self.knots.are_one(question, next)
    }

    fn next(&self, question: Question) -> impl Iterator<Item = Question> + '_ {
        let needs = self.needs(question);
        needs.flat_map(move |need| need.questions(question))
    }

    /// Кратчайший круг, по которому клип ждёт своего же места: клипы по порядку вопросов. `None` — круга нет.
    pub(super) fn circle_of(&self, clip: ClipId) -> Option<Vec<ClipId>> {
        let own = self.found.questions().filter(|own| own.clip == clip);
        // Порядок в таблице случайный, а ответ обязан быть одним и тем же.
        let own: BTreeSet<Question> = own.collect();
        let circles = own.into_iter().filter_map(|own| self.way_back(own));
        circles.min_by_key(Vec::len)
    }

    fn way_back(&self, from: Question) -> Option<Vec<ClipId>> {
        let next = |question: Question| {
            let needs = self.needs.get(&question).into_iter().flatten();
            let next = needs.flat_map(move |need| need.questions(question));
            next.filter(move |next| self.found.are_one(question, *next))
        };
        let mut came: HashMap<Question, Question> = HashMap::new();
        let mut waiting = VecDeque::from([from]);
        while let Some(question) = waiting.pop_front() {
            for asked in next(question) {
                if asked == from {
                    return Some(clips_on_the_way(&came, question));
                }
                if let Entry::Vacant(place) = came.entry(asked) {
                    place.insert(question);
                    waiting.push_back(asked);
                }
            }
        }
        None
    }
}

/// Клипы от начала пути до вопроса `last`. `came` — откуда к какому вопросу пришли.
fn clips_on_the_way(came: &HashMap<Question, Question>, last: Question) -> Vec<ClipId> {
    let way = std::iter::successors(Some(last), |own| came.get(own).copied());
    let mut way: Vec<ClipId> = way.map(|own| own.clip).collect();
    way.reverse();
    let mut seen = HashSet::new();
    way.retain(|clip| seen.insert(*clip));
    way
}
