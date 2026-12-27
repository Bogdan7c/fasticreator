//! Вопросы владельцу от одного клиента и его недавние ответы.
use super::Need;
use crate::owner::Answer;
use protocol::QuestionId;
use std::time::Duration;

#[derive(Default)]
pub(crate) struct Questions(Vec<Entry>);

struct Entry {
    id: QuestionId,
    need: Need,
    until: Duration,
    stage: Stage,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Waiting,
    /// Разрешено один раз и ещё не использовано.
    Once,
    ForNow,
    Refused,
}

pub(crate) enum Found {
    Nothing,
    Waiting { id: QuestionId, until: Duration },
    AllowedOnce,
    AllowedForNow,
    Refused,
}

/// Забытое, о котором клиенту надо сказать. Конец отказа сюда не входит: он ничего не отнимает.
pub(crate) enum Closed {
    /// Ответа так и не было.
    Unanswered(QuestionId),
    /// Было разрешено, больше нет.
    Ended(QuestionId),
}

impl Questions {
    /// Что владелец уже сказал о таком действии.
    pub fn look(&self, need: &Need, now: Duration) -> Found {
        self.find(need, now)
            .map_or(Found::Nothing, |index| self.0[index].found())
    }

    /// То же, но разрешение «один раз» на этом заканчивается.
    pub fn take(&mut self, need: &Need, now: Duration) -> Found {
        let Some(index) = self.find(need, now) else {
            return Found::Nothing;
        };
        let found = self.0[index].found();
        if self.0[index].stage == Stage::Once {
            self.0.remove(index);
        }
        found
    }

    fn find(&self, need: &Need, now: Duration) -> Option<usize> {
        let fits = |entry: &Entry| entry.until > now && need.is_answered_by(&entry.need);
        self.0.iter().position(fits)
    }

    /// На что владелец разрешил смотреть и дальше, не спрашивая.
    pub fn lasting(&self, now: Duration) -> impl Iterator<Item = &Need> {
        let lasting = self.0.iter();
        let lasting =
            lasting.filter(move |entry| entry.stage == Stage::ForNow && entry.until > now);
        lasting.map(|entry| &entry.need)
    }

    pub fn ask(&mut self, id: QuestionId, need: Need, until: Duration) {
        self.0.push(Entry {
            id,
            need,
            until,
            stage: Stage::Waiting,
        });
    }

    /// Записывает ответ и говорит, сколько он действует. `None` — здесь его никто не ждал: на вопрос могли уже
    /// ответить, или срок вышел.
    pub fn answer(
        &mut self,
        id: QuestionId,
        answer: Answer,
        now: Duration,
        kept: Duration,
    ) -> Option<Duration> {
        let entry = self
            .0
            .iter_mut()
            .find(|entry| entry.id == id && entry.stage == Stage::Waiting && entry.until > now)?;
        let (stage, lasts) = match answer {
            Answer::Once => (Stage::Once, kept),
            Answer::For(time) => (Stage::ForNow, time),
            Answer::No => (Stage::Refused, kept),
        };
        entry.stage = stage;
        entry.until = now.saturating_add(lasts);
        Some(lasts)
    }

    pub fn waiting(&self, now: Duration) -> impl Iterator<Item = (QuestionId, &Need, Duration)> {
        let waiting = self.0.iter();
        let waiting =
            waiting.filter(move |entry| entry.stage == Stage::Waiting && entry.until > now);
        waiting.map(|entry| (entry.id, &entry.need, entry.until))
    }

    pub fn drop_overdue(&mut self, now: Duration) -> Vec<Closed> {
        self.remove_where(|entry| entry.until <= now)
    }

    /// Забывает всё, вместе с разрешениями.
    pub fn clear(&mut self) -> Vec<Closed> {
        self.remove_where(|_| true)
    }

    fn remove_where(&mut self, goes: impl Fn(&Entry) -> bool) -> Vec<Closed> {
        let gone = self.0.extract_if(.., |entry| goes(entry));
        gone.filter_map(|entry| match entry.stage {
            Stage::Waiting => Some(Closed::Unanswered(entry.id)),
            Stage::Once | Stage::ForNow => Some(Closed::Ended(entry.id)),
            Stage::Refused => None,
        })
        .collect()
    }

    pub fn next_deadline(&self) -> Option<Duration> {
        self.0.iter().map(|entry| entry.until).min()
    }
}

impl Entry {
    fn found(&self) -> Found {
        match self.stage {
            Stage::Waiting => Found::Waiting {
                id: self.id,
                until: self.until,
            },
            Stage::Once => Found::AllowedOnce,
            Stage::ForNow => Found::AllowedForNow,
            Stage::Refused => Found::Refused,
        }
    }
}
