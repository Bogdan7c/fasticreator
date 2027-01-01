//! Службы отвечают независимо друг от друга: каждая берёт снимок набора, считает и приносит его же со своими ответами. Пока
//! она считала, ответить могла другая. Поэтому из принесённого берут не весь набор, а только то, чем он отличается от снимка.
use super::{
    Hearings, Knowledge,
    world::{KnownWorld, Worlds},
};
use crate::model::{
    ear::HeardSounds,
    project::{Place, Sighted},
    steadiness::SteadyPictures,
};
use std::sync::Arc;

/// Ответы под своими вопросами: нынешние, те, что служба видела, и те, что она принесла.
pub(in crate::model) struct Joining<'a, Question, Answer> {
    pub(in crate::model) now: &'a [(Question, Answer)],
    pub(in crate::model) seen: &'a [(Question, Answer)],
    pub(in crate::model) told: &'a [(Question, Answer)],
}

impl<Question: Clone + PartialEq, Answer: Clone> Joining<'_, Question, Answer> {
    /// Нынешние ответы вместе с новостями службы. Свежие лежат в конце. То, что служба убрала, уходит, если другая не успела
    /// ответить на тот же вопрос заново. `None` — нового она не сказала ничего.
    pub(in crate::model) fn joined(
        &self,
        is_same: impl Fn(&Answer, &Answer) -> bool,
    ) -> Option<Vec<(Question, Answer)>> {
        fn find<'b, Question: PartialEq, Answer>(
            among: &'b [(Question, Answer)],
            question: &Question,
        ) -> Option<&'b Answer> {
            let mut among = among.iter();
            let found = among.find(|(known, _)| known == question)?;
            Some(&found.1)
        }
        let is_known = |question: &Question, answer: &Answer| {
            find(self.seen, question).is_some_and(|seen| is_same(seen, answer))
        };
        let news = self.told.iter();
        let news: Vec<_> = news
            .filter(|(question, answer)| !is_known(question, answer))
            .collect();
        let stays = |(question, answer): &&(Question, Answer)| {
            let is_replaced = news.iter().any(|(told, _)| told == question);
            let is_dropped = find(self.told, question).is_none() && is_known(question, answer);
            !is_replaced && !is_dropped
        };
        let kept: Vec<_> = self.now.iter().filter(stays).collect();
        if news.is_empty() && kept.len() == self.now.len() {
            return None;
        }
        Some(kept.into_iter().chain(news).cloned().collect())
    }
}

/// Одна часть набора после ответа службы. Если за это время её не трогал никто другой, берут ту самую, что служба принесла:
/// посчитанное по ней дальше сверяет себя именно с ней.
fn part_after<Part: Clone + PartialEq>(
    [now, seen, told]: [&Part; 3],
    join: impl FnOnce(&Part, &Part, &Part) -> Option<Part>,
) -> Part {
    if told == seen {
        return now.clone();
    }
    match join(now, seen, told) {
        None => now.clone(),
        Some(_) if now == seen => told.clone(),
        Some(joined) => joined,
    }
}

impl Knowledge {
    /// Этот набор вместе с тем, что выяснила служба: она смотрела на `seen`, а принесла `told`. Версия у него следующая, даже
    /// если служба считала от давнего снимка: двух разных наборов с одним номером не бывает.
    #[must_use]
    pub fn joined_by(&self, seen: &Self, told: &Self) -> Self {
        let steady = [&self.steady, &seen.steady, &told.steady];
        let steady = part_after(steady, SteadyPictures::joined_by);
        let heard = [&self.heard, &seen.heard, &told.heard];
        let heard = part_after(heard, HeardSounds::joined_by);
        let worlds = self.worlds.joined_by(&seen.worlds, &told.worlds);
        let is_heard_anew = heard != self.heard;
        if !is_heard_anew && steady == self.steady && worlds.is_same(&self.worlds) {
            return self.clone();
        }
        Self {
            revision: self.revision.advanced(),
            steady,
            // Документы под прежним звуком готовыми уже не назвать.
            hearings: if is_heard_anew {
                Hearings::default()
            } else {
                self.hearings.clone()
            },
            heard,
            worlds,
            reading: self.reading.clone(),
            layouts: self.layouts.clone(),
            sighted: Sighted::default(),
        }
    }
}

type Placed = (Place, Arc<KnownWorld>);

impl Worlds {
    fn joined_by(&self, seen: &Self, told: &Self) -> Self {
        // Набор без падений служба не приносит: его заводят на месте, чтобы померить содержимое.
        if matches!(self, Self::Released) || matches!(told, Self::Released) {
            return told.clone();
        }
        let placed = |worlds: &Self| -> Vec<Placed> {
            let worlds = worlds.known().iter();
            worlds
                .map(|world| (world.made_of.place(), Arc::clone(world)))
                .collect()
        };
        let [now, seen, told] = [self, seen, told].map(placed);
        let joining = Joining {
            now: &now,
            seen: &seen,
            told: &told,
        };
        joining.joined(Arc::ptr_eq).map_or_else(
            || self.clone(),
            |joined| Self::Known(joined.into_iter().map(|(_, world)| world).collect()),
        )
    }

    fn is_same(&self, other: &Self) -> bool {
        let (own, other) = (self.known(), other.known());
        own.len() == other.len()
            && own
                .iter()
                .zip(other)
                .all(|(own, other)| Arc::ptr_eq(own, other))
    }
}
