//! Просьбы, которым не хватило ответов служб: чего они ждут и когда об этом сказать.
use super::{Session, lock::shielded, package::Case, state::Inside};
use crate::events::{Cause, News};
use document::{
    editor::{Basis, CommandError, EditorCommand, GestureDraft, apply_batch_to},
    model::{
        knowledge::{Knowledge, Question},
        project::{Place, Project},
    },
};
use operations::Stage;
use protocol::{ClientId, Command, EventBody, GestureId, OperationId, RefusalCode, VariantId};
use std::sync::Arc;

/// Просьба клиента, которой не хватило ответов.
pub(super) struct Awaited {
    pub client: ClientId,
    pub operation: OperationId,
    /// Ветка, о которой она.
    variant: VariantId,
    wanted: Wanted,
    questions: Vec<Question>,
}

pub(super) enum Wanted {
    /// Пакет чужого клиента.
    Sent {
        place: Place,
        commands: Vec<Command>,
    },
    /// Пакет своего кода: команды до той, на которой он споткнулся, и она сама.
    Own {
        place: Place,
        commands: Vec<EditorCommand>,
    },
    /// Подтверждение своего жеста.
    Gesture(GestureId),
}

impl Awaited {
    /// `None` — ждать нечего.
    pub fn new(
        case: &Case,
        variant: VariantId,
        wanted: Wanted,
        questions: Vec<Question>,
    ) -> Option<Self> {
        (!questions.is_empty()).then(|| Self {
            client: case.link.client(),
            operation: case.operation.clone(),
            variant,
            wanted,
            questions,
        })
    }

    fn is_same(&self, client: ClientId, operation: &OperationId) -> bool {
        self.client == client && self.operation == *operation
    }

    /// Пробует просьбу на этих ответах. Проба — та же, что решит и судьбу самой просьбы, поэтому «дождались» не бывает
    /// преждевременным.
    fn is_ready(
        &self,
        (document, knowledge): (&Project, &Knowledge),
        hand: Option<&GestureDraft>,
    ) -> bool {
        match &self.wanted {
            Wanted::Sent { place, commands } => {
                let stage = Stage {
                    snapshot: document,
                    place: *place,
                    variant: self.variant,
                    basis: Basis::Final(knowledge),
                };
                let done = operations::perform(stage, commands);
                !done.is_err_and(|refusal| refusal.code == RefusalCode::NotReady)
            }
            Wanted::Own { place, commands } => {
                let basis = Basis::Final(knowledge);
                let done = apply_batch_to(document, *place, basis, |batch| {
                    let mut commands = commands.iter().cloned();
                    commands.try_for_each(|command| batch.take(command).map(drop))
                });
                !matches!(done, Err(CommandError::NotReady(_)))
            }
            Wanted::Gesture(_) => hand.is_none_or(|draft| draft.check_answers().is_ok()),
        }
    }
}

impl Inside {
    /// Когда ответы придут, клиент об этом услышит.
    pub fn await_answers(&mut self, awaited: Arc<Awaited>) {
        let client = awaited.client;
        self.no_longer_waits(client, &awaited.operation);
        let own = self.awaited.iter().filter(|one| one.client == client);
        if own.count() >= self.limits.awaited_per_client {
            // Свою самую давнюю просьбу клиент, скорее всего, уже бросил.
            if let Some(oldest) = self.awaited.iter().position(|one| one.client == client) {
                let oldest = self.awaited.remove(oldest);
                self.spent.leave(oldest);
            }
        }
        self.awaited.push(awaited);
        self.hub.ring_for_followers();
    }

    /// Отвечает, ждала ли эта просьба чего-нибудь до сих пор.
    pub fn no_longer_waits(&mut self, client: ClientId, operation: &OperationId) -> bool {
        let same = self
            .awaited
            .extract_if(.., |one| one.is_same(client, operation));
        let same: Vec<_> = same.collect();
        let has_waited = !same.is_empty();
        self.spent.leave_all(same);
        has_waited
    }

    /// Клиента забыли или жеста уже нет: ждать некому или нечего.
    pub fn forget_who_waits_no_more(&mut self) {
        let (hub, hands, branches) = (&self.hub, &self.hands, &self.branches);
        let gone = self.awaited.extract_if(.., |one| {
            let is_open = match one.wanted {
                Wanted::Sent { .. } | Wanted::Own { .. } => true,
                Wanted::Gesture(gesture) => {
                    let mut hands = hands.values();
                    hands.any(|hand| hand.client == one.client && hand.gesture == gesture)
                }
            };
            let is_there = branches.get(one.variant).is_some();
            !(is_open && is_there && hub.knows(one.client))
        });
        let gone: Vec<_> = gone.collect();
        self.spent.leave_all(gone);
    }

    pub fn awaited_questions(&self) -> Vec<Question> {
        let mut questions: Vec<Question> = Vec::new();
        for asked in self.awaited.iter().flat_map(|one| &one.questions) {
            if !questions.contains(asked) {
                questions.push(*asked);
            }
        }
        questions
    }

    /// Жест, подтверждение которого ждёт ответов.
    fn awaited_draft(&self, awaited: &Awaited) -> Option<GestureDraft> {
        let Wanted::Gesture(gesture) = awaited.wanted else {
            return None;
        };
        let mut hands = self.hands.iter();
        let (author, _) =
            hands.find(|(_, hand)| hand.client == awaited.client && hand.gesture == gesture)?;
        self.draft_of(*author).ok()
    }
}

impl Session {
    /// Пришли новые ответы: дождавшимся говорят об этом.
    pub(super) fn tell_who_waited(&self) {
        let waiting = self.within(|inside, _| inside.awaited.clone());
        self.tell_those(waiting);
    }

    pub(super) fn tell_those(&self, waiting: Vec<Arc<Awaited>>) {
        for one in waiting {
            let taken = self.within(|inside, _| {
                let editor = &inside.branches.get(one.variant)?.editor;
                let document = editor.confirmed_document().clone();
                Some((
                    inside.awaited_draft(&one),
                    document,
                    editor.knowledge().clone(),
                ))
            });
            // Ветки, о которой просили, больше нет: ждать нечего.
            let Some((hand, document, knowledge)) = taken else {
                continue;
            };
            let is_ready = shielded(|| one.is_ready((&document, &knowledge), hand.as_ref()));
            // Упала проба — упадёт и сама просьба: пусть клиент узнает об этом от неё.
            if !is_ready.unwrap_or(true) {
                continue;
            }
            self.within(|inside, now| {
                if !inside.no_longer_waits(one.client, &one.operation) {
                    return;
                }
                let body = EventBody::AnswersReady {
                    to: one.client,
                    waited: one.operation.clone(),
                };
                inside.hub.publish(News::new(Cause::kernel(), body), now);
            });
        }
    }
}
