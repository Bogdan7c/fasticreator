//! Вопросы владельцу от одного клиента и его недавние ответы.
use super::Need;
use crate::owner::Answer;
use protocol::QuestionId;
use std::time::Duration;

#[derive(Default)]
pub(crate) struct Questions(Vec<Entry>);

struct Entry {
    need: Need,
    until: Duration,
    stage: Stage,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Waiting(QuestionId),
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

    pub fn ask(&mut self, id: QuestionId, need: Need, until: Duration) {
        self.0.push(Entry {
            need,
            until,
            stage: Stage::Waiting(id),
        });
    }

    /// Отвечает, ждал ли кто-нибудь этого ответа: на вопрос могли уже ответить, или срок вышел.
    pub fn answer(
        &mut self,
        id: QuestionId,
        answer: Answer,
        now: Duration,
        kept: Duration,
    ) -> bool {
        let waiting = self
            .0
            .iter_mut()
            .find(|entry| entry.stage == Stage::Waiting(id) && entry.until > now);
        let Some(entry) = waiting else {
            return false;
        };
        (entry.stage, entry.until) = match answer {
            Answer::Once => (Stage::Once, now.saturating_add(kept)),
            Answer::For(time) => (Stage::ForNow, now.saturating_add(time)),
            Answer::No => (Stage::Refused, now.saturating_add(kept)),
        };
        true
    }

    pub fn waiting(&self, now: Duration) -> impl Iterator<Item = (QuestionId, &Need, Duration)> {
        let in_time = self.0.iter().filter(move |entry| entry.until > now);
        in_time.filter_map(|entry| match entry.stage {
            Stage::Waiting(id) => Some((id, &entry.need, entry.until)),
            _ => None,
        })
    }

    /// Забывает просроченное и отдаёт вопросы, на которые так и не ответили.
    pub fn drop_overdue(&mut self, now: Duration) -> Vec<QuestionId> {
        self.remove_where(|entry| entry.until <= now)
    }

    /// Забывает всё, вместе с разрешениями.
    pub fn clear(&mut self) -> Vec<QuestionId> {
        self.remove_where(|_| true)
    }

    fn remove_where(&mut self, goes: impl Fn(&Entry) -> bool) -> Vec<QuestionId> {
        let mut unanswered = Vec::new();
        self.0.retain(|entry| {
            let stays = !goes(entry);
            if let (false, Stage::Waiting(id)) = (stays, entry.stage) {
                unanswered.push(id);
            }
            stays
        });
        unanswered
    }

    pub fn next_deadline(&self) -> Option<Duration> {
        self.0.iter().map(|entry| entry.until).min()
    }
}

impl Entry {
    fn found(&self) -> Found {
        match self.stage {
            Stage::Waiting(id) => Found::Waiting {
                id,
                until: self.until,
            },
            Stage::Once => Found::AllowedOnce,
            Stage::ForNow => Found::AllowedForNow,
            Stage::Refused => Found::Refused,
        }
    }
}
