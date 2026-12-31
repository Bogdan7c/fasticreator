//! Что клиент знает о своей связи: фаза, ответы по номерам просьб и новости. Меняет это поток, читающий связь.
use super::news::{Listening, News, Queue, Return};
use crate::{Error, line::Hangup};
use protocol::{
    Decision, EventBody, EventNumber, Job, JobId, QuestionId, Refusal, RequestId, ServerMessage,
    Topic, Welcome,
};
use std::collections::BTreeMap;

/// Ответов владельца в памяти. Не настройка: ждут их те, кто спросил только что.
const DECISIONS_KEPT: usize = 256;

#[derive(Debug)]
pub(super) enum Phase {
    /// Представляется.
    Arriving,
    Here,
    /// Связь оборвалась, её возвращают.
    Away,
    Over(Over),
}

/// Почему связи больше не будет.
#[derive(Clone, Debug)]
pub(super) enum Over {
    /// Закрыли сами.
    Closed,
    /// Вернуть не вышло или не велено.
    Lost,
    /// Владелец отключил или больше не пускает.
    Refused(Box<Refusal>),
}

impl Over {
    pub fn error(&self) -> Error {
        match self {
            Self::Closed => Error::Closed,
            Self::Lost => Error::Disconnected,
            Self::Refused(refusal) => Error::Refused(refusal.clone()),
        }
    }
}

/// Что владелец решил о вопросе.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Decided {
    Allowed,
    Denied,
    /// Он промолчал, или вопрос закрыли без него.
    Unanswered,
}

/// Просьба, на которую ждут ответа.
pub(super) enum Asked {
    Waiting,
    Answered(Box<ServerMessage>),
}

/// Работа, за которой следят. Следить могут несколько сразу, поэтому услышанное не забирают: каждый помнит, до какого по счёту
/// известия он дошёл.
#[derive(Default)]
pub(super) struct Watched {
    pub watchers: usize,
    pub words: u64,
    pub last: Option<Job>,
}

pub(super) struct State {
    pub phase: Phase,
    /// Которая это связь. Сообщения и концы прежних к нынешней не относятся.
    pub turn: u64,
    /// `None` — ещё ни разу не представился.
    pub welcome: Option<Welcome>,
    /// Ответ на приветствие нынешней связи.
    pub arrival: Option<Result<Welcome, Box<Refusal>>>,
    /// Последние слова ядра: после них оно связь закрывает.
    pub farewell: Option<Box<Refusal>>,
    pub hangup: Option<Box<dyn Hangup>>,
    pub asked: BTreeMap<RequestId, Asked>,
    pub last_request: u64,
    pub listening: Listening,
    pub news: Queue,
    decisions: BTreeMap<QuestionId, Decided>,
    /// Работы, за которыми следят, и последнее, что о них сказано.
    pub jobs: BTreeMap<JobId, Watched>,
    /// Растёт с каждым разрывом событий: услышанное до него могло устареть.
    pub gaps: u64,
}

impl State {
    pub fn new(news_waiting: usize) -> Self {
        Self {
            phase: Phase::Arriving,
            turn: 0,
            welcome: None,
            arrival: None,
            farewell: None,
            hangup: None,
            asked: BTreeMap::new(),
            last_request: 0,
            listening: Listening::default(),
            news: Queue::new(news_waiting),
            decisions: BTreeMap::new(),
            jobs: BTreeMap::new(),
            gaps: 0,
        }
    }

    /// Ответ на приветствие. Другой запуск ядра — всё, что держалось на номерах прежнего, кончается здесь, под одним замком
    /// с этим: читать новости старыми номерами не успеет никто.
    pub fn welcomed(&mut self, welcome: Welcome) {
        let former = self.welcome.replace(welcome.clone());
        let is_another_kernel = self.listening.meet(&welcome);
        // Первое приветствие: рассказывать программе нечего.
        let Some(former) = former else {
            self.news.count_from(welcome.event);
            return;
        };
        // Что стало с работами, пока связи не было, скажет положение дел.
        self.gaps += 1;
        if is_another_kernel {
            // Номера вопросов тоже свои у каждого запуска.
            self.news.forget_all();
            self.news.count_from(welcome.event);
            self.decisions.clear();
        }
        let is_same_place = !is_another_kernel && former.client == welcome.client;
        self.news.push(News::Back(if is_same_place {
            Return::SamePlace
        } else {
            Return::Anew
        }));
        if is_another_kernel {
            // Прежние события остались в прежнем ядре: всё, что программа знала, она перечитает.
            self.news.push(News::Gap(protocol::Gap {
                lost: None,
                topics: self.listening.wanted_topics(),
                resume_after: welcome.event,
                project: Some(welcome.project),
                renamed: None,
                renamings: Vec::new(),
            }));
        }
    }

    pub fn next_request(&mut self) -> RequestId {
        self.last_request += 1;
        RequestId(self.last_request)
    }

    /// Ответ остаётся на месте: одного вопроса могут ждать несколько.
    pub fn decision(&self, question: QuestionId) -> Option<Decided> {
        self.decisions.get(&question).copied()
    }

    /// Разбирает одно сообщение ядра.
    pub fn take(&mut self, message: ServerMessage) {
        match message {
            ServerMessage::Welcome(welcome) => self.arrival = Some(Ok(welcome)),
            ServerMessage::Refused { id: None, refusal } => self.take_last_words(refusal),
            ServerMessage::Event(event) => {
                self.learn(&event.body);
                if let EventBody::ProjectRenamed { project } = &event.body {
                    let knowledge = &mut self.listening.knowledge;
                    knowledge.named(event.number, project.clone());
                }
                if self.listening.is_new(&event) {
                    self.news.push(News::Event(event));
                }
            }
            ServerMessage::Gap(gap) => {
                self.gaps += 1;
                self.listening.jump_to(gap.resume_after);
                let knowledge = &mut self.listening.knowledge;
                if let Some(project) = &gap.project {
                    knowledge.switched(gap.resume_after, project.clone(), &gap.renamings);
                }
                if let Some(project) = &gap.renamed {
                    knowledge.named(gap.resume_after, project.clone());
                }
                let topics = gap.topics.iter().copied();
                let wanted: Vec<Topic> = topics
                    .filter(|topic| self.listening.wants(*topic))
                    .collect();
                // Разрыв в том, о чём просила только сама библиотека, программе ни к чему. Но личность проекта касается любой
                // подписки.
                if gap.project.is_some() || gap.renamed.is_some() || !wanted.is_empty() {
                    self.news.push(News::Gap(protocol::Gap {
                        topics: wanted,
                        ..gap
                    }));
                }
            }
            ServerMessage::Told(told) => {
                self.listening.is_told(told.up_to);
                self.news.is_told(told.up_to);
                self.news.thinned(told.thinned);
            }
            answer => {
                let asked = id_of(&answer).and_then(|id| self.asked.get_mut(&id));
                if let Some(asked) = asked {
                    let begun = match &answer {
                        ServerMessage::Subscribed { event, .. } => Some(*event),
                        _ => None,
                    };
                    *asked = Asked::Answered(Box::new(answer));
                    if let Some(event) = begun {
                        self.begin_listening(event);
                    }
                }
            }
        }
    }

    /// Подписка встала. Просили с события, которого ещё не было, — это номер из другого запуска: всё новое теперь придёт, а о
    /// пропущенном программе честно говорят разрывом.
    fn begin_listening(&mut self, event: EventNumber) {
        let topics = self.listening.has_begun(event);
        if topics.is_empty() {
            return;
        }
        self.gaps += 1;
        self.news.push(News::Gap(protocol::Gap {
            lost: None,
            topics,
            resume_after: event,
            project: None,
            renamed: None,
            renamings: Vec::new(),
        }));
    }

    fn take_last_words(&mut self, refusal: Refusal) {
        let refusal = Box::new(refusal);
        if matches!(self.phase, Phase::Arriving) && self.arrival.is_none() {
            self.arrival = Some(Err(refusal));
        } else {
            self.farewell = Some(refusal);
        }
    }

    /// То, что нужно самой библиотеке, а не программе.
    fn learn(&mut self, body: &EventBody) {
        match body {
            EventBody::Answered {
                question,
                decision,
                expires_in_ms,
                ..
            } => {
                let decided = match (decision, expires_in_ms) {
                    (_, None) => Decided::Unanswered,
                    (Decision::Allow, _) => Decided::Allowed,
                    _ => Decided::Denied,
                };
                self.decisions.insert(*question, decided);
                if self.decisions.len() > DECISIONS_KEPT {
                    self.decisions.pop_first();
                }
            }
            EventBody::Job { job } => {
                if let Some(known) = self.jobs.get_mut(&job.id) {
                    known.words += 1;
                    known.last = Some(Job::clone(job));
                }
            }
            _ => {}
        }
    }
}

/// На которую просьбу это ответ.
fn id_of(answer: &ServerMessage) -> Option<RequestId> {
    match answer {
        ServerMessage::Capabilities { id, .. }
        | ServerMessage::Availability { id, .. }
        | ServerMessage::Situation { id, .. }
        | ServerMessage::Subscribed { id, .. }
        | ServerMessage::Page { id, .. }
        | ServerMessage::Receipt { id, .. }
        | ServerMessage::Preview { id, .. }
        | ServerMessage::Done { id, .. }
        | ServerMessage::Lease { id, .. }
        | ServerMessage::Piece { id, .. } => Some(*id),
        ServerMessage::Refused { id, .. } => *id,
        _ => None,
    }
}
