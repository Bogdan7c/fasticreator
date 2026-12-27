//! Что из событий видно клиенту. Решают право и вид поля, а не поиск по тексту.
use super::Posted;
use crate::{
    jobs::JobView,
    rights::{Found, Need, Permit, Questions, Rights, Spending},
    time::Now,
};
use protocol::{
    ClientId, Decision, Event, EventBody, Job, JobState, Refusal, Right, Topic, VariantId,
};
use std::sync::Arc;

/// Клиент глазами проверки: кто он и что ему можно в этот миг.
pub(crate) struct Eyes<'a> {
    pub client: ClientId,
    pub is_owner: bool,
    pub rights: &'a Rights,
    pub questions: &'a Questions,
    pub now: Now,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sight {
    Hidden,
    /// Что произошло, но без названий, путей и текстов.
    WithoutContent,
    Full,
}

impl Eyes<'_> {
    fn sight(&self, posted: &Posted) -> Sight {
        let event = &*posted.event;
        let extra = posted.also_needs.is_none_or(|right| self.sees(right, None));
        if !extra {
            return Sight::Hidden;
        }
        match &event.body {
            EventBody::Edited { variant, .. }
            | EventBody::Undone { variant, .. }
            | EventBody::Saved { variant, .. } => {
                self.project(Some(*variant), event.client == Some(self.client))
            }
            EventBody::VariantsChanged | EventBody::Playback { .. } => self.project(None, false),
            EventBody::Job { job } => self.job_sight(job, posted.permit.as_ref()),
            EventBody::Frame { variant, .. } => {
                self.whole_if(self.sees(Right::ReadTelemetry, Some(*variant)))
            }
            EventBody::Diagnostic { .. } => self.whole_if(self.sees(Right::ReadTelemetry, None)),
            body => self.whole_if(self.is_owner || self.is_personal(event, body)),
        }
    }

    /// Класть ли событие в его очередь. Чего видеть нельзя, того нет и там: иначе переполнение выдало бы чужую
    /// работу.
    pub fn is_for_him(&self, posted: &Posted, topics: &[Topic]) -> bool {
        let event = &*posted.event;
        (topics.contains(&event.body.topic()) || self.is_addressed(event))
            && self.sight(posted) != Sight::Hidden
    }

    /// О самом клиенте: приходит ему, на какие бы темы он ни подписался.
    fn is_addressed(&self, event: &Event) -> bool {
        match &event.body {
            EventBody::RightsChanged { of, .. } => *of == self.client,
            EventBody::Asked { question } => question.client == self.client,
            EventBody::Answered { to, .. } => *to == self.client,
            _ => false,
        }
    }

    fn is_personal(&self, event: &Event, body: &EventBody) -> bool {
        match body {
            EventBody::ClientJoined { .. } | EventBody::ClientLeft | EventBody::Refused { .. } => {
                event.client == Some(self.client)
            }
            // Незнакомый вид события не показывают никому, кроме владельца.
            _ => self.is_addressed(event),
        }
    }

    pub fn view(&self, posted: &Posted) -> Option<Arc<Event>> {
        match self.sight(posted) {
            Sight::Hidden => None,
            Sight::Full => Some(Arc::clone(&posted.event)),
            Sight::WithoutContent => Some(Arc::new(without_content(&posted.event))),
        }
    }

    pub fn job(&self, told: JobView) -> Option<Job> {
        match self.job_sight(&told.job, told.permit.as_ref()) {
            Sight::Hidden => None,
            Sight::Full => Some(told.job),
            Sight::WithoutContent => Some(job_without_content(&told.job)),
        }
    }

    fn job_sight(&self, job: &Job, permit: Option<&Permit>) -> Sight {
        if job.owner != Some(self.client) {
            return self.project(job.input.map(|input| input.variant), false);
        }
        let still_permitted =
            permit.is_none_or(|permit| self.rights.honours(permit, self.now.unix_seconds).is_ok());
        if still_permitted {
            Sight::Full
        } else {
            Sight::WithoutContent
        }
    }

    /// Темы, из которых клиент сейчас ничего не увидит, кроме своего.
    pub fn closed_topics(&self, topics: &[Topic]) -> Vec<Topic> {
        let is_closed = |topic: &&Topic| match topic {
            Topic::Document | Topic::Jobs | Topic::Playback => !self.sees(Right::ReadProject, None),
            Topic::Frames | Topic::Diagnostics => !self.sees(Right::ReadTelemetry, None),
            _ => !self.is_owner,
        };
        topics.iter().filter(is_closed).copied().collect()
    }

    fn project(&self, variant: Option<VariantId>, is_own: bool) -> Sight {
        if !self.sees(Right::ReadProject, variant) {
            Sight::Hidden
        } else if is_own || self.sees(Right::ReadContent, variant) {
            Sight::Full
        } else {
            Sight::WithoutContent
        }
    }

    fn whole_if(&self, is_seen: bool) -> Sight {
        if is_seen { Sight::Full } else { Sight::Hidden }
    }

    /// Новость без варианта видна тому, кому открыт хоть один.
    fn sees(&self, right: Right, variant: Option<VariantId>) -> bool {
        if variant.is_none() && self.rights.allows_somewhere(right, self.now.unix_seconds) {
            return true;
        }
        let need = Need {
            variant,
            ..Need::new(right)
        };
        let verdict = self
            .rights
            .judge(&need, self.now.unix_seconds, &Spending::default());
        match verdict.decision {
            Decision::Allow => true,
            Decision::Deny => false,
            // Поток событий владельца не спрашивает: разрешение «один раз» его не открывает.
            Decision::Ask => matches!(
                self.questions.look(&need, self.now.running),
                Found::AllowedForNow
            ),
        }
    }
}

fn without_content(event: &Event) -> Event {
    let mut bare = event.clone();
    match &mut bare.body {
        EventBody::Edited { label, .. } => label.clear(),
        EventBody::Job { job } => **job = job_without_content(job),
        _ => {}
    }
    bare
}

/// Ответ работы и подробности отказа могут нести пути и названия.
fn job_without_content(job: &Job) -> Job {
    let mut bare = job.clone();
    match &mut bare.state {
        JobState::Done { result } => *result = None,
        JobState::Failed { refusal } => {
            *refusal = Refusal {
                reason: refusal.reason.take(),
                missing_right: refusal.missing_right,
                ..Refusal::new(refusal.code)
            }
        }
        _ => {}
    }
    bare
}
