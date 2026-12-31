//! Что из событий видно клиенту. Решают право и вид поля, а не поиск по тексту.
use super::Posted;
use crate::{
    detail::{Detail, seen_within},
    jobs::JobView,
    rights::{Effective, Found, Need, Permit, Questions, Spending},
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
    pub rights: Effective<'a>,
    pub questions: &'a Questions,
    pub now: Now,
}

/// Событие глазами клиента: само и то, что в нём предстоит спрятать.
pub(crate) struct Seen {
    event: Arc<Event>,
    is_bare: bool,
}

impl Seen {
    pub fn into_event(self) -> Arc<Event> {
        if self.is_bare {
            Arc::new(without_content(&self.event))
        } else {
            self.event
        }
    }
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
        let variant = variant_of(&event.body);
        let extra = posted
            .also_needs
            .is_none_or(|right| self.sees(right, variant));
        if !extra {
            return Sight::Hidden;
        }
        match &event.body {
            EventBody::Edited { .. }
            | EventBody::Undone { .. }
            | EventBody::Reverted { .. }
            | EventBody::VariantsChanged { .. }
            | EventBody::Saved { .. }
            | EventBody::Unsaved { .. } => self.project(variant, event.client == Some(self.client)),
            // Файл у веток один: беда с ним касается и того, кому открыта одна из них.
            EventBody::FileTrouble { .. } => self.project(None, false),
            EventBody::Playback { .. } | EventBody::WindowChanged { .. } => {
                self.whole_if(self.sees(Right::ReadProject, variant))
            }
            EventBody::Job { job } => self.job_sight(job, posted.permit.as_ref()),
            EventBody::Frame { .. } | EventBody::Diagnostic { .. } => {
                self.whole_if(self.sees(Right::ReadTelemetry, variant))
            }
            EventBody::SettingsChanged { .. } => {
                self.whole_if(self.sees(Right::ReadSettings, None))
            }
            // Личность открытого проекта называет уже приветствие, поэтому знать о её перемене вправе каждый.
            EventBody::ProjectRenamed { .. } => Sight::Full,
            // Имена человек придумывал сам, поэтому это содержимое. Полки общие на все проекты: права на один вариант мало.
            EventBody::ShelfChanged { .. } => self.whole_if(self.sees(Right::ReadContent, None)),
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

    /// Его собственное: сделанное им, его работы и сказанное о нём.
    pub fn is_own(&self, event: &Event) -> bool {
        let is_his_job =
            matches!(&event.body, EventBody::Job { job } if job.owner == Some(self.client));
        event.client == Some(self.client) || is_his_job || self.is_addressed(event)
    }

    /// О самом клиенте: приходит ему, на какие бы темы он ни подписался.
    fn is_addressed(&self, event: &Event) -> bool {
        match &event.body {
            EventBody::ProjectRenamed { .. } => true,
            EventBody::RightsChanged { of, .. } => *of == self.client,
            EventBody::Asked { question } => question.client == self.client,
            EventBody::Answered { to, .. }
            | EventBody::AnswerEnded { to, .. }
            | EventBody::GestureLost { to, .. }
            | EventBody::AnswersReady { to, .. } => *to == self.client,
            _ => false,
        }
    }

    fn is_personal(&self, event: &Event, body: &EventBody) -> bool {
        match body {
            EventBody::ClientJoined { .. }
            | EventBody::ClientLeft
            | EventBody::Refused { .. }
            | EventBody::Acted { .. } => event.client == Some(self.client),
            // Незнакомый вид события не показывают никому, кроме владельца.
            _ => self.is_addressed(event),
        }
    }

    pub fn view(&self, posted: &Posted) -> Option<Seen> {
        let sight = self.sight(posted);
        (sight != Sight::Hidden).then(|| Seen {
            event: self.with_values_he_sees(posted),
            is_bare: sight == Sight::WithoutContent,
        })
    }

    /// Когда отказ составляли, клиенту могло быть видно больше, чем сейчас.
    fn with_values_he_sees(&self, posted: &Posted) -> Arc<Event> {
        if let EventBody::Refused { refusal } = &posted.event.body {
            let seen = seen_within(refusal, &posted.shown, |variant| self.detail(variant));
            if !Arc::ptr_eq(&seen, refusal) {
                return Arc::new(Event {
                    number: posted.event.number,
                    client: posted.event.client,
                    operation: posted.event.operation.clone(),
                    body: EventBody::Refused { refusal: seen },
                });
            }
        }
        if let EventBody::Edited {
            from_variant: Some(from),
            ..
        } = &posted.event.body
            && !self.sees(Right::ReadProject, Some(*from))
        {
            // О ветке, которая от него закрыта, он не узнаёт и того, что она есть.
            let mut told = Event::clone(&posted.event);
            if let EventBody::Edited { from_variant, .. } = &mut told.body {
                *from_variant = None;
            }
            return Arc::new(told);
        }
        Arc::clone(&posted.event)
    }

    /// Сколько клиенту сейчас видно в этом варианте.
    pub fn detail(&self, variant: VariantId) -> Detail {
        Detail::allowed(|right| self.sees(right, Some(variant)))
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
            return self.project(variant_of_job(job), false);
        }
        let holds = |permit| self.rights.holds(permit, self.questions, self.now).is_ok();
        let still_permitted = permit.is_none_or(holds);
        if still_permitted {
            Sight::Full
        } else {
            Sight::WithoutContent
        }
    }

    /// Темы, из которых клиент сейчас ничего не увидит, кроме своего.
    pub fn closed_topics(&self, topics: &[Topic]) -> Vec<Topic> {
        let is_closed = |topic: &&Topic| match topic {
            Topic::Document | Topic::Jobs | Topic::Playback => {
                !self.sees_somewhere(Right::ReadProject)
            }
            Topic::Frames => !self.sees_somewhere(Right::ReadTelemetry),
            Topic::Diagnostics => !self.sees(Right::ReadTelemetry, None),
            Topic::Settings => !self.sees(Right::ReadSettings, None),
            Topic::Shelves => !self.sees(Right::ReadContent, None),
            _ => !self.is_owner,
        };
        topics.iter().filter(is_closed).copied().collect()
    }

    /// О перемене без названного варианта узнаёт всякий, кому открыт хоть один: сам факт ничего не выдаёт.
    /// Содержимое такой новости может быть откуда угодно, поэтому на него нужно право без ограничений.
    fn project(&self, variant: Option<VariantId>, is_own: bool) -> Sight {
        let is_known = match variant {
            Some(_) => self.sees(Right::ReadProject, variant),
            None => self.sees_somewhere(Right::ReadProject),
        };
        if !is_known {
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

    /// Неназванный вариант на ограниченное право не проходит, как и в любом другом запросе.
    pub fn sees(&self, right: Right, variant: Option<VariantId>) -> bool {
        self.allows(&Need {
            variant,
            ..Need::new(right)
        })
    }

    fn sees_somewhere(&self, right: Right) -> bool {
        let mut answered = self.questions.lasting(self.now.running);
        self.rights.allows_somewhere(right, self.now.unix_seconds)
            || answered.any(|need| need.right == right && self.allows(need))
    }

    fn allows(&self, need: &Need) -> bool {
        let unix_seconds = self.now.unix_seconds;
        let verdict = self.rights.judge(need, unix_seconds, &Spending::default());
        match verdict.decision {
            Decision::Allow => true,
            Decision::Deny => false,
            // Поток событий владельца не спрашивает: разрешение «один раз» его не открывает.
            Decision::Ask => matches!(
                self.questions.look(need, self.now.running),
                Found::AllowedForNow(_)
            ),
        }
    }
}

/// К какому варианту относится новость. `None` — ни к какому или неизвестно.
fn variant_of(body: &EventBody) -> Option<VariantId> {
    match body {
        EventBody::Edited { variant, .. }
        | EventBody::Undone { variant, .. }
        | EventBody::Reverted { variant, .. }
        | EventBody::VariantsChanged { variant, .. }
        | EventBody::Saved { variant, .. }
        | EventBody::Unsaved { variant, .. }
        | EventBody::FileTrouble { variant, .. }
        | EventBody::Playback { variant, .. }
        | EventBody::WindowChanged { variant, .. }
        | EventBody::Frame { variant, .. } => Some(*variant),
        EventBody::Job { job } => variant_of_job(job),
        _ => None,
    }
}

fn variant_of_job(job: &Job) -> Option<VariantId> {
    job.input.map(|input| input.variant)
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
